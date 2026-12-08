//! A session: something that produces bytes, pumped to the page over a Tauri channel as raw
//! bytes, in batches, and held back by what the page says it has drawn (ADR-005).

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::sync::{mpsc, Notify};

/// SSH-112: when a key was last typed into any session of the window, in milliseconds since
/// the app started. While it is recent, a flooding session sends at most
/// `SPIKE_TYPING_CEILING` bytes per frame (unset: no ceiling), so the typed key does not wait
/// behind its batches in the IPC the window shares.
pub static LAST_INPUT_MS: AtomicU64 = AtomicU64::new(0);
/// ...and which session it was typed into: that one's own output is never held back.
pub static LAST_INPUT_SESSION: AtomicU64 = AtomicU64::new(u64::MAX);
static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

pub fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// The typing ceiling, from the environment: (bytes per frame, how long after a key it holds).
fn typing_ceiling() -> Option<(usize, u64)> {
    let bytes: usize = std::env::var("SPIKE_TYPING_CEILING").ok()?.parse().ok()?;
    let window: u64 = std::env::var("SPIKE_TYPING_WINDOW_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(250);
    Some((bytes.max(1), window))
}

/// How the pump batches and when it stops reading.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FlowConfig {
    /// Largest batch sent in one channel message.
    pub batch_max: usize,
    /// Batches are spaced at least this far apart ("at most one per frame").
    pub frame_ms: u64,
    /// With `true`, a full batch is sent at once instead of waiting for the frame to end.
    pub flush_when_full: bool,
    /// The pump stops reading the source when this many bytes are sent and not yet drawn.
    pub high_water: u64,
    /// ...and reads again once the page is back under this.
    pub low_water: u64,
}

impl Default for FlowConfig {
    fn default() -> Self {
        Self {
            batch_max: 256 * 1024,
            frame_ms: 16,
            flush_when_full: true,
            high_water: 1024 * 1024,
            low_water: 256 * 1024,
        }
    }
}

#[derive(Default)]
pub struct Flow {
    pub sent: AtomicU64,
    pub acked: AtomicU64,
    pub messages: AtomicU64,
    pub max_outstanding: AtomicU64,
    pub pauses: AtomicU64,
    pub paused_us: AtomicU64,
    pub pump_us: AtomicU64,
    notify: Notify,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowStats {
    pub sent: u64,
    pub acked: u64,
    pub messages: u64,
    pub max_outstanding: u64,
    pub pauses: u64,
    pub paused_ms: f64,
    pub pump_ms: f64,
}

impl Flow {
    pub fn outstanding(&self) -> u64 {
        self.sent
            .load(Ordering::Acquire)
            .saturating_sub(self.acked.load(Ordering::Acquire))
    }

    /// The page drew `bytes` more.
    pub fn ack(&self, bytes: u64) {
        self.acked.fetch_add(bytes, Ordering::AcqRel);
        self.notify.notify_one();
    }

