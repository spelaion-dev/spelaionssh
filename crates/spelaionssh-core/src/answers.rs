//! A terminal's answers, told apart from what the person typed (ADR-024).
//!
//! xterm.js answers a program's queries (where the cursor is, device attributes, a mode, a
//! color, the window's size) and reports focus through the same input as keys. Repeated to an
//! input group, one member's answer would reach every other member's program as typed text.
//! So the core's copy of the screen (ADR-020), whose parser reads every byte of output, notes
//! each query the program asks and has not had answered yet, by kind ([`Queries`], `vt100`'s
//! callbacks). A speaking view's input is an answer when, whole, it has the form xterm.js
//! gives an answer of a kind the program is waiting for ([`Queries::take_answer`]); it then
//! counts as that answer. A focus report is an answer while the program has them on. An
//! answer goes to its own session only; everything else is typed, and a group repeats it.
//!
//! The forms are xterm.js's (`InputHandler.ts`, `CoreBrowserTerminal.ts` in @xterm/xterm
//! 6.0.0), as `spikes/terminal-answers` judged them. One case stays wrong, accepted by
//! ADR-024: a key byte for byte equal to the awaited answer, pressed in the instant before the
//! answer, reaches only its own session, and the real answer that follows is repeated.

/// What a program asked of the terminal, as the answer it waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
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
    /// `CSI ? Ps $ p` or `CSI Ps $ p` (DECRQM), answered `CSI ? Ps ; Pm $ y`.
    Mode,
    /// `OSC 4/10/11/12 ; … ; ? ST`, answered `OSC n ; … ; rgb:… ST`.
    Color,
    /// `CSI 18 t`, answered `CSI 8 ; rows ; cols t`.
    TextAreaSize,
    /// `CSI 14 t`, answered `CSI 4 ; height ; width t`.
    WindowPixels,
}

impl Kind {
    const COUNT: usize = 9;

    fn index(self) -> usize {
        match self {
            Kind::Cursor => 0,
            Kind::ExtendedCursor => 1,
            Kind::Status => 2,
            Kind::PrimaryAttributes => 3,
            Kind::SecondaryAttributes => 4,
            Kind::Mode => 5,
            Kind::Color => 6,
            Kind::TextAreaSize => 7,
            Kind::WindowPixels => 8,
        }
    }
}

/// The most queries of one kind remembered: a program that asks and is never answered cannot
/// grow what is kept.
pub(crate) const MOST_WAITING: u8 = 16;

/// An input that has the form of one of xterm.js's answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Of(Kind),
    /// `CSI I` or `CSI O`.
    Focus,
}

/// The queries a session's program asked and has not had answered yet, and whether it has
/// focus reports on (mode 1004): the callbacks of the copy of the screen's parser.
#[derive(Debug, Default)]
pub(crate) struct Queries {
    waiting: [u8; Kind::COUNT],
    focus_reports: bool,
}

impl Queries {
    /// Whether the program is waiting for any answer from the terminal.
    pub(crate) fn waiting(&self) -> bool {
        self.waiting.iter().any(|count| *count > 0)
    }

    fn asked(&mut self, kind: Kind) {
        let count = &mut self.waiting[kind.index()];
        *count = (*count + 1).min(MOST_WAITING);
    }

    /// Whether `input`, a speaking view's whole input, is an answer the program is waiting
    /// for, or a focus report while it has them on. An awaited answer counts: one fewer of
    /// its kind is waited for.
    pub(crate) fn take_answer(&mut self, input: &[u8]) -> bool {
        match answer_form(input) {
            None => false,
            Some(Answer::Focus) => self.focus_reports,
            Some(Answer::Of(kind)) => {
                let count = &mut self.waiting[kind.index()];
                if *count == 0 {
                    return false;
                }
                *count -= 1;
                true
            }
        }
    }

