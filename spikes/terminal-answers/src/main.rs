//! SSH-145: can the core tell a terminal's answers from what the person typed, so that an input
//! group (ADR-009) repeats only the second? Throwaway code; the evidence is in `results/`.
//!
//! Every session's output already goes through a `vt100` parser in the core (ADR-020). This
//! spike gives that parser callbacks that note each query the program asks a terminal
//! (cursor position, status, device attributes, a mode, a color, the window's size) and
//! whether focus reports are on. Each input a view sends is then judged by three rules:
//!
//! - `pattern`: it has the form of an answer;
//! - `expected`: it has the form of an answer the program asked for and has not had yet;
//! - `expected+position`: the same, and a cursor position report says where the core's copy
//!   had the cursor when the program asked.
//!
//! The inputs come from scenarios whose truth is known: what xterm.js answers (the forms of
//! `InputHandler.ts` and `CoreBrowserTerminal.ts` in @xterm/xterm 6.0.0) and what it sends for
//! keys (`Keyboard.ts`). Two outputs are real, captured from BusyBox 1.37 in testing/docker's
//! dockerhost; the rest are written by hand, and say so.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;

const ROWS: u16 = 24;
const COLS: u16 = 80;

/// What a program asked of the terminal, as the answer it waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    /// `CSI 6 n`, answered `CSI row ; col R`.
    Cursor,
    /// `CSI ? 6 n`, answered `CSI ? row ; col R`.
    ExtendedCursor,
    /// `CSI 5 n`, answered `CSI 0 n`.
    Status,
    /// `CSI c`, answered `CSI ? … c`.
    PrimaryAttributes,
    /// `CSI > c`, answered `CSI > … c`.
    SecondaryAttributes,
    /// `CSI ? Ps $ p` (DECRQM), answered `CSI ? Ps ; Pm $ y`.
    Mode,
    /// `OSC 4/10/11/12 ; ? ST`, answered `OSC n ; rgb:… ST`.
    Color,
    /// `CSI 18 t`, answered `CSI 8 ; rows ; cols t`.
    TextAreaSize,
    /// `CSI 14 t`, answered `CSI 4 ; height ; width t`.
    WindowPixels,
}

/// An input that has the form of one of xterm.js's answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Of(Kind, Option<(u16, u16)>),
    /// `CSI I` or `CSI O`: a focus report, sent while the program has them on (mode 1004).
    Focus,
}

/// The core's parser's callbacks: the queries asked and not answered yet.
#[derive(Default)]
struct Watcher {
    waiting: HashMap<Kind, u32>,
    /// Where the copy had the cursor at each cursor position query, oldest first (1-based, as
    /// the answer says it).
    positions: VecDeque<(u16, u16)>,
    focus_reports: bool,
    /// Every query seen, to show which ones `vt100` hands over.
    seen: Vec<Kind>,
}

impl Watcher {
    fn asked(&mut self, kind: Kind) {
        *self.waiting.entry(kind).or_default() += 1;
        self.seen.push(kind);
    }
}

impl vt100::Callbacks for Watcher {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        match (i1, i2, c) {
            (None, None, 'n') if first == 6 => {
                let (row, col) = screen.cursor_position();
                self.positions.push_back((row + 1, col + 1));
                self.asked(Kind::Cursor);
            }
            (Some(b'?'), None, 'n') if first == 6 => {
                let (row, col) = screen.cursor_position();
                self.positions.push_back((row + 1, col + 1));
                self.asked(Kind::ExtendedCursor);
            }
            (None, None, 'n') if first == 5 => self.asked(Kind::Status),
            (None, None, 'c') if first == 0 => self.asked(Kind::PrimaryAttributes),
            (Some(b'>'), None, 'c') => self.asked(Kind::SecondaryAttributes),
            (Some(b'?'), Some(b'$'), 'p') | (Some(b'$'), None, 'p') => self.asked(Kind::Mode),
            (None, None, 't') if first == 18 => self.asked(Kind::TextAreaSize),
            (None, None, 't') if first == 14 => self.asked(Kind::WindowPixels),
            (Some(b'?'), None, 'h') if params.iter().any(|p| p.first() == Some(&1004)) => {
                self.focus_reports = true;
            }
            (Some(b'?'), None, 'l') if params.iter().any(|p| p.first() == Some(&1004)) => {
                self.focus_reports = false;
            }
            _ => {}
        }
    }

    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if params.last() == Some(&b"?".as_slice())
            && matches!(
                params.first(),
                Some(&b"4") | Some(&b"10") | Some(&b"11") | Some(&b"12")
            )
        {
            self.asked(Kind::Color);
        }
    }
}

