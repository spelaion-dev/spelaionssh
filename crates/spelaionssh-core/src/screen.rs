//! The core's copy of a session's screen (ADR-020): a terminal parser without a window that
//! every byte of the session's output goes through, kept to rebuild a view that attaches.
//!
//! It is the `vt100` crate. It keeps both the normal screen and the alternate one, but writes
//! out only the one in use; the normal screen behind a full-screen program is written from a
//! clone of the screen switched back to it. It keeps no history: a view's history is the
//! recent output replayed before the copy is drawn.

use crate::answers::Queries;
use crate::output::RecentOutput;
use crate::session::TerminalSize;

/// A session's screen as its output left it, at the session's size. Its parser also notes the
/// queries the program asks a terminal, to tell a view's answers from what is typed (ADR-024).
pub(crate) struct ScreenCopy {
    parser: vt100::Parser<Queries>,
    unfinished: Unfinished,
}

impl std::fmt::Debug for ScreenCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenCopy")
            .field("size", &self.parser.screen().size())
            .field("unfinished", &self.unfinished)
            .finish()
    }
}

impl ScreenCopy {
    pub(crate) fn new(size: TerminalSize) -> Self {
        Self {
            parser: vt100::Parser::new_with_callbacks(size.rows, size.cols, 0, Queries::default()),
            unfinished: Unfinished::default(),
        }
    }

    /// The session's output: `bytes`, which start at `offset` of its stream.
    pub(crate) fn feed(&mut self, offset: u64, bytes: &[u8]) {
        self.parser.process(bytes);
        self.unfinished.advance(offset, bytes);
    }

    /// The session is this size now. Only when the session is resized: never apart from it.
    pub(crate) fn resize(&mut self, size: TerminalSize) {
        self.parser.screen_mut().set_size(size.rows, size.cols);
    }

    /// What draws the copy on top of whatever `output`'s replay left on a view: attributes
    /// reset, the normal screen, then the alternate one if a program is on it, the cursor and
    /// the input modes. If the stream stops in the middle of an escape sequence or a
    /// character, its start follows, so that the live stream finishes it on the view as it
    /// does on the copy.
    pub(crate) fn drawing(&self, output: &RecentOutput) -> Vec<u8> {
        let screen = self.parser.screen();
        // CAN ends any sequence the replay stopped inside of; the rest leaves the alternate
        // screen if the replay left the view on it.
        let mut out = b"\x18\x1b[0m\x1b[?1049l".to_vec();
        if screen.alternate_screen() {
            let (rows, cols) = screen.size();
            let mut normal = vt100::Parser::new(rows, cols, 0);
            *normal.screen_mut() = screen.clone();
            // Back to the normal screen, without touching the cursor it keeps.
            normal.process(b"\x1b[?47l");
            out.extend_from_slice(&normal.screen().contents_formatted());
            // As when the program switched: its cursor saved, the alternate screen clear.
            out.extend_from_slice(b"\x1b[0m\x1b[?1049h");
        }
        out.extend_from_slice(&screen.contents_formatted());
        out.extend_from_slice(&screen.input_mode_formatted());
        if let Some(start) = self.unfinished.since()
            && let Some(rest) = output.since(start)
        {
            out.extend_from_slice(&rest);
        }
        out
    }

    /// The queries the program asked and has not had answered (ADR-024).
    pub(crate) fn queries(&mut self) -> &mut Queries {
        self.parser.callbacks_mut()
    }

    /// Whether a program has the alternate screen.
    pub(crate) fn on_alternate_screen(&self) -> bool {
        self.parser.screen().alternate_screen()
    }

    #[cfg(test)]
    pub(crate) fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    /// Where the cursor is, 0-based row and column: what a terminal answers to `ESC[6n`.
    pub(crate) fn cursor(&self) -> (u16, u16) {
        self.parser.screen().cursor_position()
    }
}