    pub fn stats(&self) -> FlowStats {
        FlowStats {
            sent: self.sent.load(Ordering::Acquire),
            acked: self.acked.load(Ordering::Acquire),
            messages: self.messages.load(Ordering::Acquire),
            max_outstanding: self.max_outstanding.load(Ordering::Acquire),
            pauses: self.pauses.load(Ordering::Acquire),
            paused_ms: self.paused_us.load(Ordering::Acquire) as f64 / 1000.0,
            pump_ms: self.pump_us.load(Ordering::Acquire) as f64 / 1000.0,
        }
    }
}

/// What a session reads from.
pub enum Source {
    /// A generator: as fast as it is asked, `remaining` bytes in all.
    Synthetic { block: Arc<Vec<u8>>, offset: usize, remaining: u64, tail: Vec<u8> },
    /// Whatever is written to the session comes back, as a remote echo would.
    Echo { rx: mpsc::UnboundedReceiver<Vec<u8>> },
    /// Bytes from elsewhere (the SSH shell), with a bounded queue so that not reading here
    /// holds the producer back.
    Stream { rx: mpsc::Receiver<Vec<u8>>, pending: Vec<u8> },
}

impl Source {
    /// Appends at most `max` bytes to `out`. `None` is the end of the source.
    async fn read(&mut self, out: &mut Vec<u8>, max: usize) -> Option<usize> {
        match self {
            Source::Synthetic { block, offset, remaining, tail } => {
                if *remaining == 0 {
                    return None;
                }
                // The last bytes are a marker line, so the page can check it lost nothing.
                let body_left = remaining.saturating_sub(tail.len() as u64);
                if body_left == 0 {
                    let n = tail.len().min(max).min(*remaining as usize);
                    out.extend(tail.drain(..n));
                    *remaining -= n as u64;
                    return Some(n);
                }
                let n = (block.len() - *offset).min(max).min(body_left as usize);
                out.extend_from_slice(&block[*offset..*offset + n]);
                *offset = (*offset + n) % block.len();
                *remaining -= n as u64;
                Some(n)
            }
            Source::Echo { rx } => {
                let mut chunk = rx.recv().await?;
                chunk.truncate(max);
                out.extend_from_slice(&chunk);
                Some(chunk.len())
            }
            Source::Stream { rx, pending } => {
                if pending.is_empty() {
                    *pending = rx.recv().await?;
                }
                let n = pending.len().min(max);
                out.extend(pending.drain(..n));
                Some(n)
            }
        }
    }
}

/// Reads the source and sends batches until the source ends.
pub async fn pump(
    id: u32,
    mut source: Source,
    channel: Channel<InvokeResponseBody>,
    flow: Arc<Flow>,
    config: FlowConfig,
) {
    let started = Instant::now();
    let frame = Duration::from_millis(config.frame_ms);
    let batch_max = config.batch_max.max(1);
    let mut batch: Vec<u8> = Vec::with_capacity(batch_max);
    // "Long ago": the first bytes of a quiet session leave at once.
    let mut last_flush = Instant::now() - frame;
    let mut ended = false;
    let ceiling = typing_ceiling();
    let typing = || {
        let last = LAST_INPUT_MS.load(Ordering::Acquire);
        let other = LAST_INPUT_SESSION.load(Ordering::Acquire) != u64::from(id);
        ceiling.filter(|(_, window)| other && last != 0 && now_ms().saturating_sub(last) < *window)
    };

    while !ended || !batch.is_empty() {
        // Backpressure: past the high-water mark nothing is read until the page catches up.
        if flow.outstanding() > config.high_water {
            flow.pauses.fetch_add(1, Ordering::AcqRel);
            let paused = Instant::now();
            while flow.outstanding() > config.low_water {
                flow.notify.notified().await;
            }
            flow.paused_us
                .fetch_add(paused.elapsed().as_micros() as u64, Ordering::AcqRel);
        }

        let room = batch_max - batch.len();
        let deadline = last_flush + frame;
        if !ended && room > 0 {
            if batch.is_empty() {
                // Nothing waiting to leave: wait for the source as long as it takes.
                if source.read(&mut batch, room).await.is_none() {
                    ended = true;
                }
            } else {
                // Coalesce what arrives until this frame ends.
                match tokio::time::timeout_at(deadline.into(), source.read(&mut batch, room)).await
                {
                    Ok(Some(_)) => {}
                    Ok(None) => ended = true,
                    Err(_) => {}
                }
            }
        } else if !ended && !config.flush_when_full {
            // The batch is full and batches are strictly one per frame.
            tokio::time::sleep_until(deadline.into()).await;
        }

        let full = batch.len() >= batch_max;
        let due = Instant::now() >= deadline;
        if !batch.is_empty() && (ended || due || (full && config.flush_when_full)) {
            // While another session is typed into: at most `limit` bytes, one message per frame.
            if let Some((limit, _)) = typing() {
                if Instant::now() < deadline {
                    tokio::time::sleep_until(deadline.into()).await;
                }
                if batch.len() > limit {
                    let rest = batch.split_off(limit);
                    let bytes = std::mem::replace(&mut batch, rest);
                    let len = bytes.len() as u64;
                    let sent = flow.sent.fetch_add(len, Ordering::AcqRel) + len;
                    let outstanding = sent.saturating_sub(flow.acked.load(Ordering::Acquire));
                    flow.max_outstanding.fetch_max(outstanding, Ordering::AcqRel);
                    flow.messages.fetch_add(1, Ordering::AcqRel);
                    last_flush = Instant::now();
                    if channel.send(InvokeResponseBody::Raw(bytes)).is_err() {
                        break;
                    }
                    continue;
                }
            }
            let bytes = std::mem::replace(&mut batch, Vec::with_capacity(batch_max));
            let len = bytes.len() as u64;
            let sent = flow.sent.fetch_add(len, Ordering::AcqRel) + len;
            let outstanding = sent.saturating_sub(flow.acked.load(Ordering::Acquire));
            flow.max_outstanding.fetch_max(outstanding, Ordering::AcqRel);
            flow.messages.fetch_add(1, Ordering::AcqRel);
            last_flush = Instant::now();
            if channel.send(InvokeResponseBody::Raw(bytes)).is_err() {
                break;
            }
        }
    }
    flow.pump_us
        .store(started.elapsed().as_micros() as u64, Ordering::Release);
}

/// A megabyte of text that looks like what `cat` of a log shows, repeated by the generator.
///
/// `plain` is ASCII lines of uneven length ending in CR LF. `color` adds what real output has
/// and what costs the terminal more: SGR colors on a third of the lines and some text outside
/// ASCII (accents and double-width characters).
pub fn synthetic_block(pattern: &str) -> Vec<u8> {
    const WORDS: &[&str] = &[
        "connection", "accepted", "from", "session", "opened", "for", "user", "deploy", "by",
        "kernel", "systemd", "started", "stopped", "timeout", "retrying", "GET", "POST",
        "/api/v1/items", "200", "404", "503", "bytes", "elapsed", "worker", "queue", "flush",
        "checkpoint", "replica", "lag", "ms", "warn", "error", "info", "debug", "trace",
    ];
    const WIDE: &[&str] = &["señal", "größe", "données", "接続", "完了", "файл", "→", "✓"];
    let color = pattern == "color";
    let mut out = Vec::with_capacity(1024 * 1024 + 256);
    let mut seed: u32 = 0x5EED_1234;
    let mut next = move || {
        // xorshift: the same block on every run and every system.
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut line: u32 = 0;
    while out.len() < 1024 * 1024 {
        line += 1;
        let width = 24 + (next() % 120) as usize;
        let start = out.len();
        let colored = color && next() % 3 == 0;
        if colored {
            let code = 31 + next() % 6;
            out.extend_from_slice(format!("\x1b[{code}m").as_bytes());
        }
        out.extend_from_slice(format!("2026-12-01T10:{:02}:{:02}.{:03}Z ", line / 60 % 60, line % 60, next() % 1000).as_bytes());
        let mut visible = 25;
        while visible < width {
            let word = if color && next() % 23 == 0 {
                WIDE[(next() as usize) % WIDE.len()]
            } else {
                WORDS[(next() as usize) % WORDS.len()]
            };
            if color && next() % 17 == 0 {
                out.extend_from_slice(format!("\x1b[1;38;5;{}m{word}\x1b[22;39m ", next() % 256).as_bytes());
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
        debug_assert!(out.len() > start);
    }
    out
}

/// The line that ends a synthetic run.
pub fn end_marker(total: u64) -> Vec<u8> {
    format!("\r\n\x1b[0mEND-OF-FLOOD {total}").into_bytes()
}

/// `lines` lines of `cols - 1` characters: fills a scrollback with full rows.
pub fn full_lines(lines: u64, cols: u16) -> Vec<u8> {
    let width = cols.saturating_sub(1).max(1) as usize;
    let mut out = Vec::with_capacity((width + 2) * lines as usize);
    for i in 0..lines {
        let label = format!("{i:08} ");
        let mut row: Vec<u8> = label.into_bytes();
        let mut c = (i % 26) as u8;
        while row.len() < width {
            row.push(b'a' + c);
            c = (c + 1) % 26;
        }
        row.truncate(width);
        out.extend_from_slice(&row);
        out.extend_from_slice(b"\r\n");
    }
    out
}