/// The answer `input` has the form of, if any: the whole input, as xterm.js sends each answer
/// in a data event of its own.
fn answer_form(input: &[u8]) -> Option<Answer> {
    if let Some(osc) = input.strip_prefix(b"\x1b]") {
        let body = osc
            .strip_suffix(b"\x1b\\")
            .or_else(|| osc.strip_suffix(b"\x07"))?;
        let text = std::str::from_utf8(body).ok()?;
        let (_, value) = text.rsplit_once(';')?;
        return value
            .starts_with("rgb:")
            .then_some(Answer::Of(Kind::Color, None));
    }
    let body = std::str::from_utf8(input.strip_prefix(b"\x1b[")?).ok()?;
    if body == "I" || body == "O" {
        return Some(Answer::Focus);
    }
    let final_char = body.chars().last()?;
    let rest = &body[..body.len() - 1];
    let (prefix, rest) = match rest.chars().next() {
        Some(p @ ('?' | '>')) => (Some(p), &rest[1..]),
        _ => (None, rest),
    };
    let (dollar, rest) = match rest.strip_suffix('$') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    if !rest.chars().all(|c| c.is_ascii_digit() || c == ';') {
        return None;
    }
    let numbers: Vec<u16> = rest.split(';').filter_map(|n| n.parse().ok()).collect();
    let pair = match numbers.as_slice() {
        [a, b] => Some((*a, *b)),
        _ => None,
    };
    let kind = match (prefix, dollar, final_char) {
        (None, false, 'R') if pair.is_some() => Kind::Cursor,
        (Some('?'), false, 'R') if pair.is_some() => Kind::ExtendedCursor,
        (None, false, 'n') if numbers == [0] => Kind::Status,
        (Some('?'), false, 'c') => Kind::PrimaryAttributes,
        (Some('>'), false, 'c') => Kind::SecondaryAttributes,
        (_, true, 'y') => Kind::Mode,
        (None, false, 't') if numbers.first() == Some(&8) => Kind::TextAreaSize,
        (None, false, 't') if numbers.first() == Some(&4) => Kind::WindowPixels,
        _ => return None,
    };
    Some(Answer::Of(kind, pair))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    Pattern,
    Expected,
    ExpectedAndPosition,
}

impl Rule {
    const ALL: [Rule; 3] = [Rule::Pattern, Rule::Expected, Rule::ExpectedAndPosition];

    fn name(self) -> &'static str {
        match self {
            Rule::Pattern => "pattern",
            Rule::Expected => "expected",
            Rule::ExpectedAndPosition => "expected+position",
        }
    }

    /// Whether `input` is taken for an answer: kept from the group, and only given to its own
    /// session.
    fn is_answer(self, watcher: &mut Watcher, input: &[u8]) -> bool {
        let Some(answer) = answer_form(input) else {
            return false;
        };
        match (self, answer) {
            (Rule::Pattern, _) => true,
            (_, Answer::Focus) => watcher.focus_reports,
            (_, Answer::Of(kind, pair)) => {
                let waiting = watcher.waiting.get(&kind).copied().unwrap_or(0);
                if waiting == 0 {
                    return false;
                }
                let at_cursor = matches!(kind, Kind::Cursor | Kind::ExtendedCursor);
                if at_cursor
                    && self == Rule::ExpectedAndPosition
                    && watcher.positions.front().copied() != pair
                {
                    return false;
                }
                watcher.waiting.insert(kind, waiting - 1);
                if at_cursor {
                    watcher.positions.pop_front();
                }
                true
            }
        }
    }
}

/// One step of a scenario.
enum Step {
    /// The program's output, through the core's parser.
    Output(Vec<u8>),
    /// A view's input, and what it really is.
    Typed(&'static str, &'static [u8]),
    Answered(&'static str, &'static [u8]),
}

struct Scenario {
    name: &'static str,
    source: &'static str,
    steps: Vec<Step>,
}

