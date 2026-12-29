//! Several windows (WORK-3, ADR-004): a new window, a tab moved to another window or a new one
//! with its session kept, and a window that closes only once its page has closed its tabs.
//!
//! A session lives in the core and knows nothing of windows: moving a tab is the target window
//! attaching a view to its session (its screen rebuilt from the core's copy, ADR-020) and the
//! source window dropping its view, never a reconnect. The tabs on their way wait here
//! (`window_tabs`), under the target window's label, until its page takes them: a window that is
//! still loading takes them when it starts, one already open when it hears `TabsArriving`.
//!
//! A window whose page has died closes nothing: its tabs go to another window the same way, and a
//! session it had no tab of yet ends (SSH-417).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::{Core, SessionId, ViewId};
use spelaionssh_desktop_macros::command;
use tauri::{Manager, WebviewWindow};
use tauri_specta::Event;

use crate::connections::{ConnectionKeyItem, EnvironmentNameItem, ProtocolItem, ToneItem};
use crate::containers::{ContainerEngineItem, ContainerPlaceItem, ContainerSessionItem};
use crate::error::{CmdResult, CommandError};
use crate::kube::PodTargetItem;
use crate::sessions::{QuickItem, SessionIdItem, Sessions};
use crate::window_tabs::{Left, WindowTabs};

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

/// What is known of the app's windows, by their labels.
#[derive(Default)]
pub struct Windows {
    next: AtomicU32,
    tabs: Mutex<WindowTabs>,
    /// The windows whose page closes them itself (`page_closes_window`), and whether it is asked
    /// to. Any other closes at once: a page that never started never holds its window open.
    closed_by_page: Mutex<HashMap<String, CloseRequest>>,
    requests: AtomicU32,
    /// An update is being installed: no window closes meanwhile (SSH-416).
    held: AtomicBool,
}

/// The windows stay open until this is dropped.
pub(crate) struct HeldOpen<'a>(&'a Windows);

impl Drop for HeldOpen<'_> {
    fn drop(&mut self) {
        self.0.held.store(false, Ordering::SeqCst);
    }
}

/// How often a window that is to close looks at whether it may already.
const HELD_LOOKS: Duration = Duration::from_millis(100);

/// The request to close a window that its page has, or not (SSH-414).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseRequest {
    /// None that the page has not heard: from then on closing is the page's, with its question.
    None,
    /// This one was sent, and the page has not said that it heard it.
    Unheard(u32),
}

/// What a request to close a window finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// No page closes it: it closes now.
    NoPage,
    /// Its page has this request to hear.
    Page(u32),
    /// Its page has not heard an earlier one yet, which is being waited for.
    PageAgain,
}

/// How long a page has to say that it heard a request to close its window. A page says so at
/// once, before the person answers its question, so only one that has died, or that does nothing
/// any more, takes this long; Windows calls a program that does "not responding" after as long.
const PAGE_HEARS_WITHIN: Duration = Duration::from_secs(5);

/// The times it is looked at meanwhile. The computer may sleep during a wait, and wake with that
/// one over: the page still has the others.
const LOOKS: u32 = 20;

