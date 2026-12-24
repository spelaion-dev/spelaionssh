//! The size of a container's or a pod's shell that is resized as it opens (SSH-347).
//!
//! A pane says its size a moment after it opens its session, while the engine's client
//! (`docker exec -it`, `kubectl exec -it`) is still starting. The client reads its terminal's
//! size, sends it to the container, and only then starts to watch for changes: one that comes in
//! between is lost for good. The host's terminal has the new size, the container keeps the old
//! one until the next change, and nothing says so. The same size sent again does nothing, since
//! the host's terminal has not changed. So the core sends it once more when the client is
//! surely watching: one row less, and a moment later the size the session has by then. Only
//! when it changed since the session asked for its terminal, and never to a server's own
//! shell, which loses none.
//!
//! When: the client only shows the shell's text once it is attached, so the first text the
//! program shows, whatever the route and the host, marks the moment. It is not late enough on
//! its own. Measured on testing/docker's `dockerhost` with the host held to 0.3 CPUs and eight
//! shells opening at once, sizes sent this long after the first text were lost:
//!
//! | after | 0 ms | 20 ms | 40 ms | 80 ms | 120, 200 and 300 ms |
//! |---|---|---|---|---|---|
//! | lost, of 32 each | 20 | 9 | 15 | 1 | 0 |
//!
//! With the host at its ease none was, not even at once. Hence [`AFTER_FIRST_TEXT`]. A shell that
//! shows no text has no such moment, and [`WITH_NO_TEXT`] is counted from its start.
//!
//! Text, not output: ConPTY writes control codes of its own before the program it runs starts.
//! And the program's: what a person types before the client has started is echoed by the host's
//! terminal, and taking that for the shell's text ended the opening too early (8 of 54 sizes
//! lost with the host at 0.3 CPUs, as many as with nothing sent again). So once something is
//! typed before any text, the text that follows marks nothing, and [`WITH_NO_TEXT`] counts.
//!
//! **Podman is told nothing until then** (SSH-396). A size sent again does not reach it once one
//! came at the wrong moment. `podman exec` passes each change on from a loop that ends at its
//! first error (`exec` in its `libpod/container_exec.go`, in 5.3.2 as in `main` in December 2026),
//! and a change is an error from its first look at the terminal until its shell is started. That
//! shell keeps its size for good, whatever the person does to the pane later. Measured on
//! `dockerhost`, `podman` 5.3.2, rootless, with a size sent once:
//!
//! | sent | lost for good |
//! |---|---|
//! | as it opens, eight shells at once | 9 of 405 |
//! | as it opens, one at a time | 0 of 81 |
//! | up to 20 ms after the first text, eight at once | 0 of 420 |
//! | 500 ms after it, eight at once | 0 of 420 |
//!
//! With its log on, a lost one says "Missed resize on exec session" just before "Going to start".
//! So a size that changes meanwhile waits for the moment above and is sent once, with no step: the
//! host's terminal does change then. The price is that the shell shows the size it was opened with
//! until then. The others are told at once, since theirs often arrives (`kubectl` on a host lost 2
//! of 136) and one that is lost can be sent again.
//!
//! Nor is Podman told by the clock while something is typed: on a busy host its first text came up
//! to 13 s after it was asked for. With the size sent after [`WITH_NO_TEXT`], the real test, which
//! types at once, lost it in 11 of 24 runs with the host at 0.4 CPUs. What is typed is known, so
//! text that its echo does not account for is the shell's own ([`Blank::shows_its_own`]).
//! [`HELD_WITH_NO_TEXT`] is for a shell that never shows any.

use std::time::{Duration, Instant};

use crate::session::TerminalSize;
use crate::settle::{is_cursor_answer, is_focus_report};

/// From the program's first text to the size sent again: four times the longest moment after
/// which a size was not lost (120 ms), and no longer than a person takes to notice.
const AFTER_FIRST_TEXT: Duration = Duration::from_millis(500);

/// From the program's start to the size sent again, when its first text says nothing: it shows
/// none, or something was typed before it. With the host held
/// to 0.3 CPUs the first text came up to 2.9 s after the container was asked for.
const WITH_NO_TEXT: Duration = Duration::from_secs(5);

