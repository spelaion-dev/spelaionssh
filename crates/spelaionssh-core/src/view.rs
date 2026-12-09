//! How a session's output reaches a view, and how a view holds it back (ADR-005).
//!
//! A session's output is one stream of bytes, counted from 0 since the session opened. The
//! core keeps the most recent part of it. A view that attaches is sent that part first, then
//! the core's copy of the screen drawn on top (ADR-020), then the live stream, always in
//! order and with no byte twice: every [`OutputBatch`] says where in the stream it starts. A view acknowledges how far it has drawn; while the slowest
//! attached view is [`HIGH_WATER_BYTES`] or more behind, the session reads nothing more from
//! the network, so a flood slows the server instead of growing the app.
//!
//! The figures are the ones phase 0 measured (ADR-005's evidence): batches of 256 KiB and a
//! high-water mark of 1 MiB kept at most 1.25 MiB sent and not drawn.

use serde::{Deserialize, Serialize};

use crate::session::{SessionState, ViewId};

/// The most bytes in one [`OutputBatch`]. A batch leaves when it is this full, or when the
/// view's frame ends, whichever comes first.
pub const BATCH_MAX_BYTES: usize = 256 * 1024;

/// Sent and not acknowledged bytes at which a session stops reading from the network.
pub const HIGH_WATER_BYTES: u64 = 1024 * 1024;

/// How much of its most recent output a session keeps, to rebuild a view that attaches,
/// unless the person's settings say otherwise. It counts in PERF-4's memory per session.
pub const RECENT_OUTPUT_DEFAULT_BYTES: usize = 1024 * 1024;

/// A piece of a session's output: raw bytes, never text, never re-encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputBatch {
    /// Where in the session's output stream the first byte is.
    pub offset: u64,
    pub bytes: Vec<u8>,
}

impl OutputBatch {
    /// The offset right after the last byte: what a view acknowledges once it has drawn it.
    pub fn end(&self) -> u64 {
        self.offset + self.bytes.len() as u64
    }
}

/// The other end of a view is gone: its window closed or its page reloaded. The core detaches
/// the view; the session goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the view is gone")]
pub struct ViewGone;

/// Where the core sends what one view shows. An adapter implements it over its own channel
/// to the page; the tests implement it in memory.
///
/// Neither method blocks: they hand the value over and return. Holding the session back is
/// done with acknowledgements, not by being slow here.
pub trait ViewSink: Send + Sync {
    /// The next bytes for this view, in order.
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone>;
    /// The core's copy of the session's screen, sent once on attaching, after the batches
    /// that replay the recent output and before the live stream (ADR-020). Raw bytes to
    /// write to the terminal like a batch, drawn on top of what the replay left. They are
    /// not part of the stream and have no offset: the live stream goes on from where the
    /// last batch before them ended.
    fn screen(&self, drawing: Vec<u8>) -> Result<(), ViewGone>;
    /// The session's state changed. Also sent once on attaching, before any output.
    fn state(&self, state: &SessionState) -> Result<(), ViewGone>;
}

/// Whether a session whose slowest view has acknowledged up to `acknowledged`, of `sent`
/// bytes sent, must stop reading from the network.
pub fn over_high_water(sent: u64, acknowledged: u64) -> bool {
    sent.saturating_sub(acknowledged) >= HIGH_WATER_BYTES
}

/// Who wrote input to a session. It decides whether an input group repeats it (ADR-009).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "view", rename_all = "snake_case")]
pub enum InputOrigin {
    /// Typed or pasted in a view: repeated to the session's group.
    View(ViewId),
    /// A line sent to chosen sessions from the command bar, or a snippet: it goes to those, not
    /// to groups.
    CommandBar,
    /// An agent: never repeated.
    Agent,
}

impl InputOrigin {
    /// Whether it comes from a person's terminal.
    pub fn is_view(self) -> bool {
        match self {
            InputOrigin::View(_) => true,
            InputOrigin::CommandBar | InputOrigin::Agent => false,
        }
    }

    /// Whether the session's input group, if it is in one, receives this input too.
    pub fn reaches_group(self) -> bool {
        match self {
            InputOrigin::View(_) => true,
            InputOrigin::CommandBar | InputOrigin::Agent => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_ends_where_the_next_one_starts() {
        let batch = OutputBatch {
            offset: 4096,
            bytes: vec![0; 100],
        };
        assert_eq!(batch.end(), 4196);
    }

    #[test]
    fn reading_stops_at_the_high_water_mark_and_not_before() {
        assert!(!over_high_water(HIGH_WATER_BYTES - 1, 0));
        assert!(over_high_water(HIGH_WATER_BYTES, 0));
        assert!(!over_high_water(
            10 * HIGH_WATER_BYTES,
            10 * HIGH_WATER_BYTES - 1
        ));
    }

    #[test]
    fn an_acknowledgement_past_what_was_sent_does_not_wrap() {
        assert!(!over_high_water(100, 200));
    }

    #[test]
    fn only_what_a_person_types_in_a_view_reaches_the_group() {
        assert!(InputOrigin::View(ViewId(1)).reaches_group());
        assert!(!InputOrigin::CommandBar.reaches_group());
        assert!(!InputOrigin::Agent.reaches_group());
    }
}