impl Windows {
    /// No window closes until what this gives is dropped: one asked to close stays, and one its
    /// page had already emptied closes then.
    pub(crate) fn hold(&self) -> HeldOpen<'_> {
        self.held.store(true, Ordering::SeqCst);
        HeldOpen(self)
    }

    fn is_held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    /// Waits, blocking its thread, while the windows are held open.
    fn wait_while_held(&self) {
        while self.is_held() {
            std::thread::sleep(HELD_LOOKS);
        }
    }

    /// The windows' tabs, sessions and views.
    pub(crate) fn tabs(&self) -> MutexGuard<'_, WindowTabs> {
        self.tabs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A window that is gone takes nothing more. Returns what it leaves behind.
    fn forget(&self, label: &str) -> Left {
        if let Ok(mut closed_by_page) = self.closed_by_page.lock() {
            closed_by_page.remove(label);
        }
        self.tabs().gone(label)
    }

    /// The window `label`'s page closes it itself from now on.
    fn page_closes(&self, label: &str) {
        if let Ok(mut closed_by_page) = self.closed_by_page.lock() {
            closed_by_page.insert(label.to_owned(), CloseRequest::None);
        }
    }

    /// The window `label` is asked to close.
    fn ask(&self, label: &str) -> Asked {
        let Ok(mut closed_by_page) = self.closed_by_page.lock() else {
            return Asked::NoPage;
        };
        match closed_by_page.get_mut(label) {
            None => Asked::NoPage,
            Some(CloseRequest::Unheard(_)) => Asked::PageAgain,
            Some(request @ CloseRequest::None) => {
                let number = self.requests.fetch_add(1, Ordering::Relaxed);
                *request = CloseRequest::Unheard(number);
                Asked::Page(number)
            }
        }
    }

    /// The window `label`'s page heard the request to close it.
    fn heard(&self, label: &str) {
        if let Ok(mut closed_by_page) = self.closed_by_page.lock()
            && let Some(request) = closed_by_page.get_mut(label)
        {
            *request = CloseRequest::None;
        }
    }

    /// Whether the window `label`'s page has still not heard the request `number`.
    fn unheard(&self, label: &str, number: u32) -> bool {
        self.closed_by_page.lock().is_ok_and(|closed_by_page| {
            closed_by_page.get(label) == Some(&CloseRequest::Unheard(number))
        })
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
    window: WebviewWindow,
    app: tauri::AppHandle,
    windows: tauri::State<'_, Windows>,
) -> CmdResult<String> {
    let label = windows.new_label();
    // Before the window exists, so that its page finds them when it starts. A window is built
    // from an async command: a sync one would wait for the main thread it runs on.
    windows.tabs().moved(Some(window.label()), &label, &tabs);
    match build_window(&app, &label) {
        Ok(_) => {
            let _ = WindowsChanged.emit(&app);
            Ok(label)
        }
        Err(_) => {
            // They stay where they were.
            let mut has = windows.tabs();
            has.gone(&label);
            has.kept(window.label(), tabs);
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
    window: WebviewWindow,
    app: tauri::AppHandle,
    windows: tauri::State<'_, Windows>,
) -> CmdResult<()> {
    if app.get_webview_window(&to).is_none()
        || !windows.tabs().moved(Some(window.label()), &to, &tabs)
    {
        return Err(CommandError::NotFound);
    }
    let _ = TabsArriving.emit_to(&app, to.as_str());
    Ok(())
}

/// The tabs waiting for the calling window, taken: each is given once.
#[command]
pub async fn take_arriving_tabs(
    window: WebviewWindow,
    windows: tauri::State<'_, Windows>,
) -> CmdResult<Vec<MovedTab>> {
    Ok(windows.tabs().taken(window.label()))
}

/// The tabs the calling window's page shows, each time they change: what another window needs to
/// show them, should this page die (SSH-417).
#[command]
pub async fn window_shows(
    tabs: Vec<MovedTab>,
    window: WebviewWindow,
    windows: tauri::State<'_, Windows>,
) -> CmdResult<()> {
    windows.tabs().shows(window.label(), tabs);
    Ok(())
}

/// `session`, which the page of `window` just opened, for the answer it waits for. One whose
/// window went meanwhile ends: nobody would see it (SSH-417).
pub(crate) fn opened(window: &WebviewWindow, core: &Core, session: SessionId) -> SessionIdItem {
    let item = SessionIdItem(session.0);
    if !window
        .state::<Windows>()
        .tabs()
        .opened(window.label(), item)
    {
        core.close(session);
    }
    item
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
    windows.page_closes(window.label());
    Ok(())
}

/// The calling window's page heard `WindowCloseRequested`: the window stays until the page calls
/// `close_window`, however long the person takes to answer its question.
#[command]
pub async fn close_request_heard(
    window: WebviewWindow,
    windows: tauri::State<'_, Windows>,
) -> CmdResult<()> {
    windows.heard(window.label());
    Ok(())
}

/// Closes `window` when its page does not say in time that it heard the request `number`: it has
/// died, and nobody else would close it (SSH-414).
fn close_unless_heard(window: tauri::Window, number: u32) {
    std::thread::spawn(move || {
        let windows = window.state::<Windows>();
        for _ in 0..LOOKS {
            std::thread::sleep(PAGE_HEARS_WITHIN / LOOKS);
            if !windows.unheard(window.label(), number) {
                return;
            }
        }
        windows.wait_while_held();
        windows.tabs().died(window.label());
        let _ = window.destroy();
    });
}

/// What the window `gone` left behind: its views are detached, the sessions nobody would see end,
/// and its tabs go to another window that is open, whose page takes them as it does those moved to
/// it. With no other window the app ends.
fn pass_on(app: &tauri::AppHandle, windows: &Windows, gone: &str, left: Left) {
    let sessions = app.state::<Option<Sessions>>();
    let Some(core) = sessions.as_ref().map(Sessions::core) else {
        return;
    };
    for view in left.views {
        core.detach(ViewId(view.0));
    }
    for session in left.unseen {
        core.close(SessionId(session.0));
    }
    let mut tabs = left.tabs;
    if !tabs.is_empty() {
        let open = core.sessions();
        tabs.retain(|tab| open.iter().any(|open| open.session.0 == tab.session.0));
    }
    if tabs.is_empty() {
        return;
    }
    let mut others: Vec<String> = app.webview_windows().into_keys().collect();
    others.retain(|label| label != gone);
    others.sort();
    // One that is going too takes nothing.
    if let Some(other) = others
        .into_iter()
        .find(|other| windows.tabs().moved(None, other, &tabs))
    {
        let _ = TabsArriving.emit_to(app, other.as_str());
    }
}

/// What the app does when a window is asked to close or is gone.
pub(crate) fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    let windows = window.state::<Windows>();
    match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            if windows.is_held() {
                api.prevent_close();
                return;
            }
            let asked = windows.ask(window.label());
            if asked == Asked::NoPage {
                return;
            }
            api.prevent_close();
            let _ = WindowCloseRequested.emit_to(window.app_handle(), window.label());
            if let Asked::Page(number) = asked {
                close_unless_heard(window.clone(), number);
            }
        }
        tauri::WindowEvent::Destroyed => {
            let left = windows.forget(window.label());
            pass_on(window.app_handle(), &windows, window.label(), left);
            let _ = WindowsChanged.emit(window.app_handle());
        }
        _ => {}
    }
}