fn scenarios() -> Vec<Scenario> {
    let ash = include_bytes!("../fixtures/busybox-ash-prompt.bin").to_vec();
    let vi = include_bytes!("../fixtures/busybox-vi-start.bin").to_vec();
    let mut second_prompt = b"ls\r\nbin   etc   home\r\n".to_vec();
    second_prompt.extend_from_slice(&ash);
    vec![
        Scenario {
            name: "BusyBox ash: a prompt asks where the cursor is",
            source: "real output (`docker exec -t … sh -i`)",
            steps: vec![
                Step::Output(ash.clone()),
                Step::Answered("cursor position", b"\x1b[1;5R"),
                Step::Typed("ls Enter", b"ls\r"),
                Step::Output(second_prompt),
                Step::Answered("cursor position", b"\x1b[3;5R"),
                Step::Typed("Shift+F3", b"\x1b[1;2R"),
                Step::Typed("Ctrl+F3", b"\x1b[1;5R"),
            ],
        },
        Scenario {
            name: "BusyBox vi: asks the screen's size through the cursor",
            source: "real output (`docker exec -t … vi`)",
            steps: vec![
                Step::Output(vi),
                Step::Answered("cursor position", b"\x1b[24;80R"),
                Step::Typed("i", b"i"),
                Step::Typed("hello", b"hello"),
                Step::Typed("Escape", b"\x1b"),
                Step::Typed("Up", b"\x1b[A"),
                Step::Typed("Shift+F3", b"\x1b[1;2R"),
            ],
        },
        Scenario {
            name: "A full-screen program's start: attributes, a color, a mode, focus reports",
            source: "written by hand, with the queries vim asks (t_RV, t_RB, t_RC) and xterm.js's answers",
            steps: vec![
                Step::Output(
                    b"\x1b[?1049h\x1b[>c\x1b]11;?\x07\x1b[?12$p\x1b[?1004h\x1b[c\x1b[18t".to_vec(),
                ),
                Step::Answered("secondary attributes", b"\x1b[>0;276;0c"),
                Step::Answered("background color", b"\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\"),
                Step::Answered("mode 12", b"\x1b[?12;2$y"),
                Step::Answered("primary attributes", b"\x1b[?1;2c"),
                Step::Answered("text area size", b"\x1b[8;24;80t"),
                Step::Answered("focus out", b"\x1b[O"),
                Step::Answered("focus in", b"\x1b[I"),
                Step::Typed("i", b"i"),
                Step::Typed("Up (application keys)", b"\x1bOA"),
                Step::Typed("Shift+F3", b"\x1b[1;2R"),
                Step::Output(b"\x1b[?1004l\x1b[?1049l".to_vec()),
            ],
        },
        Scenario {
            name: "A key that looks like an answer, pressed while a query waits",
            source: "written by hand: the prompt `> ` leaves the cursor at row 1, column 3",
            steps: vec![
                Step::Output(b"> \x1b[6n".to_vec()),
                Step::Typed("Alt+F3", b"\x1b[1;3R"),
                Step::Answered("cursor position", b"\x1b[1;3R"),
                Step::Output(b"\r\n> \x1b[6n".to_vec()),
                Step::Typed("Shift+F3", b"\x1b[1;2R"),
                Step::Answered("cursor position", b"\x1b[2;3R"),
            ],
        },
        Scenario {
            name: "Pasted text that holds an answer's bytes",
            source: "written by hand: a paste is one data event, bracketed",
            steps: vec![
                Step::Output(b"$ \x1b[?2004h\x1b[6n".to_vec()),
                Step::Answered("cursor position", b"\x1b[1;3R"),
                Step::Typed("a paste", b"\x1b[200~printf '\x1b[1;3R'\x1b[201~"),
            ],
        },
    ]
}

fn printable(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &b in bytes {
        match b {
            0x1b => out.push_str("\\e"),
            0x07 => out.push_str("\\a"),
            b'\r' => out.push_str("\\r"),
            b'|' => out.push_str("\\|"),
            0x20..=0x7e => out.push(b as char),
            _ => {
                let _ = write!(out, "\\x{b:02x}");
            }
        }
    }
    out
}

fn main() {
    let mut report = String::new();
    let mut wrong = HashMap::<&str, usize>::new();
    let mut inputs = 0usize;
    for scenario in scenarios() {
        let _ = writeln!(
            report,
            "### {}\n\nSource: {}.\n",
            scenario.name, scenario.source
        );
        let _ = writeln!(
            report,
            "| Input | Bytes | Really | pattern | expected | expected+position |"
        );
        let _ = writeln!(report, "|---|---|---|---|---|---|");
        let mut parsers: Vec<(Rule, vt100::Parser<Watcher>)> = Rule::ALL
            .iter()
            .map(|rule| {
                (
                    *rule,
                    vt100::Parser::new_with_callbacks(ROWS, COLS, 0, Watcher::default()),
                )
            })
            .collect();
        for step in &scenario.steps {
            let (name, bytes, answer) = match step {
                Step::Output(bytes) => {
                    for (_, parser) in &mut parsers {
                        parser.process(bytes);
                    }
                    continue;
                }
                Step::Typed(name, bytes) => (*name, *bytes, false),
                Step::Answered(name, bytes) => (*name, *bytes, true),
            };
            inputs += 1;
            let mut cells = Vec::new();
            for (rule, parser) in &mut parsers {
                let judged = rule.is_answer(parser.callbacks_mut(), bytes);
                let right = judged == answer;
                if !right {
                    *wrong.entry(rule.name()).or_default() += 1;
                }
                let said = if judged { "answer" } else { "typed" };
                cells.push(if right {
                    said.to_string()
                } else {
                    format!("**{said} (wrong)**")
                });
            }
            let _ = writeln!(
                report,
                "| {name} | `{}` | {} | {} |",
                printable(bytes),
                if answer { "answer" } else { "typed" },
                cells.join(" | "),
            );
        }
        let seen = &parsers[0].1.callbacks().seen;
        let _ = writeln!(
            report,
            "\nQueries the core's parser handed over: {seen:?}.\n"
        );
    }
    let mut summary = format!("{inputs} inputs. Wrong decisions:");
    for rule in Rule::ALL {
        let _ = write!(
            summary,
            " {} {};",
            rule.name(),
            wrong.get(rule.name()).copied().unwrap_or(0)
        );
    }
    println!("{summary}\n\n{report}");
}