    /// Nothing is waited for any more: a view attached, the speaking view changed, or a new
    /// life of the session began. Whether focus reports are on is the program's mode, kept.
    pub(crate) fn forget(&mut self) {
        self.waiting = [0; Kind::COUNT];
    }

    /// A new program: nothing waited for, and focus reports off.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

impl vt100::Callbacks for Queries {
    fn unhandled_csi(
        &mut self,
        _screen: &mut vt100::Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params
            .first()
            .and_then(|param| param.first())
            .copied()
            .unwrap_or(0);
        let focus = || params.iter().any(|param| param.first() == Some(&1004));
        match (i1, i2, c) {
            (None, None, 'n') if first == 6 => self.asked(Kind::Cursor),
            (Some(b'?'), None, 'n') if first == 6 => self.asked(Kind::ExtendedCursor),
            (None, None, 'n') if first == 5 => self.asked(Kind::Status),
            (None, None, 'c') if first == 0 => self.asked(Kind::PrimaryAttributes),
            (Some(b'>'), None, 'c') if first == 0 => self.asked(Kind::SecondaryAttributes),
            (Some(b'?'), Some(b'$'), 'p') | (Some(b'$'), None, 'p') => self.asked(Kind::Mode),
            (None, None, 't') if first == 18 => self.asked(Kind::TextAreaSize),
            (None, None, 't') if first == 14 => self.asked(Kind::WindowPixels),
            (Some(b'?'), None, 'h') if focus() => self.focus_reports = true,
            (Some(b'?'), None, 'l') if focus() => self.focus_reports = false,
            _ => {}
        }
    }

