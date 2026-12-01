//! Real key presses, to time the whole path a typed key takes: the system's input queue, the
//! webview, xterm.js, the IPC call, and the command that would hand the byte to the network.
//!
//! The press is injected from this process and the byte arrives in this process, so both
//! times come from one monotonic clock. The figure includes the system's own delivery of the
//! key, which is not the app's: it is an upper bound of what the app adds.

use enigo::{Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use serde::Serialize;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct KeyProbe {
    /// When the key now in flight was pressed.
    pending: Mutex<Option<(Instant, SyncSender<Duration>)>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyProbeResult {
    /// Milliseconds from the injected press to the byte in `input`, one per key delivered.
    pub latencies_ms: Vec<f64>,
    /// Keys that never arrived (one second each).
    pub lost: u32,
    /// Why the probe stopped early, if it did.
    pub stopped: Option<String>,
}

impl KeyProbe {
    /// Called by `input` with the time its bytes arrived.
    pub fn on_input(&self, received: Instant) {
        if let Some((pressed, tx)) = self.pending.lock().unwrap().take() {
            let _ = tx.send(received.saturating_duration_since(pressed));
        }
    }

    pub fn run(
        &self,
        window: &tauri::WebviewWindow,
        count: u32,
        min_gap_ms: u64,
        max_gap_ms: u64,
    ) -> Result<KeyProbeResult, String> {
        let mut enigo = Enigo::new(&Settings::default()).map_err(|e| format!("no key injection: {e}"))?;
        let mut result = KeyProbeResult { latencies_ms: Vec::new(), lost: 0, stopped: None };

        if !focus(window, &mut enigo) {
            result.stopped = Some("the window could not take the keyboard focus".into());
            return Ok(result);
        }

        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..count {
            // Keys go to whatever has the focus: never press one into another program.
            if !in_front(window) {
                result.stopped = Some("the window lost the keyboard focus".into());
                break;
            }
            let (tx, rx): (SyncSender<Duration>, Receiver<Duration>) = sync_channel(1);
            *self.pending.lock().unwrap() = Some((Instant::now(), tx));
            if let Err(error) = press(&mut enigo, Direction::Press) {
                self.pending.lock().unwrap().take();
                result.stopped = Some(format!("key injection failed: {error}"));
                break;
            }
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(latency) => result.latencies_ms.push(latency.as_secs_f64() * 1000.0),
                Err(_) => {
                    self.pending.lock().unwrap().take();
                    result.lost += 1;
                }
            }
            let _ = press(&mut enigo, Direction::Release);
            if result.lost >= 5 && result.latencies_ms.is_empty() {
                result.stopped = Some("no injected key reached the page".into());
                break;
            }
            // An uneven gap, so presses do not line up with the display's frames.
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let span = max_gap_ms.saturating_sub(min_gap_ms).max(1);
            std::thread::sleep(Duration::from_millis(min_gap_ms + (seed >> 33) % span));
        }
        Ok(result)
    }
}

fn press(enigo: &mut Enigo, direction: Direction) -> Result<(), String> {
    // On macOS a character has to be looked up in the keyboard layout, which may only be done
    // on the main thread; the raw key code of "A" needs no lookup.
    if cfg!(target_os = "macos") {
        enigo.raw(0, direction).map_err(|e| e.to_string())
    } else {
        enigo.key(Key::Unicode('a'), direction).map_err(|e| e.to_string())
    }
}

/// Whether the keys pressed now would go to this window.
#[cfg(windows)]
fn in_front(window: &tauri::WebviewWindow) -> bool {
    // The webview is a child window of another process: when it has the keyboard, the
    // window itself reports no focus. What matters is whose top-level window is in front.
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let Ok(hwnd) = window.hwnd() else { return false };
    // SAFETY: the call takes no arguments and returns a handle that is only compared.
    unsafe { GetForegroundWindow() as isize == hwnd.0 as isize }
}

#[cfg(not(windows))]
fn in_front(window: &tauri::WebviewWindow) -> bool {
    window.is_focused().unwrap_or(false)
}

/// Brings the window to the front and puts the keyboard in the terminal.
fn focus(window: &tauri::WebviewWindow, enigo: &mut Enigo) -> bool {
    let _ = window.unminimize();
    let _ = window.set_focus();
    std::thread::sleep(Duration::from_millis(300));
    // A system may refuse to give the front to a window that asks for it (Windows does when
    // the program was not started by the person at the keyboard). A click on the window is
    // never refused, and it also puts the keyboard in the terminal under it.
    for _ in 0..3 {
        let _ = window.set_always_on_top(true);
        std::thread::sleep(Duration::from_millis(200));
        if let (Ok(position), Ok(size)) = (window.inner_position(), window.inner_size()) {
            let x = position.x + size.width as i32 / 2;
            let y = position.y + size.height as i32 * 7 / 8;
            let _ = enigo.move_mouse(x, y, Coordinate::Abs);
            std::thread::sleep(Duration::from_millis(100));
            let _ = enigo.button(Button::Left, Direction::Click);
        }
        std::thread::sleep(Duration::from_millis(300));
        let _ = window.set_always_on_top(false);
        if in_front(window) {
            return true;
        }
    }
    in_front(window)
}