/// The same for a size that is held, which is lost for good when it is sent too soon: over twice
/// the longest that Podman's first text took.
const HELD_WITH_NO_TEXT: Duration = Duration::from_secs(30);

/// How long the terminal stays one row less. On Unix the client is told of each change, but on
/// Windows, here or on the server, it looks at its console's size now and then: with this
/// machine's `docker`, a step of 0 or 50 ms was never seen (0 of 10) and one of 150 ms or more
/// always was (20 of 20).
const STEP: Duration = Duration::from_millis(400);

/// What is done with a size that changes while the client starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EarlySize {
    /// It is sent at once, and once more when the client is surely watching.
    SentAgain,
    /// It is sent only when the client is surely watching: Podman's.
    Held,
}

/// Whether a session's size is to be sent once more, or only then, and when.
pub(crate) enum FirstSize {
    /// Nothing to send: not a container's shell, or its opening is over.
    Settled,
    /// The client may still miss a change of size.
    Opening {
        /// What is done with a size that changes meanwhile.
        early: EarlySize,
        /// The size changed since the session asked for its terminal.
        changed: bool,
        /// What the program shows, until some text says that it started or nothing can.
        blank: Option<Box<Blank>>,
        /// When the client is surely watching.
        over: Instant,
    },
    /// The terminal is one row less than the session's, until then.
    Stepped { until: Instant },
}

/// A program's screen while nothing on it is known to be the program's.
pub(crate) struct Blank {
    screen: vt100::Parser,
    /// How many of each ASCII character the terminal may show as the echo of what was typed.
    echo: [usize; 128],
    typed: bool,
}

impl Blank {
    fn new() -> Self {
        Blank {
            screen: vt100::Parser::new(24, 80, 0),
            echo: [0; 128],
            typed: false,
        }
    }

    /// `bytes` were typed. A control character is echoed as `^` and a letter, when it is.
    fn typed(&mut self, bytes: &[u8]) {
        self.typed = true;
        for byte in bytes.iter().filter(|byte| byte.is_ascii()) {
            if byte.is_ascii_control() {
                self.echo[usize::from(b'^')] += 1;
                self.echo[usize::from(byte ^ 0x40)] += 1;
            } else {
                self.echo[usize::from(*byte)] += 1;
            }
        }
    }

    /// Whether there is text that is not the echo of what was typed: more of a character than was
    /// typed of it. The shell's prompt is, or else its own echo of the same line. Characters that
    /// are not ASCII say nothing once something was typed: their echo may be in another encoding.
    fn shows_its_own(&self) -> bool {
        let mut echo = self.echo;
        self.screen
            .screen()
            .contents()
            .chars()
            .filter(|shown| !shown.is_whitespace())
            .any(|shown| match echo.get_mut(shown as usize) {
                Some(0) => true,
                Some(left) => {
                    *left -= 1;
                    false
                }
                None => !self.typed,
            })
    }
}

impl FirstSize {
    /// The program of a container's or a pod's shell starts at `now`.
    pub(crate) fn opening(early: EarlySize, now: Instant) -> Self {
        FirstSize::Opening {
            early,
            changed: false,
            blank: Some(Box::new(Blank::new())),
            over: now
                + match early {
                    EarlySize::SentAgain => WITH_NO_TEXT,
                    EarlySize::Held => HELD_WITH_NO_TEXT,
                },
        }
    }

    /// The program wrote `bytes`.
    pub(crate) fn wrote(&mut self, bytes: &[u8], now: Instant) {
        if let FirstSize::Opening { blank, over, .. } = self
            && let Some(screen) = blank
        {
            screen.screen.process(bytes);
            if screen.shows_its_own() {
                *blank = None;
                *over = (*over).min(now + AFTER_FIRST_TEXT);
            }
        }
    }

