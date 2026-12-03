//! While the person types into a session, every other session sends its output at a gentler
//! pace (SSH-112, ADR-005's evidence): at most one batch per frame, of at most
//! [`TYPING_BATCH_MAX_BYTES`]. A window's sessions share one way to the page, and a flood's
//! batches arriving back to back are what a key typed into another session waits behind:
//! measured with phase 0's spike, the 95th percentile of that key went from 13 to 16 ms down to
//! 5 to 8 ms on Windows. The flood is not lost, only slower: what it does not send, it does not
//! read from the network (backpressure, ADR-005). Once nothing has been typed for
//! [`TYPING_WINDOW`], it goes back to full speed. The session typed into is never held back:
//! its echo is what the person waits for.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::session::SessionId;

/// How long after a key the other sessions keep the gentler pace.
pub(crate) const TYPING_WINDOW: Duration = Duration::from_millis(250);

/// One batch per frame, at 60 frames a second.
pub(crate) const FRAME: Duration = Duration::from_millis(16);

/// The largest batch another session sends while one is typed into: half of
/// [`crate::view::BATCH_MAX_BYTES`]. Smaller made no difference to the key in the spike, and
/// only slowed the flood more.
pub(crate) const TYPING_BATCH_MAX_BYTES: usize = 128 * 1024;

/// The last key the person typed, and into which session: shared by every session of the
/// core. Only a person's typing in a view counts, never an agent's or the command bar's.
#[derive(Debug)]
pub(crate) struct Typing {
    epoch: Instant,
    /// Microseconds from `epoch` to the last key, plus one; 0 before the first.
    last: AtomicU64,
    session: AtomicU64,
}

impl Typing {
    pub(crate) fn new() -> Self {
        Self {
            epoch: Instant::now(),
            last: AtomicU64::new(0),
            session: AtomicU64::new(u64::MAX),
        }
    }

    /// The person typed into `session` at `at`.
    pub(crate) fn typed(&self, session: SessionId, at: Instant) {
        self.session.store(session.0, Ordering::Release);
        let micros = at.saturating_duration_since(self.epoch).as_micros();
        self.last.store(
            u64::try_from(micros).unwrap_or(u64::MAX - 1) + 1,
            Ordering::Release,
        );
    }

    /// Whether the person typed into a session other than `session` within
    /// [`TYPING_WINDOW`] of `now`.
    pub(crate) fn elsewhere(&self, session: SessionId, now: Instant) -> bool {
        let last = self.last.load(Ordering::Acquire);
        if last == 0 || self.session.load(Ordering::Acquire) == session.0 {
            return false;
        }
        let at = self.epoch + Duration::from_micros(last - 1);
        now.saturating_duration_since(at) < TYPING_WINDOW
    }
}

/// When a session may send its next batch: at once (`None`), or, while another session is
/// typed into, a frame after its last one.
pub(crate) fn next_send(typing_elsewhere: bool, last_sent: Option<Instant>) -> Option<Instant> {
    match (typing_elsewhere, last_sent) {
        (true, Some(last)) => Some(last + FRAME),
        (true, None) | (false, _) => None,
    }
}

/// The largest batch a session gathers now.
pub(crate) fn batch_max(typing_elsewhere: bool) -> usize {
    if typing_elsewhere {
        TYPING_BATCH_MAX_BYTES
    } else {
        crate::view::BATCH_MAX_BYTES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: SessionId = SessionId(1);
    const B: SessionId = SessionId(2);

    #[test]
    fn before_any_key_nothing_is_held_back() {
        let typing = Typing::new();
        assert!(!typing.elsewhere(A, Instant::now()));
        assert!(!typing.elsewhere(B, Instant::now()));
    }

    #[test]
    fn a_key_holds_back_the_other_sessions_and_never_its_own() {
        let typing = Typing::new();
        let now = Instant::now();
        typing.typed(A, now);
        assert!(
            !typing.elsewhere(A, now),
            "the session typed into keeps its pace"
        );
        assert!(typing.elsewhere(B, now));
        assert!(typing.elsewhere(B, now + TYPING_WINDOW - Duration::from_millis(1)));
    }

    #[test]
    fn the_gentler_pace_ends_once_nothing_is_typed_for_the_window() {
        let typing = Typing::new();
        let now = Instant::now();
        typing.typed(A, now);
        assert!(!typing.elsewhere(B, now + TYPING_WINDOW));
        typing.typed(A, now + TYPING_WINDOW);
        assert!(typing.elsewhere(B, now + TYPING_WINDOW + Duration::from_millis(100)));
    }

    #[test]
    fn typing_into_another_session_moves_the_hold() {
        let typing = Typing::new();
        let now = Instant::now();
        typing.typed(A, now);
        typing.typed(B, now);
        assert!(typing.elsewhere(A, now));
        assert!(!typing.elsewhere(B, now));
    }

    #[test]
    fn while_another_session_is_typed_into_a_batch_leaves_once_a_frame() {
        let last = Instant::now();
        assert_eq!(next_send(true, Some(last)), Some(last + FRAME));
        assert_eq!(next_send(true, None), None, "a first batch leaves at once");
        assert_eq!(next_send(false, Some(last)), None);
        assert_eq!(batch_max(true), 128 * 1024);
        assert_eq!(batch_max(false), crate::view::BATCH_MAX_BYTES);
    }
}
