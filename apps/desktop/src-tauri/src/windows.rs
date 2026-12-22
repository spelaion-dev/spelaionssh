//! Several windows (WORK-3, ADR-004): a new window, a tab moved to another window or a new one
//! with its session kept, and a window that closes only once its page has closed its tabs.
//!
//! A session lives in the core and knows nothing of windows: moving a tab is the target window
//! attaching a view to its session (its screen rebuilt from the core's copy, ADR-020) and the
//! source window dropping its view, never a reconnect. The tabs on their way wait here, under
//! the target window's label, until its page takes them: a window that is still loading takes
//! them when it starts, one already open when it hears `TabsArriving`.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_desktop_macros::command;
use tauri::{Manager, WebviewWindow};
use tauri_specta::Event;

use crate::connections::{ConnectionKeyItem, EnvironmentNameItem, ProtocolItem, ToneItem};
use crate::containers::{ContainerEngineItem, ContainerPlaceItem, ContainerSessionItem};
use crate::error::{CmdResult, CommandError};
use crate::kube::PodTargetItem;
use crate::sessions::{QuickItem, SessionIdItem};

/// The label every window but the first takes, followed by a number never used twice.
const WINDOW_LABEL: &str = "window-";

/// A tab on its way to another window: what its page needs to show it again. Only an open
/// session moves; its connection, names and title as the source window had them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MovedTab {
    pub session: SessionIdItem,
    pub key: ConnectionKeyItem,
    pub name: String,
    pub host: String,
    pub user: Option<String>,
    /// SSH or Telnet: only an SSH server has files to show (SSH-53).
    pub protocol: ProtocolItem,
    /// Its environment type's name when that type is guarded (asks before a paste).
    pub guarded_type: Option<EnvironmentNameItem>,
    /// Its environment type as it shows (SSH-131).
    pub environment: Option<MovedEnvironment>,
    pub custom_name: Option<String>,
    pub remote_title: Option<String>,
    pub quick: Option<QuickItem>,
    /// A container's session (SSH-95): the container it opens again on a split or a duplicate.
    pub container: Option<MovedContainer>,
    /// A pod's session (SSH-100): the pod it opens again, through its host's `kubectl`.
    pub pod: Option<PodTargetItem>,
    /// Its server's files were shown beside the terminal (SSH-53): the other window opens its
    /// own file channel for them.
    pub files_panel: bool,
    /// The person asked to be told when its session finishes (SSH-307): the other window goes on
    /// watching it.
    pub tell_when_done: bool,
}

/// A moved container tab's container, as the page keeps it with its tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MovedContainer {
    pub engine: ContainerEngineItem,
    pub name: String,
    pub session: ContainerSessionItem,
    /// On its tab's host or on this machine (SSH-183).
    pub on: ContainerPlaceItem,
}

/// A moved tab's environment type: its name and tone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MovedEnvironment {
    pub name: EnvironmentNameItem,
    pub tone: ToneItem,
}

/// Another window a tab can be moved to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct WindowItem {
    pub label: String,
    pub title: String,
}

/// Tabs wait for this window's page: take them (`take_arriving_tabs`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct TabsArriving;

/// A window opened, closed or changed its title: the list a tab's menu offers changed.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct WindowsChanged;

/// The person asked to close this window: its page closes its tabs, asking first as the
/// settings say, then calls `close_window`; or keeps it open.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct WindowCloseRequested;

/// The tabs waiting for each window, by its label.
#[derive(Default)]
pub struct Windows {
    next: AtomicU32,
    arriving: Mutex<HashMap<String, Vec<MovedTab>>>,
    /// The windows whose page closes them itself (`page_closes_window`). Any other closes at
    /// once: a page that never started never holds its window open.
    closed_by_page: Mutex<HashSet<String>>,
}

impl Windows {
    fn wait_for(&self, label: &str, tabs: Vec<MovedTab>) {
        if let Ok(mut arriving) = self.arriving.lock() {
            arriving.entry(label.to_owned()).or_default().extend(tabs);
        }
    }

    fn take(&self, label: &str) -> Vec<MovedTab> {
        self.arriving
            .lock()
            .ok()
            .and_then(|mut arriving| arriving.remove(label))
            .unwrap_or_default()
    }

    /// A window that is gone takes nothing more: its tabs' sessions stay in the core, and the
    /// page that moved them already dropped its views.
    pub(crate) fn forget(&self, label: &str) {
        if let Ok(mut arriving) = self.arriving.lock() {
            arriving.remove(label);
        }
        if let Ok(mut closed_by_page) = self.closed_by_page.lock() {
            closed_by_page.remove(label);
        }
    }

    /// Whether the window `label`'s page closes it itself.
    pub(crate) fn page_closes(&self, label: &str) -> bool {
        self.closed_by_page
            .lock()
            .is_ok_and(|closed_by_page| closed_by_page.contains(label))
    }
}

