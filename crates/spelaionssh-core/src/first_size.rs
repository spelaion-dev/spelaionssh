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

/// How long the terminal stays one row less. On Unix the client is told of each change, but on
/// Windows, here or on the server, it looks at its console's size now and then: with this
/// machine's `docker`, a step of 0 or 50 ms was never seen (0 of 10) and one of 150 ms or more
/// always was (20 of 20).
const STEP: Duration = Duration::from_millis(400);

/// Whether a session's size is to be sent once more, and when.
pub(crate) enum FirstSize {
    /// Nothing to send: not a container's shell, or its opening is over.
    Settled,
    /// The client may still miss a change of size.
    Opening {
        /// The size changed since the session asked for its terminal.
        changed: bool,
        /// What the program shows, until it shows some text or something is typed.
        blank: Option<Box<vt100::Parser>>,
        /// When the client is surely watching.
        over: Instant,
    },
    /// The terminal is one row less than the session's, until then.
    Stepped { until: Instant },
}

impl FirstSize {
    /// The program of a container's or a pod's shell starts at `now`. `changed`: the size is
    /// already another than the one its terminal was asked for with.
    pub(crate) fn opening(changed: bool, now: Instant) -> Self {
        FirstSize::Opening {
            changed,
            blank: Some(Box::new(vt100::Parser::new(24, 80, 0))),
            over: now + WITH_NO_TEXT,
        }
    }

    /// The program wrote `bytes`.
    pub(crate) fn wrote(&mut self, bytes: &[u8], now: Instant) {
        if let FirstSize::Opening { blank, over, .. } = self
            && let Some(screen) = blank
        {
            screen.process(bytes);
            if !screen.screen().contents().trim().is_empty() {
                *blank = None;
                *over = (*over).min(now + AFTER_FIRST_TEXT);
            }
        }
    }

    /// `bytes` go to the program. A terminal's own answers and reports are not typed, and
    /// ConPTY asks for one before the program starts.
    pub(crate) fn typed(&mut self, bytes: &[u8]) {
        if let FirstSize::Opening { blank, .. } = self
            && !is_cursor_answer(bytes)
            && !is_focus_report(bytes)
        {
            *blank = None;
        }
    }

    /// The session's size changed, and its terminal was told.
    pub(crate) fn resized(&mut self, now: Instant) {
        match self {
            FirstSize::Opening { over, .. } if now >= *over => *self = FirstSize::Settled,
            FirstSize::Opening { changed, .. } => *changed = true,
            FirstSize::Settled | FirstSize::Stepped { .. } => {}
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

    /// What to tell the terminal now that it is due, the session's size being `size`: a row
    /// less (or more, when it has only one), and the next time `size`. For the terminal alone:
    /// the session's size, its copy of the screen and its views do not change.
    pub(crate) fn next(&mut self, size: TerminalSize, now: Instant) -> TerminalSize {
        match self {
            FirstSize::Opening { .. } => {
                *self = FirstSize::Stepped { until: now + STEP };
                TerminalSize {
                    rows: if size.rows > 1 { size.rows - 1 } else { 2 },
                    ..size
                }
            }
            FirstSize::Stepped { .. } | FirstSize::Settled => {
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

    #[test]
    fn the_first_text_marks_the_moment_and_control_codes_do_not() {
        let start = Instant::now();
        let mut first = FirstSize::opening(true, start);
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
        let mut first = FirstSize::opening(true, start);
        first.typed(b"\x1b[1;1R");
        first.typed(b"\x1b[I");
        first.typed(b"ls\r");
        first.wrote(b"ls\r\n", start);
        assert_eq!(first.due(), Some(start + WITH_NO_TEXT));

        let mut first = FirstSize::opening(true, start);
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
        let mut first = FirstSize::opening(true, start);
        first.wrote(b"~ # ", start + WITH_NO_TEXT - ms(1));
        assert_eq!(first.due(), Some(start + WITH_NO_TEXT));
    }

    #[test]
    fn a_size_that_changes_once_the_opening_is_over_is_not_sent_again() {
        let start = Instant::now();
        let mut first = FirstSize::opening(false, start);
        first.wrote(b"~ # ", start);
        assert_eq!(first.due(), None);
        first.resized(start + AFTER_FIRST_TEXT);
        assert_eq!(first.due(), None);
        // Nor any after it.
        first.resized(start + AFTER_FIRST_TEXT + ms(1));
        assert_eq!(first.due(), None);
    }

    #[test]
    fn it_ends_on_the_size_of_that_moment_once() {
        let start = Instant::now();
        let mut first = FirstSize::opening(false, start);
        first.resized(start);
        let step = first.next(SIZE, start + WITH_NO_TEXT);
        assert_eq!(step, TerminalSize { rows: 23, ..SIZE });
        assert_eq!(first.due(), Some(start + WITH_NO_TEXT + STEP));
        let now = TerminalSize { cols: 90, rows: 1 };
        first.resized(start + WITH_NO_TEXT + ms(1));
        assert_eq!(first.next(now, start + WITH_NO_TEXT + STEP), now);
        assert_eq!(first.due(), None);
    }
}