    /// `bytes` go to the program. A terminal's own answers and reports are not typed, and
    /// ConPTY asks for one before the program starts.
    pub(crate) fn typed(&mut self, bytes: &[u8]) {
        if let FirstSize::Opening { early, blank, .. } = self
            && !is_cursor_answer(bytes)
            && !is_focus_report(bytes)
        {
            match early {
                EarlySize::SentAgain => *blank = None,
                EarlySize::Held => {
                    if let Some(screen) = blank {
                        screen.typed(bytes);
                    }
                }
            }
        }
    }

    /// The session's size changed. Whether its terminal is to be told now.
    #[must_use]
    pub(crate) fn resized(&mut self, now: Instant) -> bool {
        match self {
            FirstSize::Opening { over, .. } if now >= *over => {
                *self = FirstSize::Settled;
                true
            }
            FirstSize::Opening { early, changed, .. } => {
                *changed = true;
                match early {
                    EarlySize::SentAgain => true,
                    EarlySize::Held => false,
                }
            }
            FirstSize::Settled | FirstSize::Stepped { .. } => true,
        }
    }

    /// When [`FirstSize::next`] has a size to send, if it is to have one.
    pub(crate) fn due(&self) -> Option<Instant> {
        match self {
            FirstSize::Opening {
                changed: true,
                over,
                ..
            } => Some(*over),
            FirstSize::Stepped { until } => Some(*until),
            FirstSize::Settled | FirstSize::Opening { changed: false, .. } => None,
        }
    }