/// Where the output stops in the middle of an escape sequence or of a character, if it does.
/// A small scanner of the sequences a terminal reads (ECMA-48: ESC, CSI, the string
/// sequences, and UTF-8), kept apart from the parser, which does not say.
#[derive(Debug, Default)]
struct Unfinished {
    scan: Scan,
    /// The offset where the unfinished sequence started.
    start: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Scan {
    #[default]
    Ground,
    /// In a UTF-8 character, with this many bytes of it to come.
    Utf8(u8),
    /// After ESC, and any intermediate bytes.
    Escape,
    /// In a control sequence (ESC [), until its final byte.
    Csi,
    /// In a string (OSC, DCS, SOS, PM, APC), until BEL or ST.
    String,
    /// ESC inside a string: ST if `\` follows.
    StringEscape,
}

const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const ESC: u8 = 0x1b;

impl Unfinished {
    fn advance(&mut self, offset: u64, bytes: &[u8]) {
        for (index, &byte) in bytes.iter().enumerate() {
            let (scan, starts_here) = step(self.scan, byte);
            if starts_here {
                self.start = offset + index as u64;
            }
            self.scan = scan;
        }
    }

    fn since(&self) -> Option<u64> {
        match self.scan {
            Scan::Ground => None,
            Scan::Utf8(_) | Scan::Escape | Scan::Csi | Scan::String | Scan::StringEscape => {
                Some(self.start)
            }
        }
    }
}

/// The scan after `byte`, and whether an unfinished sequence starts at it.
fn step(scan: Scan, byte: u8) -> (Scan, bool) {
    match byte {
        CAN | SUB => return (Scan::Ground, false),
        ESC if scan == Scan::String => return (Scan::StringEscape, false),
        ESC => return (Scan::Escape, true),
        _ => {}
    }
    match scan {
        Scan::Ground => match byte {
            0xc2..=0xdf => (Scan::Utf8(1), true),
            0xe0..=0xef => (Scan::Utf8(2), true),
            0xf0..=0xf4 => (Scan::Utf8(3), true),
            _ => (Scan::Ground, false),
        },
        Scan::Utf8(left) => match byte {
            0x80..=0xbf if left > 1 => (Scan::Utf8(left - 1), false),
            0x80..=0xbf => (Scan::Ground, false),
            // Not a continuation: the character ends broken, and this byte starts afresh.
            _ => step(Scan::Ground, byte),
        },
        Scan::Escape => match byte {
            // Intermediate bytes; controls are carried out and change nothing here.
            0x00..=0x2f | 0x7f => (Scan::Escape, false),
            b'[' => (Scan::Csi, false),
            b']' | b'P' | b'X' | b'^' | b'_' => (Scan::String, false),
            _ => (Scan::Ground, false),
        },
        Scan::Csi => match byte {
            0x40..=0x7e => (Scan::Ground, false),
            _ => (Scan::Csi, false),
        },
        Scan::String => match byte {
            BEL => (Scan::Ground, false),
            _ => (Scan::String, false),
        },
        Scan::StringEscape => match byte {
            b'\\' => (Scan::Ground, false),
            // The string ended there, and an escape sequence started with that ESC.
            _ => step(Scan::Escape, byte),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: TerminalSize = TerminalSize { cols: 40, rows: 10 };

    /// A session's output, kept in a buffer of `capacity` bytes and in a copy of its screen.
    struct Session {
        output: RecentOutput,
        copy: ScreenCopy,
        /// A view that has watched from the start.
        watched: vt100::Parser,
    }

    impl Session {
        fn new(capacity: usize) -> Self {
            Self {
                output: RecentOutput::new(capacity),
                copy: ScreenCopy::new(SIZE),
                watched: vt100::Parser::new(SIZE.rows, SIZE.cols, 0),
            }
        }

        fn output(&mut self, bytes: &[u8]) {
            self.copy.feed(self.output.end(), bytes);
            self.output.push(bytes);
            self.watched.process(bytes);
        }

        /// A view that attaches now: the replay, then the copy drawn on top.
        fn attach(&self) -> vt100::Parser {
            let mut view = vt100::Parser::new(SIZE.rows, SIZE.cols, 0);
            for batch in self.output.replay() {
                view.process(&batch.bytes);
            }
            view.process(&self.copy.drawing(&self.output));
            view
        }
    }

    fn assert_same(view: &vt100::Screen, watched: &vt100::Screen) {
        assert_eq!(view.alternate_screen(), watched.alternate_screen());
        assert_eq!(view.cursor_position(), watched.cursor_position());
        assert_eq!(view.hide_cursor(), watched.hide_cursor());
        for row in 0..SIZE.rows {
            for col in 0..SIZE.cols {
                assert_eq!(
                    view.cell(row, col),
                    watched.cell(row, col),
                    "row {row}, column {col}"
                );
            }
        }
        assert_eq!(view.input_mode_formatted(), watched.input_mode_formatted());
    }

    #[test]
    fn a_view_drawn_from_the_copy_equals_one_that_watched() {
        let mut session = Session::new(1 << 20);
        session.output(b"$ ls\r\n\x1b[1;34mbin\x1b[0m  \x1b[32mrun.sh\x1b[0m\r\n$ ");
        let view = session.attach();
        assert_same(view.screen(), session.watched.screen());
    }

    #[test]
    fn a_program_whose_start_the_buffer_lost_is_rebuilt_and_the_shell_is_behind_it() {
        let mut session = Session::new(64);
        session.output(b"$ echo before\r\nbefore\r\n$ top");
        // The program takes the alternate screen, draws, and then writes more than the
        // buffer holds, so the replay no longer has the switch.
        session.output(b"\x1b[?1049h\x1b[H\x1b[2Jtitle\x1b[?1h\x1b=\x1b[?2004h");
        for n in 0..20 {
            session.output(format!("\x1b[3;1H\x1b[7mtick {n:04}\x1b[0m\x1b[5;7H").as_bytes());
        }
        let mut view = session.attach();
        assert!(view.screen().alternate_screen());
        assert_same(view.screen(), session.watched.screen());
        // The program quits: the shell's screen is back on both.
        let quit = b"\x1b[?1l\x1b>\x1b[?2004l\x1b[?1049l\r\n$ ";
        session.output(quit);
        view.process(quit);
        assert!(!view.screen().alternate_screen());
        assert!(view.screen().contents().contains("before"));
        assert_same(view.screen(), session.watched.screen());
    }

    #[test]
    fn a_sequence_cut_where_the_view_attaches_is_finished_by_the_live_stream() {
        for cut in [
            &b"\x1b[3"[..],
            b"\x1b",
            b"\x1b]0;a ti",
            b"\x1b]0;title\x1b",
            b"\xe2\x94",
        ] {
            let mut session = Session::new(1 << 20);
            session.output(b"one\r\n");
            session.output(cut);
            let mut view = session.attach();
            let rest: &[u8] = match cut {
                b"\x1b[3" => b"1mred",
                b"\x1b" => b"[1mbold",
                b"\x1b]0;a ti" => b"tle\x07text",
                b"\x1b]0;title\x1b" => b"\\text",
                _ => b"\x80line",
            };
            session.output(rest);
            view.process(rest);
            assert_same(view.screen(), session.watched.screen());
        }
    }

    #[test]
    fn the_scanner_knows_when_a_sequence_is_finished() {
        let cases: &[(&[u8], Option<u64>)] = &[
            (b"plain text", None),
            (b"a\x1b[1;31mb", None),
            (b"ab\x1b[1;3", Some(2)),
            (b"\x1b]0;title\x07", None),
            (b"x\x1b]0;title\x1b\\", None),
            (b"x\x1b]0;tit", Some(1)),
            (b"\x1b(B", None),
            (b"\x1b(", Some(0)),
            (b"\xc3\xa9", None),
            (b"a\xe2\x94", Some(1)),
            (b"\x1b[12\x18", None),
        ];
        for (bytes, since) in cases {
            let mut unfinished = Unfinished::default();
            unfinished.advance(0, bytes);
            assert_eq!(unfinished.since(), *since, "{bytes:?}");
        }
        // The offset counts from where the bytes start in the stream.
        let mut unfinished = Unfinished::default();
        unfinished.advance(100, b"ab");
        unfinished.advance(102, b"\x1b[");
        assert_eq!(unfinished.since(), Some(102));
    }

    /// A megabyte of log-like lines, the block `spikes/terminal` floods with (its
    /// `synthetic_block`): `color` adds SGR colors on a third of the lines and text outside
    /// ASCII.
    fn flood_block(color: bool) -> Vec<u8> {
        const WORDS: &[&str] = &[
            "connection",
            "accepted",
            "from",
            "session",
            "opened",
            "for",
            "user",
            "deploy",
            "by",
            "kernel",
            "systemd",
            "started",
            "stopped",
            "timeout",
            "retrying",
            "GET",
            "POST",
            "/api/v1/items",
            "200",
            "404",
            "503",
            "bytes",
            "elapsed",
            "worker",
            "queue",
            "flush",
            "checkpoint",
            "replica",
            "lag",
            "ms",
            "warn",
            "error",
            "info",
            "debug",
            "trace",
        ];
        const WIDE: &[&str] = &[
            "señal", "größe", "données", "接続", "完了", "файл", "→", "✓",
        ];
        let mut out = Vec::with_capacity(1024 * 1024 + 256);
        let mut seed: u32 = 0x5EED_1234;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut line: u32 = 0;
        while out.len() < 1024 * 1024 {
            line += 1;
            let width = 24 + (next() % 120) as usize;
            let colored = color && next() % 3 == 0;
            if colored {
                out.extend_from_slice(format!("\x1b[{}m", 31 + next() % 6).as_bytes());
            }
            out.extend_from_slice(
                format!(
                    "2026-12-01T10:{:02}:{:02}.{:03}Z ",
                    line / 60 % 60,
                    line % 60,
                    next() % 1000
                )
                .as_bytes(),
            );
            let mut visible = 25;
            while visible < width {
                let word = if color && next() % 23 == 0 {
                    WIDE[(next() as usize) % WIDE.len()]
                } else {
                    WORDS[(next() as usize) % WORDS.len()]
                };
                if color && next() % 17 == 0 {
                    out.extend_from_slice(
                        format!("\x1b[1;38;5;{}m{word}\x1b[22;39m ", next() % 256).as_bytes(),
                    );
                } else {
                    out.extend_from_slice(word.as_bytes());
                    out.push(b' ');
                }
                visible += word.chars().count() + 1;
            }
            if colored {
                out.extend_from_slice(b"\x1b[0m");
            }
            out.extend_from_slice(b"\r\n");
        }
        out
    }

    /// What keeping the copy costs the session's actor in `spikes/terminal`'s 100 MB flood
    /// (ADR-020 asks it measured against PERF-6). Run it in a release build:
    /// `cargo test --release -p spelaionssh-core --lib -- --ignored --nocapture flood`.
    #[test]
    #[ignore = "a measurement, not a check: run it by hand in a release build"]
    fn the_copy_keeps_up_with_a_100_mb_flood() {
        const CHUNK: usize = 32 * 1024;
        for color in [false, true] {
            let block = flood_block(color);
            let mut copy = ScreenCopy::new(TerminalSize {
                cols: 120,
                rows: 40,
            });
            let mut offset = 0u64;
            let mut slowest = std::time::Duration::ZERO;
            let started = std::time::Instant::now();
            for _ in 0..100 {
                for chunk in block.chunks(CHUNK) {
                    let one = std::time::Instant::now();
                    copy.feed(offset, chunk);
                    slowest = slowest.max(one.elapsed());
                    offset += chunk.len() as u64;
                }
            }
            let took = started.elapsed();
            let output = RecentOutput::new(1 << 20);
            let drawing = std::time::Instant::now();
            let drawn = copy.drawing(&output).len();
            println!(
                "{}: {:.1} MB in {:.2} s, {:.0} MB/s; slowest {} KiB chunk {:.2} ms; \
                 drawing the copy {:.2} ms, {drawn} bytes",
                if color { "color" } else { "plain" },
                offset as f64 / 1e6,
                took.as_secs_f64(),
                offset as f64 / 1e6 / took.as_secs_f64(),
                CHUNK / 1024,
                slowest.as_secs_f64() * 1e3,
                drawing.elapsed().as_secs_f64() * 1e3,
            );
        }
    }

    #[test]
    fn the_copy_takes_the_session_s_size() {
        let mut copy = ScreenCopy::new(SIZE);
        copy.resize(TerminalSize {
            cols: 100,
            rows: 30,
        });
        assert_eq!(copy.screen().size(), (30, 100));
    }
}