    fn unhandled_osc(&mut self, _screen: &mut vt100::Screen, params: &[&[u8]]) {
        let color = matches!(
            params.first(),
            Some(&b"4") | Some(&b"10") | Some(&b"11") | Some(&b"12")
        );
        if color && params.len() >= 2 && params.last() == Some(&b"?".as_slice()) {
            self.asked(Kind::Color);
        }
    }
}

/// The answer the whole of `input` has the form of, if any. xterm.js sends each answer in a
/// data event of its own, which the page forwards as one input.
fn answer_form(input: &[u8]) -> Option<Answer> {
    if let Some(osc) = input.strip_prefix(b"\x1b]") {
        let body = osc
            .strip_suffix(b"\x1b\\")
            .or_else(|| osc.strip_suffix(b"\x07"))?;
        let text = std::str::from_utf8(body).ok()?;
        let (number, rest) = text.split_once(';')?;
        let (_, value) = rest.rsplit_once(';').unwrap_or(("", rest));
        let color = matches!(number, "4" | "10" | "11" | "12");
        return (color && value.starts_with("rgb:")).then_some(Answer::Of(Kind::Color));
    }
    let body = std::str::from_utf8(input.strip_prefix(b"\x1b[")?).ok()?;
    if body == "I" || body == "O" {
        return Some(Answer::Focus);
    }
    let final_char = body.chars().last()?;
    let rest = &body[..body.len() - final_char.len_utf8()];
    let (prefix, rest) = match rest.as_bytes().first() {
        Some(b'?') => (Some('?'), &rest[1..]),
        Some(b'>') => (Some('>'), &rest[1..]),
        _ => (None, rest),
    };
    let (dollar, rest) = match rest.strip_suffix('$') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    if !rest
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b';')
    {
        return None;
    }
    let numbers: Option<Vec<u16>> = rest.split(';').map(|n| n.parse().ok()).collect();
    let numbers = numbers.unwrap_or_default();
    let pair = numbers.len() == 2;
    let kind = match (prefix, dollar, final_char) {
        (None, false, 'R') if pair => Kind::Cursor,
        (Some('?'), false, 'R') if pair => Kind::ExtendedCursor,
        (None, false, 'n') if numbers == [0] => Kind::Status,
        (Some('?'), false, 'c') => Kind::PrimaryAttributes,
        (Some('>'), false, 'c') => Kind::SecondaryAttributes,
        (Some('?') | None, true, 'y') => Kind::Mode,
        (None, false, 't') if numbers.len() == 3 && numbers[0] == 8 => Kind::TextAreaSize,
        (None, false, 't') if numbers.len() == 3 && numbers[0] == 4 => Kind::WindowPixels,
        _ => return None,
    };
    Some(Answer::Of(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy's parser with its callbacks, as the core keeps one per session.
    fn parser() -> vt100::Parser<Queries> {
        vt100::Parser::new_with_callbacks(24, 80, 0, Queries::default())
    }

    /// One step of the spike's scenarios: the program's output, or a view's input and whether
    /// it really is an answer.
    enum Step {
        Output(Vec<u8>),
        Typed(&'static str, &'static [u8]),
        Answered(&'static str, &'static [u8]),
    }

    /// Runs `steps` and returns the inputs judged wrong.
    fn judge(steps: Vec<Step>) -> Vec<&'static str> {
        let mut parser = parser();
        let mut wrong = Vec::new();
        for step in steps {
            let (name, bytes, answer) = match step {
                Step::Output(bytes) => {
                    parser.process(&bytes);
                    continue;
                }
                Step::Typed(name, bytes) => (name, bytes, false),
                Step::Answered(name, bytes) => (name, bytes, true),
            };
            if parser.callbacks_mut().take_answer(bytes) != answer {
                wrong.push(name);
            }
        }
        wrong
    }

    /// BusyBox 1.37's `ash` prompt and `vi`'s start, as captured in testing/docker's
    /// dockerhost by `spikes/terminal-answers` (ADR-024's evidence).
    const ASH_PROMPT: &[u8] =
        include_bytes!("../tests/fixtures/terminal-answers/busybox-ash-prompt.bin");
    const VI_START: &[u8] =
        include_bytes!("../tests/fixtures/terminal-answers/busybox-vi-start.bin");

    #[test]
    fn busybox_s_prompt_answers_are_told_from_keys_that_look_like_them() {
        let mut second = b"ls\r\nbin   etc   home\r\n".to_vec();
        second.extend_from_slice(ASH_PROMPT);
        let wrong = judge(vec![
            Step::Output(ASH_PROMPT.to_vec()),
            Step::Answered("cursor position", b"\x1b[1;5R"),
            Step::Typed("ls Enter", b"ls\r"),
            Step::Output(second),
            Step::Answered("cursor position", b"\x1b[3;5R"),
            Step::Typed("Shift+F3", b"\x1b[1;2R"),
            Step::Typed("Ctrl+F3", b"\x1b[1;5R"),
        ]);
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn two_queries_wait_for_two_answers_and_a_third_input_of_that_form_is_typed() {
        let wrong = judge(vec![
            Step::Output(b"\x1b[6n\x1b[6n".to_vec()),
            Step::Answered("first answer", b"\x1b[1;1R"),
            Step::Answered("second answer", b"\x1b[1;5R"),
            Step::Typed("Shift+F3", b"\x1b[1;2R"),
        ]);
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn busybox_vi_s_size_question_then_keys() {
        // vi asks its screen's size by moving the cursor far and asking where it is.
        let wrong = judge(vec![
            Step::Output(VI_START.to_vec()),
            Step::Answered("cursor position", b"\x1b[24;80R"),
            Step::Typed("i", b"i"),
            Step::Typed("hello", b"hello"),
            Step::Typed("Escape", b"\x1b"),
            Step::Typed("Up", b"\x1b[A"),
            Step::Typed("Shift+F3", b"\x1b[1;2R"),
        ]);
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn a_full_screen_program_s_start_attributes_color_mode_size_and_focus() {
        let wrong = judge(vec![
            Step::Output(
                b"\x1b[?1049h\x1b[>c\x1b]11;?\x07\x1b[?12$p\x1b[?1004h\x1b[c\x1b[18t\x1b[14t\x1b[5n\x1b[?6n\x1b]4;1;?\x1b\\".to_vec(),
            ),
            Step::Answered("secondary attributes", b"\x1b[>0;276;0c"),
            Step::Answered("background color", b"\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\"),
            Step::Answered("mode 12", b"\x1b[?12;2$y"),
            Step::Answered("primary attributes", b"\x1b[?1;2c"),
            Step::Answered("text area size", b"\x1b[8;24;80t"),
            Step::Answered("window in pixels", b"\x1b[4;480;720t"),
            Step::Answered("status", b"\x1b[0n"),
            Step::Answered("extended cursor", b"\x1b[?5;1R"),
            Step::Answered("palette color", b"\x1b]4;1;rgb:cdcd/0000/0000\x07"),
            Step::Answered("focus out", b"\x1b[O"),
            Step::Answered("focus in", b"\x1b[I"),
            Step::Typed("i", b"i"),
            Step::Typed("Up (application keys)", b"\x1bOA"),
            Step::Typed("Shift+F3", b"\x1b[1;2R"),
            Step::Typed("a second background color, not asked", b"\x1b]11;rgb:0/0/0\x1b\\"),
            Step::Output(b"\x1b[?1004l\x1b[?1049l".to_vec()),
            Step::Typed("focus in, reports off", b"\x1b[I"),
        ]);
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn the_one_accepted_mistake_a_key_equal_to_the_awaited_answer_in_the_instant_before_it() {
        // ADR-024's consequence: the key counts as the answer, and the answer as typed.
        let wrong = judge(vec![
            Step::Output(b"> \x1b[6n".to_vec()),
            Step::Typed("Alt+F3", b"\x1b[1;3R"),
            Step::Answered("cursor position", b"\x1b[1;3R"),
        ]);
        assert_eq!(wrong, ["Alt+F3", "cursor position"]);
    }

    #[test]
    fn a_paste_holding_an_answer_s_bytes_is_typed() {
        let wrong = judge(vec![
            Step::Output(b"$ \x1b[?2004h\x1b[6n".to_vec()),
            Step::Typed("a paste", b"\x1b[200~printf '\x1b[1;3R'\x1b[201~"),
            Step::Answered("cursor position", b"\x1b[1;3R"),
        ]);
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn a_program_that_is_never_answered_is_remembered_up_to_sixteen_times() {
        let mut parser = parser();
        for _ in 0..100 {
            parser.process(b"\x1b[6n");
        }
        let queries = parser.callbacks_mut();
        let answers = (0..100)
            .take_while(|_| queries.take_answer(b"\x1b[1;1R"))
            .count();
        assert_eq!(answers, usize::from(MOST_WAITING));
    }

    #[test]
    fn forgetting_keeps_the_focus_mode_and_a_reset_drops_it() {
        let mut parser = parser();
        parser.process(b"\x1b[?1004h\x1b[6n");
        let queries = parser.callbacks_mut();
        queries.forget();
        assert!(!queries.take_answer(b"\x1b[1;1R"), "forgotten");
        assert!(queries.take_answer(b"\x1b[I"), "focus reports still on");
        queries.reset();
        assert!(
            !queries.take_answer(b"\x1b[I"),
            "a new program has them off"
        );
    }

    #[test]
    fn only_whole_answers_have_an_answer_s_form() {
        for input in [
            &b"\x1b[1;2"[..],
            b"x\x1b[1;2R",
            b"\x1b[1;2Rx",
            b"\x1b[1;2;3R",
            b"\x1b[;R",
            b"\x1b[1n",
            b"\x1b[8;24t",
            b"\x1b]11;rgb:0/0/0",
            b"\x1b]2;rgb:0/0/0\x07",
            b"\x1b[A",
            b"",
        ] {
            assert_eq!(answer_form(input), None, "{input:?}");
        }
    }
}
