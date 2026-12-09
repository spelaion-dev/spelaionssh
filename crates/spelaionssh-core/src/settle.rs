//! What the person types right after their terminal answers "where is the cursor" (SSH-184).
//!
//! BusyBox's `ash` (Alpine hosts and most containers) asks the terminal where its cursor is at
//! every prompt (`ESC[6n`), and drops the keys that reach it in the first moments after the
//! answer: typed at once, its first characters are lost. Measured against testing/docker's
//! BusyBox 1.37 with OpenSSH's own client: keys sent up to 10 ms after the answer were lost, keys
//! sent 50 ms after it never were. A terminal answers as soon as it reads the question, so
//! someone who types at the prompt as it appears loses what they typed, over SSH, Telnet or a
//! local pseudo-terminal alike.
//!
//! So after a view sends a cursor position answer, the next input of that session (a view's, the
//! command bar's, a snippet's or an agent's) waits until [`SETTLE`] has passed since the
//! answer, then goes. Only a view's input can be the answer. Nothing is dropped, reordered, repeated or
//! added: only that one moment, once per prompt, waits. Input that is not right after an answer
//! never waits.
//!
//! Behind ConPTY (a local session on Windows) no view ever answers: ConPTY answers the program's
//! question itself, and the question never reaches the core (SSH-214, measured through `docker
//! exec -it` and `kubectl exec -it`: the first 10 bytes typed as the prompt appeared were lost
//! every time, none from 60 ms after it). The only sign of that moment is the program's output,
//! which ConPTY draws right after it has answered. So there [`AfterConPtyOutput`] holds the
//! first input after the session starts, or after an Enter, until [`CONPTY_PROMPT_HOLD`] has
//! passed since the program's last output, when that output is more recent. ConPTY has
//! answered before it draws the output, so the hold starts after the answer, as [`SETTLE`]
//! does.
//!
//! What neither can cover (SSH-234): a shell that does not run for longer than the wait after
//! its question was answered, so that it reads the answer and the keys typed after it in one
//! read. Nothing reaches the person's side when the shell reads its answer, so no wait can mark
//! it, behind ConPTY or over SSH. Measured with testing/docker's `app` held to 5 ms of CPU every
//! second: the first 10 bytes of a line typed at the prompt were lost in 1 run of 10 through
//! this machine's `docker exec` (the shell read them 840 ms after the core sent them), and in 5
//! of 12 through `docker exec` over SSH. The guide says so (`docs/guide/containers.md`).

use std::time::{Duration, Instant};

/// How long after a cursor position answer the next input waits for, at most. 50 ms was enough
/// for a shell that runs when it likes (SSH-184), but a container held to its CPU limit runs only
/// in slices of the limit's period, 100 ms for Docker's `--cpus` and Kubernetes: its shell can
/// read the answer up to a period late, and the engine, outside the limit, puts the keys beside
/// it. Measured with testing/docker's `limited` (2 ms of every 100 ms) through `docker exec` over
/// SSH: 4 of 15 lines typed at the prompt lost their first 10 bytes with 100 ms, none with the
/// 150 ms of the ConPTY hold (SSH-234).
pub(crate) const SETTLE: Duration = Duration::from_millis(150);

/// How long after the program's output, behind ConPTY, the first input after the start or an
/// Enter waits for, at most (SSH-214). Keys reached BusyBox's shell whole from 60 ms after its
/// prompt in every run measured (`docs/agent-map/core.md`, "Typing at a BusyBox prompt"); this
/// leaves room for a slower engine, and for a container held to a CPU limit of the usual 100 ms
/// period (SSH-234: none of 30 lines lost with testing/docker's `app` at 2 or 5 ms of every
/// 100 ms, nor of 70 with the machine or Docker's virtual machine loaded).
pub(crate) const CONPTY_PROMPT_HOLD: Duration = Duration::from_millis(150);

