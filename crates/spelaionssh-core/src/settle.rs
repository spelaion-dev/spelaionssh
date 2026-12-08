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
//! So after a view sends a cursor position answer, the next input of that session waits until
//! [`SETTLE`] has passed since the answer, then goes. Nothing is dropped, reordered, repeated or
//! added: only that one moment, once per prompt, waits. Input that is not right after an answer
//! never waits.

use std::time::{Duration, Instant};

/// How long after a cursor position answer the next input waits for, at most.
pub(crate) const SETTLE: Duration = Duration::from_millis(100);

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

/// A session's last cursor position answer, and what the input after it waits.
#[derive(Debug, Default)]
pub(crate) struct AfterAnswer {
    answered: Option<Instant>,
}

impl AfterAnswer {
    /// How long a view's input `bytes`, written at `now`, waits before it goes: nothing, but
    /// for the first input after a cursor position answer, until [`SETTLE`] has passed since it.
    pub(crate) fn wait_for(&mut self, bytes: &[u8], now: Instant) -> Duration {
        if is_cursor_answer(bytes) {
            self.answered = Some(now);
            return Duration::ZERO;
        }
        self.answered.take().map_or(Duration::ZERO, |at| {
            SETTLE.saturating_sub(now.saturating_duration_since(at))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // The first key 10 ms later waits the other 90.
        let key = start + Duration::from_millis(10);
        assert_eq!(after.wait_for(b"e", key), Duration::from_millis(90));
        // The keys after it go at once.
        assert_eq!(after.wait_for(b"c", key), Duration::ZERO);
        // A key long after an answer does not wait.
        assert_eq!(after.wait_for(b"\x1b[2;5R", start), Duration::ZERO);
        assert_eq!(
            after.wait_for(b"h", start + Duration::from_secs(1)),
            Duration::ZERO
        );
    }
}