/// Closes the calling window: its page has closed its tabs, or moved them.
#[command]
pub async fn close_window(window: WebviewWindow) -> CmdResult<()> {
    let failed = |error: tauri::Error| CommandError::Internal {
        command: format!("close_window: {error}"),
    };
    if window.state::<Windows>().is_held() {
        let window = window.clone();
        tauri::async_runtime::spawn_blocking(move || window.state::<Windows>().wait_while_held())
            .await
            .map_err(failed)?;
    }
    window.destroy().map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_hears_the_request_keeps_its_window_and_one_that_does_not_loses_it() {
        let windows = Windows::default();
        windows.page_closes("alive");
        windows.page_closes("dead");
        let Asked::Page(alive) = windows.ask("alive") else {
            panic!("its page was not asked");
        };
        let Asked::Page(dead) = windows.ask("dead") else {
            panic!("its page was not asked");
        };
        windows.heard("alive");
        assert!(!windows.unheard("alive", alive));
        assert!(windows.unheard("dead", dead));
    }

    #[test]
    fn a_page_has_the_whole_time_for_each_request() {
        let windows = Windows::default();
        windows.page_closes("main");
        let Asked::Page(first) = windows.ask("main") else {
            panic!("its page was not asked");
        };
        // Asked again meanwhile, the first is still the one waited for.
        assert_eq!(windows.ask("main"), Asked::PageAgain);
        windows.heard("main");
        // The person said no, and asks once more: the first wait is over, and closes nothing.
        let Asked::Page(second) = windows.ask("main") else {
            panic!("its page was not asked");
        };
        assert!(!windows.unheard("main", first));
        assert!(windows.unheard("main", second));
    }

    #[test]
    fn a_window_no_page_closes_waits_for_none() {
        let windows = Windows::default();
        assert_eq!(windows.ask("main"), Asked::NoPage);
        windows.heard("main");
        assert_eq!(windows.ask("main"), Asked::NoPage);
        // Nor one that is gone, whose page did.
        windows.page_closes("main");
        windows.forget("main");
        assert_eq!(windows.ask("main"), Asked::NoPage);
    }

    #[test]
    fn a_window_waits_to_close_while_an_update_is_installed() {
        let windows = Windows::default();
        windows.wait_while_held();
        let held = windows.hold();
        let closed = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                windows.wait_while_held();
                closed.store(true, Ordering::SeqCst);
            });
            std::thread::sleep(HELD_LOOKS * 3);
            assert!(!closed.load(Ordering::SeqCst));
            drop(held);
        });
        assert!(closed.load(Ordering::SeqCst));
        assert!(!windows.is_held());
    }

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