/// Whether `bytes`, a view's input as one write, is a terminal's cursor position answer:
/// `ESC [ row ; col R`, or `ESC [ ? row ; col R`, whole. A key that happens to have that form
/// (a modified F3, `ESC [ 1 ; m R`) only waits a moment longer: nothing is lost.
pub(crate) fn is_cursor_answer(bytes: &[u8]) -> bool {
    let Some(rest) = bytes.strip_prefix(b"\x1b[") else {
        return false;
    };
    let rest = rest.strip_prefix(b"?").unwrap_or(rest);
    let Some(numbers) = rest.strip_suffix(b"R") else {
        return false;
    };
    let mut parts = numbers.split(|byte| *byte == b';');
    let number = |part: Option<&[u8]>| {
        part.is_some_and(|part| !part.is_empty() && part.iter().all(u8::is_ascii_digit))
    };
    number(parts.next()) && number(parts.next()) && parts.next().is_none()
}

/// Whether `bytes`, a view's input as one write, is a terminal's focus report: `ESC [ I` when
/// it takes the focus, `ESC [ O` when it loses it, sent on their own once a program has asked
/// for them (`ESC [ ? 1004 h`; ConPTY asks as it starts, SSH-227). Like a cursor answer, it is
/// the terminal's, not the person's input.
pub(crate) fn is_focus_report(bytes: &[u8]) -> bool {
    matches!(bytes, b"\x1b[I" | b"\x1b[O")
}

/// A session's last cursor position answer, and what the input after it waits.
#[derive(Debug, Default)]
pub(crate) struct AfterAnswer {
    answered: Option<Instant>,
}

impl AfterAnswer {
    /// How long a view's input `bytes`, written at `now`, waits before it goes: nothing, but
    /// for the first input after a cursor position answer, until [`SETTLE`] has passed since it.
    /// A focus report goes at once and leaves the wait to the person's input after it.
    pub(crate) fn wait_for(&mut self, bytes: &[u8], now: Instant) -> Duration {
        if is_cursor_answer(bytes) {
            self.answered = Some(now);
            return Duration::ZERO;
        }
        if is_focus_report(bytes) {
            return Duration::ZERO;
        }
        self.wait_after(now)
    }

    /// How long input that is not a view's (the command bar's, a snippet, an agent's), written
    /// at `now`, waits: as a view's that is not an answer does. It is never an answer itself.
    pub(crate) fn wait_after(&mut self, now: Instant) -> Duration {
        self.answered.take().map_or(Duration::ZERO, |at| {
            SETTLE.saturating_sub(now.saturating_duration_since(at))
        })
    }
}

/// Behind ConPTY: when the program last wrote, and whether the next input is the first since
/// the start or an Enter. Everywhere else (a server's session, or a local one on a system
/// without ConPTY) it never holds anything.
#[derive(Debug, Default)]
pub(crate) struct AfterConPtyOutput {
    behind_conpty: bool,
    first: bool,
    output: Option<Instant>,
}

impl AfterConPtyOutput {
    /// A local session's: it holds only on Windows, where its pseudo-terminal is ConPTY.
    pub(crate) fn local() -> Self {
        Self::new(cfg!(windows))
    }

    pub(crate) fn new(behind_conpty: bool) -> Self {
        Self {
            behind_conpty,
            first: true,
            output: None,
        }
    }

    /// The program wrote, at `now`.
    pub(crate) fn output(&mut self, now: Instant) {
        if self.behind_conpty {
            self.output = Some(now);
        }
    }