/// A window of the app's page, built from the main window's description in
/// `tauri.conf.json` (`"create": false` there), at the settings' interface size: with access to
/// the clipboard, so a paste from the terminal's menu or a mouse button reads it without the
/// webview asking each time (SSH-24), as SpelaionDB's windows do on Linux. The page draws its
/// own title bar (SSH-235): on Windows and Linux the window has no system decorations, and on
/// macOS the system's title bar is laid over the page, its traffic lights kept and its title
/// hidden. Every window of the app is built here, so [`OFFSCREEN_SWITCH`] places them all.
pub(crate) fn build_window(
    app: &tauri::AppHandle,
    label: &str,
) -> Result<WebviewWindow, Box<dyn std::error::Error>> {
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .ok_or("tauri.conf.json has no \"main\" window")?
        .clone();
    config.label = label.to_owned();
    let builder = tauri::WebviewWindowBuilder::from_config(app, &config)?.enable_clipboard_access();
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.decorations(false);
    let offscreen = offscreen();
    // Without the switch the builder keeps the configuration's visibility and focus.
    let builder = if offscreen {
        builder.visible(false).focused(false).focusable(false)
    } else {
        builder
    };
    let window = builder.build()?;
    let size = crate::settings::current().appearance.interface_size;
    let _ = window.set_zoom(crate::settings::interface_scale(size));
    if offscreen {
        move_offscreen(&window)?;
    }
    Ok(window)
}

/// The tests that start the app on Windows set this (`apps/desktop/smoke/offscreen.mjs`,
/// SSH-326), so that it stays out of the way of whoever uses the computer: each window is built
/// hidden and never shown, it can never be activated, and nothing asks for attention in the
/// taskbar. WebView2 goes on drawing the page of a window that is not shown, which the tests
/// drive over its debugging port. SpelaionDB's tests show theirs off the screen; here a step
/// maximises the window, and Windows maximises a shown one onto a monitor. It only hides windows
/// and silences notices: no question, check or answer changes with it.
const OFFSCREEN_SWITCH: &str = "SPELAION_E2E_OFFSCREEN";

/// Whether the app's windows stay off the screen ([`OFFSCREEN_SWITCH`]). On Windows only:
/// elsewhere the tests use a virtual display.
pub(crate) fn offscreen() -> bool {
    cfg!(windows) && std::env::var_os(OFFSCREEN_SWITCH).is_some()
}

/// The gap between an off-screen window and the leftmost monitor, in pixels.
const OFFSCREEN_GAP: i32 = 200;

/// Moves the hidden `window` entirely left of every monitor, so that nothing that ever showed it
/// would put it on the screen. It is moved once built: the window system ignores a starting
/// position outside every monitor. It keeps its height, and its width where that is less than
/// every monitor's ([`too_wide_by`]).
fn move_offscreen(window: &WebviewWindow) -> tauri::Result<()> {
    let monitors = window.available_monitors()?;
    let width = window.outer_size()?.width;
    let narrowest = monitors
        .iter()
        .map(|monitor| monitor.work_area().size.width)
        .min();
    let excess = too_wide_by(width, narrowest);
    if excess > 0 {
        let inside = window.inner_size()?;
        window.set_size(tauri::PhysicalSize::new(
            inside.width.saturating_sub(excess),
            inside.height,
        ))?;
    }
    let corners = monitors
        .iter()
        .map(|monitor| (monitor.position().x, monitor.position().y));
    let (x, y) = left_of_every_monitor(corners, width);
    window.set_position(tauri::PhysicalPosition::new(x, y))
}

/// How many pixels a hidden window `width` pixels wide has to lose to be narrower than the
/// narrowest work area. One as wide as a monitor's work area, and as tall, is taken for a full
/// screen one when it is maximised: Windows gives it the maximised place as its own, and the
/// restore leaves it there, smaller than it was (seen on a runner's 1024 × 768 screen, SSH-326).
fn too_wide_by(width: u32, narrowest: Option<u32>) -> u32 {
    narrowest.map_or(0, |narrowest| {
        width.saturating_sub(narrowest.saturating_sub(1))
    })
}

/// Where a window `width` pixels wide is left of every monitor, given each one's top left corner:
/// a monitor left of the main one has a negative `x`.
fn left_of_every_monitor(corners: impl Iterator<Item = (i32, i32)>, width: u32) -> (i32, i32) {
    let (left, top) = corners
        .reduce(|(left, top), (x, y)| (left.min(x), top.min(y)))
        .unwrap_or((0, 0));
    let width = i32::try_from(width).unwrap_or(i32::MAX / 2);
    (
        left.saturating_sub(width).saturating_sub(OFFSCREEN_GAP),
        top,
    )
}

impl Windows {
    /// A label no window has had.
    pub(crate) fn new_label(&self) -> String {
        format!(
            "{WINDOW_LABEL}{}",
            self.next.fetch_add(1, Ordering::Relaxed) + 1
        )
    }
}

