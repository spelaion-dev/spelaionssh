//! The measurement build (`--features measure`, never in a release the app ships): real key
//! presses into the window, timed to their byte arriving in `terminal_input`, for PERF-5 and
//! PERF-6 (SSH-152). `apps/desktop/scripts/measure.mjs` builds it and drives it.
//!
//! The press is injected from this process and the byte arrives in this process, so both times
//! come from one monotonic clock. The figure includes the system's own delivery of the key,
//! which is not the app's: it is an upper bound of what the app adds. The same as phase 0's
//! `spikes/terminal/src-tauri/src/keys.rs`, so the figures compare.
//!
//! Keys go to whatever window is in front. The page tells this module when it gains and loses
//! the focus (`measure_focus`, from listeners the script adds over the DevTools protocol), and
//! no key is pressed while it does not have it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use enigo::{Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use serde::Serialize;
use spelaionssh_desktop_macros::command;
use tauri::WebviewWindow;

use crate::error::{CmdResult, CommandError};

/// The probe: `terminal_input` reaches it without a change to its arguments.
pub static PROBE: KeyProbe = KeyProbe {
    pending: Mutex::new(None),
    page_focused: AtomicBool::new(false),
};

/// The key in flight, and whether the page has the keyboard.
pub struct KeyProbe {
    /// When the key now in flight was pressed, and where to say when its byte arrived.
    pending: Mutex<Option<(Instant, SyncSender<Duration>)>>,
    page_focused: AtomicBool,
}

/// What `measure_keys` answers.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyProbeResult {
    /// Milliseconds from the injected press to the byte in `terminal_input`, one per key that
    /// arrived.
    latencies_ms: Vec<f64>,
    /// Keys that never arrived (one second each).
    lost: u32,
    /// Why the probe stopped early, if it did.
    stopped: Option<String>,
}

impl KeyProbe {
    /// `terminal_input` got bytes at `received`.
    pub fn on_input(&self, received: Instant) {
        let pending = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some((pressed, arrived)) = pending {
            let _ = arrived.send(received.saturating_duration_since(pressed));
        }
    }

    fn set_pending(&self, value: Option<(Instant, SyncSender<Duration>)>) {
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = value;
    }

    fn run(
        &self,
        window: &WebviewWindow,
        count: u32,
        min_gap_ms: u64,
        max_gap_ms: u64,
    ) -> KeyProbeResult {
        let mut result = KeyProbeResult {
            latencies_ms: Vec::new(),
            lost: 0,
            stopped: None,
        };
        let mut enigo = match Enigo::new(&Settings::default()) {
            Ok(enigo) => enigo,
            Err(error) => {
                result.stopped = Some(format!("no key injection: {error}"));
                return result;
            }
        };
        if !self.focus(window, &mut enigo) {
            result.stopped = Some("the window could not take the keyboard focus".into());
            return result;
        }
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut lost_in_a_row = 0;
        for _ in 0..count {
            // Never press a key into another program.
            if !self.page_focused.load(Ordering::SeqCst) {
                result.stopped = Some("the window lost the keyboard focus".into());
                break;
            }
            let (arrived, waiting): (SyncSender<Duration>, Receiver<Duration>) = sync_channel(1);
            self.set_pending(Some((Instant::now(), arrived)));
            if let Err(error) = enigo.key(Key::Unicode('a'), Direction::Press) {
                self.set_pending(None);
                result.stopped = Some(format!("key injection failed: {error}"));
                break;
            }
            match waiting.recv_timeout(Duration::from_secs(1)) {
                Ok(latency) => {
                    result.latencies_ms.push(latency.as_secs_f64() * 1000.0);
                    lost_in_a_row = 0;
                }
                Err(_) => {
                    self.set_pending(None);
                    result.lost += 1;
                    lost_in_a_row += 1;
                }
            }
            let _ = enigo.key(Key::Unicode('a'), Direction::Release);
            if lost_in_a_row >= 3 {
                result.stopped = Some("three keys in a row did not reach the page".into());
                break;
            }
            // An uneven gap, so presses do not line up with the display's frames.
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let span = max_gap_ms.saturating_sub(min_gap_ms).max(1);
            std::thread::sleep(Duration::from_millis(min_gap_ms + (seed >> 33) % span));
        }
        result
    }

    /// Brings the window to the front and puts the keyboard in the terminal under its lower
    /// part, with a click (Windows refuses the front to a program the person did not start,
    /// but never a click). True once the page says it has the focus.
    fn focus(&self, window: &WebviewWindow, enigo: &mut Enigo) -> bool {
        let _ = window.unminimize();
        let _ = window.set_focus();
        for _ in 0..3 {
            let _ = window.set_always_on_top(true);
            std::thread::sleep(Duration::from_millis(200));
            if let (Ok(position), Ok(size)) = (window.inner_position(), window.inner_size()) {
                let x = position.x + i32::try_from(size.width / 2).unwrap_or(0);
                let y = position.y + i32::try_from(size.height * 3 / 4).unwrap_or(0);
                let _ = enigo.move_mouse(x, y, Coordinate::Abs);
                std::thread::sleep(Duration::from_millis(100));
                let _ = enigo.button(Button::Left, Direction::Click);
            }
            std::thread::sleep(Duration::from_millis(400));
            let _ = window.set_always_on_top(false);
            if self.page_focused.load(Ordering::SeqCst) {
                return true;
            }
        }
        false
    }
}

/// The measurement build's commands, dispatched by name like the raw ones.
pub fn handler(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool =
        tauri::generate_handler![measure_keys, measure_focus];
    handler(invoke)
}

/// Presses `count` real keys (`a`) into the window, `min_gap_ms` to `max_gap_ms` apart, and
/// answers how long each took to reach `terminal_input`. Run off the main thread: it takes
/// seconds.
#[command(raw)]
async fn measure_keys(
    window: WebviewWindow,
    count: u32,
    min_gap_ms: u64,
    max_gap_ms: u64,
) -> CmdResult<KeyProbeResult> {
    tauri::async_runtime::spawn_blocking(move || PROBE.run(&window, count, min_gap_ms, max_gap_ms))
        .await
        .map_err(|_| CommandError::Internal {
            command: "measure_keys".into(),
        })
}

/// The page gained or lost the focus.
#[command(raw)]
fn measure_focus(focused: bool) {
    PROBE.page_focused.store(focused, Ordering::SeqCst);
}