    /// How long a view's input `bytes`, written at `now`, waits before it goes: nothing, but for
    /// the first input since the start or an Enter, until [`CONPTY_PROMPT_HOLD`] has passed
    /// since the program last wrote. A terminal's own cursor answer or focus report is not the
    /// person's input: it neither waits nor counts as the first (SSH-227: a terminal taking the
    /// focus before the prompt used the hold up).
    pub(crate) fn wait_for(&mut self, bytes: &[u8], now: Instant) -> Duration {
        if !self.behind_conpty || is_cursor_answer(bytes) || is_focus_report(bytes) {
            return Duration::ZERO;
        }
        let wait = if std::mem::take(&mut self.first) {
            self.output.map_or(Duration::ZERO, |at| {
                CONPTY_PROMPT_HOLD.saturating_sub(now.saturating_duration_since(at))
            })
        } else {
            Duration::ZERO
        };
        // Enter brings the next prompt, and with it the next question.
        if bytes.iter().any(|byte| matches!(byte, b'\r' | b'\n')) {
            self.first = true;
        }
        wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_that_is_not_a_view_s_waits_after_an_answer_and_is_never_one() {
        let now = Instant::now();
        let mut after = AfterAnswer::default();
        assert_eq!(after.wait_for(b"[1;5R", now), Duration::ZERO);
        // The command bar's line, 10 ms after the answer: it waits the rest.
        assert_eq!(
            after.wait_after(now + Duration::from_millis(10)),
            SETTLE - Duration::from_millis(10)
        );
        // Once per answer.
        assert_eq!(
            after.wait_after(now + Duration::from_millis(20)),
            Duration::ZERO
        );
    }

    #[test]
    fn only_a_whole_cursor_position_answer_counts() {
        assert!(is_cursor_answer(b"\x1b[1;5R"));
        assert!(is_cursor_answer(b"\x1b[24;80R"));
        assert!(is_cursor_answer(b"\x1b[?3;1R"));
        for not_one in [
            &b"\x1b[1;5"[..],
            b"\x1b[;5R",
            b"\x1b[1;R",
            b"\x1b[1;2;3R",
            b"x\x1b[1;5R",
            b"\x1b[1;5Rx",
            b"\x1b[AR",
            b"ls\r",
            b"",
        ] {
            assert!(!is_cursor_answer(not_one), "{not_one:?}");
        }
    }

    #[test]
    fn the_input_right_after_an_answer_waits_out_the_moment_and_nothing_else_waits() {
        let start = Instant::now();
        let mut after = AfterAnswer::default();
        assert_eq!(after.wait_for(b"l", start), Duration::ZERO);
        assert_eq!(after.wait_for(b"\x1b[1;5R", start), Duration::ZERO);
        // The first key 10 ms later waits the rest.
        let key = start + Duration::from_millis(10);
        assert_eq!(
            after.wait_for(b"e", key),
            SETTLE - Duration::from_millis(10)
        );
        // The keys after it go at once.
        assert_eq!(after.wait_for(b"c", key), Duration::ZERO);
        // A key long after an answer does not wait.
        assert_eq!(after.wait_for(b"\x1b[2;5R", start), Duration::ZERO);
        assert_eq!(
            after.wait_for(b"h", start + Duration::from_secs(1)),
            Duration::ZERO
        );
    }

    #[test]
    fn behind_conpty_the_first_input_after_output_waits_at_most_the_hold() {
        let start = Instant::now();
        let mut after = AfterConPtyOutput::new(true);
        // The prompt drawn; the first key 20 ms after it waits the rest of the hold.
        after.output(start);
        let key = start + Duration::from_millis(20);
        assert_eq!(
            after.wait_for(b"e", key),
            CONPTY_PROMPT_HOLD - Duration::from_millis(20)
        );
        // The keys after it, and their echo, go at once: typing is never slowed.
        after.output(key);
        assert_eq!(after.wait_for(b"c", key), Duration::ZERO);
        assert_eq!(after.wait_for(b"h", key), Duration::ZERO);
        // Enter brings a prompt: the first key after it waits again, never longer than the hold.
        assert_eq!(after.wait_for(b"o\r", key), Duration::ZERO);
        let prompt = key + Duration::from_millis(5);
        after.output(prompt);
        assert_eq!(after.wait_for(b"l", prompt), CONPTY_PROMPT_HOLD);
        assert_eq!(after.wait_for(b"s", prompt), Duration::ZERO);
    }

    #[test]
    fn behind_conpty_nothing_waits_long_after_the_output_or_with_no_output() {
        let start = Instant::now();
        // No output yet: the first key goes at once.
        let mut after = AfterConPtyOutput::new(true);
        assert_eq!(after.wait_for(b"e", start), Duration::ZERO);
        // Output long before the first key after an Enter: it goes at once.
        let mut after = AfterConPtyOutput::new(true);
        after.output(start);
        assert_eq!(
            after.wait_for(b"e", start + CONPTY_PROMPT_HOLD),
            Duration::ZERO
        );
        assert_eq!(after.wait_for(b"\r", start), Duration::ZERO);
        after.output(start);
        assert_eq!(
            after.wait_for(b"x", start + Duration::from_secs(1)),
            Duration::ZERO
        );
    }

    #[test]
    fn a_cursor_answer_behind_conpty_neither_waits_nor_counts_as_the_first_key() {
        let start = Instant::now();
        let mut after = AfterConPtyOutput::new(true);
        after.output(start);
        assert_eq!(after.wait_for(b"\x1b[1;1R", start), Duration::ZERO);
        assert_eq!(after.wait_for(b"e", start), CONPTY_PROMPT_HOLD);
    }

    #[test]
    fn a_focus_report_is_only_a_focus_report_whole() {
        assert!(is_focus_report(b"\x1b[I"));
        assert!(is_focus_report(b"\x1b[O"));
        for not_one in [
            &b"I"[..],
            b"\x1b[Ix",
            b"\x1b[1I",
            b"\x1bOI",
            b"\x1b[i",
            b"\x1b[I\x1b[O",
        ] {
            assert!(!is_focus_report(not_one), "{not_one:?}");
        }
    }

    #[test]
    fn a_focus_report_behind_conpty_neither_waits_nor_uses_up_the_hold() {
        let start = Instant::now();
        let mut after = AfterConPtyOutput::new(true);
        // ConPTY starts, asking for focus reports; the terminal takes the focus at once.
        after.output(start);
        assert_eq!(after.wait_for(b"\x1b[I", start), Duration::ZERO);
        // The prompt; the first key 16 ms after it still waits the rest of the hold.
        let prompt = start + Duration::from_millis(160);
        after.output(prompt);
        let key = prompt + Duration::from_millis(16);
        assert_eq!(
            after.wait_for(b"e", key),
            CONPTY_PROMPT_HOLD - Duration::from_millis(16)
        );
        // Losing the focus mid-line holds nothing, nor does the line's next key.
        assert_eq!(after.wait_for(b"\x1b[O", key), Duration::ZERO);
        assert_eq!(after.wait_for(b"c", key), Duration::ZERO);
    }

    #[test]
    fn a_focus_report_after_a_cursor_answer_leaves_the_wait_to_the_next_key() {
        let start = Instant::now();
        let mut after = AfterAnswer::default();
        assert_eq!(after.wait_for(b"\x1b[1;1R", start), Duration::ZERO);
        assert_eq!(after.wait_for(b"\x1b[I", start), Duration::ZERO);
        assert_eq!(after.wait_for(b"e", start), SETTLE);
    }

    #[test]
    fn nothing_waits_where_there_is_no_conpty() {
        let start = Instant::now();
        let mut after = AfterConPtyOutput::new(false);
        after.output(start);
        assert_eq!(after.wait_for(b"e", start), Duration::ZERO);
        assert_eq!(after.wait_for(b"\r", start), Duration::ZERO);
        after.output(start);
        assert_eq!(after.wait_for(b"l", start), Duration::ZERO);
        // A server's session never feeds it, and holds nothing either.
        let mut server = AfterConPtyOutput::default();
        server.output(start);
        assert_eq!(server.wait_for(b"e", start), Duration::ZERO);
        // A local session holds only where its pseudo-terminal is ConPTY.
        let mut local = AfterConPtyOutput::local();
        local.output(start);
        let expected = if cfg!(windows) {
            CONPTY_PROMPT_HOLD
        } else {
            Duration::ZERO
        };
        assert_eq!(local.wait_for(b"e", start), expected);
    }
}
