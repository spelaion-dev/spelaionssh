//! A session's output stream and the most recent part of it, which the core keeps to rebuild
//! a view that attaches (ADR-005).

use std::collections::VecDeque;

use crate::view::{BATCH_MAX_BYTES, OutputBatch};

/// The most recent bytes of a session's output, and where they sit in the stream. The stream
/// is counted from 0 since the session opened and never restarts; only its last `capacity`
/// bytes are kept.
#[derive(Debug)]
pub(crate) struct RecentOutput {
    bytes: VecDeque<u8>,
    /// The offset of the first byte kept.
    start: u64,
    capacity: usize,
}

impl RecentOutput {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            bytes: VecDeque::new(),
            start: 0,
            capacity,
        }
    }

    /// The offset of the first byte still kept.
    pub(crate) fn start(&self) -> u64 {
        self.start
    }

    /// The offset right after the last byte: how much the session has output in all.
    pub(crate) fn end(&self) -> u64 {
        self.start + self.bytes.len() as u64
    }

    /// Appends `bytes` to the stream and forgets what no longer fits. Returns the batches
    /// they make, each at most [`BATCH_MAX_BYTES`], with their offsets.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Vec<OutputBatch> {
        let batches = batches(self.end(), bytes);
        self.bytes.extend(bytes);
        let excess = self.bytes.len().saturating_sub(self.capacity);
        if excess > 0 {
            self.bytes.drain(..excess);
            self.start += excess as u64;
        }
        batches
    }

    /// The bytes from `offset` to the end, if they are still kept.
    pub(crate) fn since(&self, offset: u64) -> Option<Vec<u8>> {
        let skip = usize::try_from(offset.checked_sub(self.start)?).ok()?;
        (skip <= self.bytes.len()).then(|| self.bytes.iter().skip(skip).copied().collect())
    }

    /// Everything kept, as batches of at most [`BATCH_MAX_BYTES`] from [`RecentOutput::start`]
    /// to [`RecentOutput::end`].
    pub(crate) fn replay(&self) -> Vec<OutputBatch> {
        let (front, back) = self.bytes.as_slices();
        let mut kept = Vec::with_capacity(self.bytes.len());
        kept.extend_from_slice(front);
        kept.extend_from_slice(back);
        batches(self.start, &kept)
    }
}

/// `bytes`, starting at `offset` of the stream, cut into batches of at most
/// [`BATCH_MAX_BYTES`].
fn batches(offset: u64, bytes: &[u8]) -> Vec<OutputBatch> {
    bytes
        .chunks(BATCH_MAX_BYTES)
        .scan(offset, |next, chunk| {
            let batch = OutputBatch {
                offset: *next,
                bytes: chunk.to_vec(),
            };
            *next = batch.end();
            Some(batch)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(batches: &[OutputBatch]) -> Vec<u8> {
        batches.iter().flat_map(|b| b.bytes.clone()).collect()
    }

    #[test]
    fn the_stream_counts_from_zero_and_keeps_only_its_most_recent_part() {
        let mut output = RecentOutput::new(10);
        let first = output.push(b"0123456");
        assert_eq!(first[0].offset, 0);
        let second = output.push(b"789abc");
        assert_eq!(second[0].offset, 7);
        assert_eq!(output.end(), 13);
        assert_eq!(output.start(), 3);
        let replay = output.replay();
        assert_eq!(replay[0].offset, 3);
        assert_eq!(joined(&replay), b"3456789abc");
    }

    #[test]
    fn a_batch_is_never_larger_than_the_maximum() {
        let mut output = RecentOutput::new(4 * BATCH_MAX_BYTES);
        let pushed = output.push(&vec![7; 2 * BATCH_MAX_BYTES + 5]);
        let sizes: Vec<usize> = pushed.iter().map(|b| b.bytes.len()).collect();
        assert_eq!(sizes, [BATCH_MAX_BYTES, BATCH_MAX_BYTES, 5]);
        // Each starts where the one before ended.
        for pair in pushed.windows(2) {
            assert_eq!(pair[0].end(), pair[1].offset);
        }
        let replay = output.replay();
        assert!(replay.iter().all(|b| b.bytes.len() <= BATCH_MAX_BYTES));
        assert_eq!(replay.last().map(OutputBatch::end), Some(output.end()));
    }

    #[test]
    fn the_end_of_the_stream_is_there_while_it_is_kept() {
        let mut output = RecentOutput::new(4);
        output.push(b"abcdef");
        assert_eq!(output.since(3).as_deref(), Some(&b"def"[..]));
        assert_eq!(output.since(6).as_deref(), Some(&b""[..]));
        assert_eq!(output.since(1), None);
        assert_eq!(output.since(7), None);
    }

    #[test]
    fn nothing_output_replays_nothing() {
        let output = RecentOutput::new(10);
        assert!(output.replay().is_empty());
        assert_eq!((output.start(), output.end()), (0, 0));
    }
}