    /// What to tell the terminal now that it is due, the session's size being `size`: that size
    /// when it was held, and else a row less (or more, when it has only one), and the next time
    /// `size`. For the terminal alone: the session's size, its copy of the screen and its views
    /// do not change.
    pub(crate) fn next(&mut self, size: TerminalSize, now: Instant) -> TerminalSize {
        match self {
            FirstSize::Opening {
                early: EarlySize::SentAgain,
                ..
            } => {
                *self = FirstSize::Stepped { until: now + STEP };
                TerminalSize {
                    rows: if size.rows > 1 { size.rows - 1 } else { 2 },
                    ..size
                }
            }
            FirstSize::Opening {
                early: EarlySize::Held,
                ..
            }
            | FirstSize::Stepped { .. }
            | FirstSize::Settled => {
                *self = FirstSize::Settled;
                size
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// One whose size changed as it opened.
    fn changed(early: EarlySize, start: Instant) -> FirstSize {
        let mut first = FirstSize::opening(early, start);
        assert_eq!(first.resized(start), early == EarlySize::SentAgain);
        first
    }

    #[test]
    fn the_first_text_marks_the_moment_and_control_codes_do_not() {
        let start = Instant::now();
        let mut first = changed(EarlySize::SentAgain, start);
        first.wrote(b"\x1b[?9001h\x1b[?1004h\x1b]0;docker.exe\x07\r\n", start);
        assert_eq!(first.due(), Some(start + WITH_NO_TEXT));
        first.wrote(b"~ # ", start + ms(300));
        assert_eq!(first.due(), Some(start + ms(300) + AFTER_FIRST_TEXT));
        // Only the first.
        first.wrote(b"ls", start + ms(400));
        assert_eq!(first.due(), Some(start + ms(300) + AFTER_FIRST_TEXT));
    }

    #[test]
    fn text_after_something_typed_may_be_its_echo_but_not_after_a_terminal_s_answer() {
        let start = Instant::now();
        let mut first = changed(EarlySize::SentAgain, start);
        first.typed(b"\x1b[1;1R");
        first.typed(b"\x1b[I");
        first.typed(b"ls\r");
        first.wrote(b"ls\r\n", start);
        assert_eq!(first.due(), Some(start + WITH_NO_TEXT));

        let mut first = changed(EarlySize::SentAgain, start);
        first.typed(b"\x1b[1;1R");
        first.typed(b"\x1b[I");
        first.wrote(b"~ # ", start);
        assert_eq!(first.due(), Some(start + AFTER_FIRST_TEXT));
        // Typed at the prompt, it changes nothing.
        first.typed(b"ls\r");
        assert_eq!(first.due(), Some(start + AFTER_FIRST_TEXT));
    }

    #[test]
    fn a_late_first_text_does_not_put_it_off() {
        let start = Instant::now();
        let mut first = changed(EarlySize::SentAgain, start);
        first.wrote(b"~ # ", start + WITH_NO_TEXT - ms(1));
        assert_eq!(first.due(), Some(start + WITH_NO_TEXT));
    }

    #[test]
    fn a_size_that_changes_once_the_opening_is_over_is_sent_at_once_and_not_again() {
        for early in [EarlySize::SentAgain, EarlySize::Held] {
            let start = Instant::now();
            let mut first = FirstSize::opening(early, start);
            first.wrote(b"~ # ", start);
            assert_eq!(first.due(), None);
            assert!(first.resized(start + AFTER_FIRST_TEXT));
            assert_eq!(first.due(), None);
            // Nor any after it.
            assert!(first.resized(start + AFTER_FIRST_TEXT + ms(1)));
            assert_eq!(first.due(), None);
        }
    }

    #[test]
    fn a_held_size_is_sent_once_as_it_is_by_then() {
        let start = Instant::now();
        let mut first = changed(EarlySize::Held, start);
        first.wrote(b"~ # ", start + ms(300));
        assert!(!first.resized(start + ms(400)));
        assert_eq!(first.due(), Some(start + ms(300) + AFTER_FIRST_TEXT));
        assert_eq!(first.next(SIZE, start + ms(800)), SIZE);
        assert_eq!(first.due(), None);
        assert!(first.resized(start + ms(801)));

        // A shell that shows nothing.
        let first = changed(EarlySize::Held, start);
        assert_eq!(first.due(), Some(start + HELD_WITH_NO_TEXT));
    }

    #[test]
    fn a_held_size_waits_for_text_that_is_not_the_echo_of_what_was_typed() {
        let start = Instant::now();
        let waits = Some(start + HELD_WITH_NO_TEXT);
        let over = Some(start + ms(300) + AFTER_FIRST_TEXT);
        let typed = |bytes: &[u8]| {
            let mut first = changed(EarlySize::Held, start);
            first.typed(bytes);
            first
        };

        let mut first = typed(b"ls /\r");
        first.wrote(b"ls /\r\n", start);
        assert_eq!(first.due(), waits);
        first.wrote(b"/ # ", start + ms(300));
        assert_eq!(first.due(), over);

        // Control characters, some typed after others were echoed, one deleted.
        let mut first = typed(b"lz\x7f");
        first.wrote(b"lz\x08 \x08", start);
        first.typed(b"s\x1b[A\x12\r");
        first.wrote(b"s^[[A^R\r\n", start);
        assert_eq!(first.due(), waits);

        // A prompt that could be the echo: the shell shows the line again.
        let mut first = typed(b"# $\r");
        first.wrote(b"# $\r\n# ", start + ms(300));
        assert_eq!(first.due(), over);
        let mut first = typed(b"# #\r");
        first.wrote(b"# ", start);
        assert_eq!(first.due(), waits);
        first.wrote(b"# #\r\n", start + ms(300));
        assert_eq!(first.due(), over);

        // What is not ASCII says nothing once something was typed, and counts when nothing was.
        let mut first = typed("ñ\r".as_bytes());
        first.wrote("Ã±\r\n".as_bytes(), start);
        assert_eq!(first.due(), waits);
        let mut first = changed(EarlySize::Held, start);
        first.wrote("❯ ".as_bytes(), start + ms(300));
        assert_eq!(first.due(), over);
    }

    #[test]
    fn it_ends_on_the_size_of_that_moment_once() {
        let start = Instant::now();
        let mut first = changed(EarlySize::SentAgain, start);
        let step = first.next(SIZE, start + WITH_NO_TEXT);
        assert_eq!(step, TerminalSize { rows: 23, ..SIZE });
        assert_eq!(first.due(), Some(start + WITH_NO_TEXT + STEP));
        let now = TerminalSize { cols: 90, rows: 1 };
        assert!(first.resized(start + WITH_NO_TEXT + ms(1)));
        assert_eq!(first.next(now, start + WITH_NO_TEXT + STEP), now);
        assert_eq!(first.due(), None);
    }
}