/// Opens a new window, with `tabs` moved into it (none for an empty one). Returns its label.
#[command]
pub async fn open_window(
    tabs: Vec<MovedTab>,
    app: tauri::AppHandle,
    windows: tauri::State<'_, Windows>,
) -> CmdResult<String> {
    let label = windows.new_label();
    // Before the window exists, so that its page finds them when it starts. A window is built
    // from an async command: a sync one would wait for the main thread it runs on.
    windows.wait_for(&label, tabs);
    match build_window(&app, &label) {
        Ok(_) => {
            let _ = WindowsChanged.emit(&app);
            Ok(label)
        }
        Err(_) => {
            windows.forget(&label);
            Err(CommandError::Internal {
                command: "open_window".into(),
            })
        }
    }
}

/// Moves `tabs` to the open window `to`: they wait there until its page takes them.
#[command]
pub async fn move_tabs(
    to: String,
    tabs: Vec<MovedTab>,
    app: tauri::AppHandle,
    windows: tauri::State<'_, Windows>,
) -> CmdResult<()> {
    if app.get_webview_window(&to).is_none() {
        return Err(CommandError::NotFound);
    }
    windows.wait_for(&to, tabs);
    let _ = TabsArriving.emit_to(&app, to.as_str());
    Ok(())
}

/// The tabs waiting for the calling window, taken: each is given once.
#[command]
pub async fn take_arriving_tabs(
    window: WebviewWindow,
    windows: tauri::State<'_, Windows>,
) -> CmdResult<Vec<MovedTab>> {
    Ok(windows.take(window.label()))
}

/// The app's other windows, by title, for a tab's "Move to" menu.
#[command]
pub async fn other_windows(
    window: WebviewWindow,
    app: tauri::AppHandle,
) -> CmdResult<Vec<WindowItem>> {
    let mut others: Vec<WindowItem> = app
        .webview_windows()
        .into_iter()
        .filter(|(label, _)| label != window.label())
        .map(|(label, other)| WindowItem {
            title: other.title().unwrap_or_else(|_| label.clone()),
            label,
        })
        .collect();
    others.sort_by(|a, b| a.label.cmp(&b.label));
    Ok(others)
}

/// The calling window's page closes the window itself from now on: asked to close, the window
/// waits for it (`WindowCloseRequested`, then `close_window`).
#[command]
pub async fn page_closes_window(
    window: WebviewWindow,
    windows: tauri::State<'_, Windows>,
) -> CmdResult<()> {
    if let Ok(mut closed_by_page) = windows.closed_by_page.lock() {
        closed_by_page.insert(window.label().to_owned());
    }
    Ok(())
}

/// What the app does when a window is asked to close or is gone.
pub(crate) fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    let windows = window.state::<Windows>();
    match event {
        tauri::WindowEvent::CloseRequested { api, .. } if windows.page_closes(window.label()) => {
            api.prevent_close();
            let _ = WindowCloseRequested.emit_to(window.app_handle(), window.label());
        }
        tauri::WindowEvent::Destroyed => {
            windows.forget(window.label());
            let _ = WindowsChanged.emit(window.app_handle());
        }
        _ => {}
    }
}

/// Closes the calling window: its page has closed its tabs, or moved them.
#[command]
pub async fn close_window(window: WebviewWindow) -> CmdResult<()> {
    window.destroy().map_err(|error| CommandError::Internal {
        command: format!("close_window: {error}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_off_screen_window_ends_left_of_every_monitor() {
        // One monitor; one to the left of the main one, higher; one to its right.
        for corners in [
            vec![(0, 0)],
            vec![(0, 0), (-2560, -300)],
            vec![(1920, 100), (0, 0)],
        ] {
            let left = corners.iter().map(|corner| corner.0).min().unwrap();
            let (x, _) = left_of_every_monitor(corners.into_iter(), 1280);
            assert!(x + 1280 < left, "{x} reaches the monitor at {left}");
        }
    }

    #[test]
    fn an_off_screen_window_is_narrower_than_every_work_area() {
        // The runner's window and screen, one exactly as wide, and one that already fits.
        assert_eq!(1044 - too_wide_by(1044, Some(1024)), 1023);
        assert_eq!(1024 - too_wide_by(1024, Some(1024)), 1023);
        assert_eq!(too_wide_by(1023, Some(1024)), 0);
        assert_eq!(too_wide_by(1296, None), 0);
    }

    #[test]
    fn no_monitor_and_an_absurd_width_still_give_a_place() {
        assert_eq!(left_of_every_monitor(std::iter::empty(), 1000), (-1200, 0));
        let (x, _) = left_of_every_monitor([(i32::MIN, 0)].into_iter(), u32::MAX);
        assert_eq!(x, i32::MIN);
    }
}
