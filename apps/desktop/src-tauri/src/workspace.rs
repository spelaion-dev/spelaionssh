//! The workspace (SSH-46, WORK-6): each window's tabs and panes are saved as the page changes
//! them, and come back at the next start, waiting to connect. Whether they connect is the
//! core's rule (`spelaionssh_core::workspace::reopen`); this module only carries layouts.
//!
//! - Every window's page sends its layout (`save_window_layout`) when it changes. Here the
//!   layouts of the open windows are kept by label, and the whole workspace goes to one
//!   writer thread, so the saves reach the file in the order they were made.
//! - A window closed by the person while others stay (`window_closing`, or gone without its
//!   page) leaves the workspace. The last window closing ends the app: the workspace is kept
//!   as it is, and the run is marked as ended, so the next start may reconnect if asked to.
//! - At start the main window's page asks for the workspace (`restore_workspace`): it gets the
//!   first saved window, and the others open, each finding its own when its page asks.
//! - Servers that move meanwhile (`WorkspaceState::moving`) are followed by the layouts held here.
//!   Each move has a number, and a page is told the last one its layout has: it applies only the
//!   later ones it hears, so a tab never comes back on another server that took its old path.

use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::ConnectionKey;
use spelaionssh_core::workspace::{
    FilesPanel, Reopen, Restore, SavedLayout, SavedPane, SavedTab, SavedWindow, SharedLayout,
    SplitDirection, Workspace, Workspaces, connection_key, connection_ref,
};
use spelaionssh_desktop_macros::command;
use tauri::{Manager, WebviewWindow};

use crate::connections::{ConnectionItem, ConnectionKeyItem};
use crate::error::CmdResult;

/// How long the app waits, when it ends, for the last save to reach the file.
const FLUSH_WAIT: Duration = Duration::from_secs(3);

/// Side by side (`row`) or one above the other (`column`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DirectionItem {
    Row,
    Column,
}

/// A tab's panes, as the page lays them out (`panes.ts`), each pane by its connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SavedLayoutItem {
    #[serde(rename_all = "camelCase")]
    Pane {
        key: ConnectionKeyItem,
        custom_name: Option<String>,
    },
    Split {
        direction: DirectionItem,
        children: Vec<SavedLayoutItem>,
        /// Each child's share, adding up to 1.
        sizes: Vec<f64>,
    },
}

/// One tab of the strip: its panes, the focused one by its place in layout order, and whether
/// that pane fills the tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct SavedTabItem {
    pub layout: SavedLayoutItem,
    pub focused: u32,
    pub zoomed: bool,
}

/// A window's tabs in the strip's order, the one in front by its place, and the sizes the
/// person gave its files panel (SSH-266): its width in the page's pixels, and this machine's
/// list's share of it when both lists show; `null` for the default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SavedWindowItem {
    pub tabs: Vec<SavedTabItem>,
    pub active: Option<u32>,
    pub files_width: Option<f64>,
    pub files_local_share: Option<f64>,
}

/// What a window's page finds at start: its tabs, and whether they connect by themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct RestoredWindowItem {
    pub window: SavedWindowItem,
    /// The connections its panes name, of the same moment; one that is not here is gone.
    pub connections: Vec<ConnectionItem>,
    /// The last move of servers both have (`ConnectionsMoved::number`): only a later one is
    /// still to be applied. 0: none in this run.
    pub moves: u32,
    /// They connect, as when opened: the person asked for it and the last run ended cleanly.
    /// Otherwise each waits for the person.
    pub connect: bool,
}

fn item_of_layout(layout: &SavedLayout) -> SavedLayoutItem {
    match layout {
        SavedLayout::Pane(pane) => SavedLayoutItem::Pane {
            key: ConnectionKeyItem::from(&connection_key(&pane.connection)),
            custom_name: pane.custom_name.clone(),
        },
        SavedLayout::Split {
            direction,
            children,
        } => SavedLayoutItem::Split {
            direction: match direction {
                SplitDirection::Row => DirectionItem::Row,
                SplitDirection::Column => DirectionItem::Column,
            },
            sizes: children.iter().map(|child| child.share).collect(),
            children: children
                .iter()
                .map(|child| item_of_layout(&child.layout))
                .collect(),
        },
    }
}

/// The page's layout as the store keeps it; `None` when it is not one (a split with fewer
/// than two children, or as many sizes as children not).
fn layout_of_item(item: &SavedLayoutItem) -> Option<SavedLayout> {
    match item {
        SavedLayoutItem::Pane { key, custom_name } => Some(SavedLayout::Pane(SavedPane {
            connection: connection_ref(&key.clone().into()),
            custom_name: custom_name.clone(),
        })),
        SavedLayoutItem::Split {
            direction,
            children,
            sizes,
        } => {
            if children.len() < 2 || children.len() != sizes.len() {
                return None;
            }
            let children = children
                .iter()
                .zip(sizes)
                .map(|(child, share)| {
                    Some(SharedLayout {
                        share: if share.is_finite() && *share > 0.0 {
                            share.min(1.0)
                        } else {
                            1.0 / f64::from(u32::try_from(sizes.len()).unwrap_or(u32::MAX))
                        },
                        layout: layout_of_item(child)?,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some(SavedLayout::Split {
                direction: match direction {
                    DirectionItem::Row => SplitDirection::Row,
                    DirectionItem::Column => SplitDirection::Column,
                },
                children,
            })
        }
    }
}

fn item_of_window(window: &SavedWindow) -> SavedWindowItem {
    SavedWindowItem {
        tabs: window
            .tabs
            .iter()
            .map(|tab| SavedTabItem {
                layout: item_of_layout(&tab.layout),
                focused: u32::try_from(tab.focused).unwrap_or(0),
                zoomed: tab.zoomed,
            })
            .collect(),
        active: window.active.and_then(|active| u32::try_from(active).ok()),
        files_width: window.files.width,
        files_local_share: window.files.local_share,
    }
}

/// The page's window as the store keeps it; a tab whose layout is not one is left out.
fn window_of_item(item: &SavedWindowItem) -> SavedWindow {
    let mut window = SavedWindow {
        files: FilesPanel {
            width: item.files_width,
            local_share: item.files_local_share,
        }
        .checked(),
        ..SavedWindow::default()
    };
    for (index, tab) in item.tabs.iter().enumerate() {
        let Some(layout) = layout_of_item(&tab.layout) else {
            continue;
        };
        if item.active.and_then(|active| usize::try_from(active).ok()) == Some(index) {
            window.active = Some(window.tabs.len());
        }
        window.tabs.push(SavedTab {
            layout,
            focused: usize::try_from(tab.focused).unwrap_or(0),
            zoomed: tab.zoomed,
        });
    }
    window
}

/// `window` names each server of `moved` where it is now; whether it named any.
fn window_follows(window: &mut SavedWindow, moved: &[(ConnectionKey, ConnectionKey)]) -> bool {
    window.tabs.iter_mut().fold(false, |changed, tab| {
        layout_follows(&mut tab.layout, moved) | changed
    })
}

fn layout_follows(layout: &mut SavedLayout, moved: &[(ConnectionKey, ConnectionKey)]) -> bool {
    match layout {
        SavedLayout::Pane(pane) => {
            let key = connection_key(&pane.connection);
            let Some((_, to)) = moved.iter().find(|(from, _)| *from == key) else {
                return false;
            };
            pane.connection = connection_ref(to);
            true
        }
        SavedLayout::Split { children, .. } => children.iter_mut().fold(false, |changed, child| {
            layout_follows(&mut child.layout, moved) | changed
        }),
    }
}

/// The connections `layout`'s panes name, added to `keys`.
fn keys_of(layout: &SavedLayout, keys: &mut Vec<ConnectionKeyItem>) {
    match layout {
        SavedLayout::Pane(pane) => {
            keys.push(ConnectionKeyItem::from(&connection_key(&pane.connection)));
        }
        SavedLayout::Split { children, .. } => {
            for child in children {
                keys_of(&child.layout, keys);
            }
        }
    }
}

/// The order windows are saved in: the main window first, then the others as they opened.
fn window_order(label: &str) -> (u32, u32) {
    match label {
        "main" => (0, 0),
        other => (
            1,
            other
                .strip_prefix("window-")
                .and_then(|n| n.parse().ok())
                .unwrap_or(u32::MAX),
        ),
    }
}

enum Write {
    Save(Workspace),
    End,
    Flush(mpsc::Sender<()>),
}

/// What is known of the workspace while the app runs.
#[derive(Default)]
struct Layouts {
    /// Each open window's layout, by its label.
    by_label: HashMap<String, SavedWindow>,
    /// The app is ending: the workspace is kept as it is now.
    frozen: bool,
}

impl Layouts {
    fn workspace(&self) -> Workspace {
        let ordered: BTreeMap<(u32, u32), &SavedWindow> = self
            .by_label
            .iter()
            .map(|(label, window)| (window_order(label), window))
            .collect();
        Workspace {
            windows: ordered.into_values().cloned().collect(),
        }
    }
}

/// The app's workspace: the restore found at start, the open windows' layouts and the writer.
pub struct WorkspaceState {
    writer: Option<mpsc::Sender<Write>>,
    layouts: Mutex<Layouts>,
    /// What the main window's page takes at start, once.
    restore: Mutex<Option<Restore>>,
    /// The saved windows opened at start, waiting for their pages, by label.
    waiting: Mutex<HashMap<String, SavedWindow>>,
    connect: bool,
    /// How many times servers moved in this run. Held from before a move changes a file until it
    /// is told to every window, and while a page is answered its layout with its servers.
    moves: Mutex<u32>,
}

/// What a page that asks for its saved tabs is answered, and the windows to open for the others.
struct Restoring {
    window: Option<RestoredWindowItem>,
    others: Vec<String>,
}

impl WorkspaceState {
    /// Makes `change`, which moves `servers`; the layouts held here follow, and `announce` tells
    /// of it: its number and the moves. One at a time, so they are told in the order they were
    /// made, and no page is answered a layout from before a change with the files from after it.
    pub(crate) fn moving<T>(
        &self,
        change: impl FnOnce() -> CmdResult<T>,
        servers: impl Fn(&T) -> &[(ConnectionKey, ConnectionKey)],
        announce: impl FnOnce(u32, &[(ConnectionKey, ConnectionKey)]),
    ) -> CmdResult<T> {
        let mut number = self.moves.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = change()?;
        let moved = servers(&changed);
        *number = number.saturating_add(1);
        self.follow(moved);
        announce(*number, moved);
        Ok(changed)
    }

    /// The layouts held here name each server of `moved` where it is now: those not taken yet by
    /// their page, and the open windows', saved again in case the app ends before their pages do.
    fn follow(&self, moved: &[(ConnectionKey, ConnectionKey)]) {
        if let Ok(mut restore) = self.restore.lock()
            && let Some(restore) = restore.as_mut()
        {
            for window in &mut restore.workspace.windows {
                window_follows(window, moved);
            }
        }
        if let Ok(mut waiting) = self.waiting.lock() {
            for window in waiting.values_mut() {
                window_follows(window, moved);
            }
        }
        if let Ok(mut layouts) = self.layouts.lock()
            && !layouts.frozen
        {
            let mut changed = false;
            for window in layouts.by_label.values_mut() {
                changed |= window_follows(window, moved);
            }
            if changed {
                self.save_now(&layouts);
            }
        }
    }

    /// The saved tabs of the window `label`, once, with the connections they name out of `list`.
    /// For the main window, the first saved window; the others wait under labels of `new_label`.
    fn restoring(
        &self,
        label: &str,
        mut new_label: impl FnMut() -> String,
        list: impl FnOnce() -> Vec<ConnectionItem>,
    ) -> Restoring {
        let number = self.moves.lock().unwrap_or_else(PoisonError::into_inner);
        let mut others = Vec::new();
        let window = if label == "main" {
            let restore = self
                .restore
                .lock()
                .ok()
                .and_then(|mut restore| restore.take());
            let mut saved = restore
                .map(|restore| restore.workspace.windows)
                .unwrap_or_default()
                .into_iter();
            let first = saved.next();
            if let Ok(mut waiting) = self.waiting.lock() {
                for other in saved {
                    let label = new_label();
                    waiting.insert(label.clone(), other);
                    others.push(label);
                }
            }
            first
        } else {
            self.waiting
                .lock()
                .ok()
                .and_then(|mut waiting| waiting.remove(label))
        };
        let window = window.map(|window| {
            let mut keys = Vec::new();
            for tab in &window.tabs {
                keys_of(&tab.layout, &mut keys);
            }
            let connections = if keys.is_empty() {
                Vec::new()
            } else {
                list()
                    .into_iter()
                    .filter(|connection| keys.contains(&connection.key))
                    .collect()
            };
            RestoredWindowItem {
                window: item_of_window(&window),
                connections,
                moves: *number,
                connect: self.connect,
            }
        });
        Restoring { window, others }
    }

    /// Opens the store in the personal folder and reads the workspace. Without a personal
    /// folder or a store that opens, nothing is restored or saved, and the app runs as before.
    pub(crate) fn start() -> Self {
        let opened = spelaionssh_config::personal_folder().and_then(|personal| {
            let reopen = crate::settings::current().tabs.reopen_sessions;
            tauri::async_runtime::block_on(async move {
                let workspaces = Workspaces::open(&personal).await.ok()?;
                let restore = workspaces.start(reopen).await.ok()?;
                Some((workspaces, restore))
            })
        });
        let Some((workspaces, restore)) = opened else {
            return Self {
                writer: None,
                layouts: Mutex::default(),
                restore: Mutex::new(None),
                waiting: Mutex::default(),
                connect: false,
                moves: Mutex::default(),
            };
        };
        let (writer, writes) = mpsc::channel::<Write>();
        let spawned = std::thread::Builder::new()
            .name("spelaionssh-workspace".to_owned())
            .spawn(move || write_in_order(&workspaces, &writes));
        Self {
            writer: spawned.is_ok().then_some(writer),
            layouts: Mutex::default(),
            connect: restore.reopen == Reopen::Connect,
            restore: Mutex::new(Some(restore)),
            waiting: Mutex::default(),
            moves: Mutex::default(),
        }
    }

    fn send(&self, write: Write) {
        if let Some(writer) = &self.writer {
            let _ = writer.send(write);
        }
    }

    fn save_now(&self, layouts: &Layouts) {
        self.send(Write::Save(layouts.workspace()));
    }

    /// The window `label` is gone, or is closing while others stay: it leaves the workspace.
    /// The last window closing instead keeps the workspace as it is and ends the run.
    fn leaves(&self, label: &str, last: bool) {
        let Ok(mut layouts) = self.layouts.lock() else {
            return;
        };
        if layouts.frozen {
            return;
        }
        if last {
            layouts.frozen = true;
            self.save_now(&layouts);
            self.send(Write::End);
        } else if layouts.by_label.remove(label).is_some() {
            self.save_now(&layouts);
        }
    }

    /// The app ends: waits a little for the writes sent so far to reach the file.
    pub(crate) fn flush(&self) {
        let (done, wait) = mpsc::channel();
        self.send(Write::Flush(done));
        let _ = wait.recv_timeout(FLUSH_WAIT);
    }
}

/// The writer thread: each write in the order sent; of several saves waiting, only the last.
fn write_in_order(workspaces: &Workspaces, writes: &mpsc::Receiver<Write>) {
    while let Ok(first) = writes.recv() {
        let mut batch = vec![first];
        batch.extend(writes.try_iter());
        let last_save = batch
            .iter()
            .rposition(|write| matches!(write, Write::Save(_)));
        for (index, write) in batch.into_iter().enumerate() {
            match write {
                Write::Save(workspace) if Some(index) == last_save => {
                    let _ = tauri::async_runtime::block_on(workspaces.save(workspace));
                }
                Write::Save(_) => {}
                Write::End => {
                    let _ = tauri::async_runtime::block_on(workspaces.end());
                }
                Write::Flush(done) => {
                    let _ = done.send(());
                }
            }
        }
    }
}

/// The calling window's layout changed: it is saved, with every other window's.
#[command]
pub async fn save_window_layout(
    layout: SavedWindowItem,
    window: WebviewWindow,
    state: tauri::State<'_, WorkspaceState>,
) -> CmdResult<()> {
    if let Ok(mut layouts) = state.layouts.lock()
        && !layouts.frozen
    {
        layouts
            .by_label
            .insert(window.label().to_owned(), window_of_item(&layout));
        state.save_now(&layouts);
    }
    Ok(())
}

/// The person closes the calling window, its tabs about to close: it leaves the workspace,
/// unless it is the last window, whose closing ends the app with the workspace as it is.
#[command]
pub async fn window_closing(
    window: WebviewWindow,
    app: tauri::AppHandle,
    state: tauri::State<'_, WorkspaceState>,
) -> CmdResult<()> {
    state.leaves(window.label(), only_window(&app, window.label()));
    Ok(())
}

/// The calling window's saved tabs, once. For the main window, the first saved window; the
/// other saved windows open now, each to take its own.
#[command]
pub async fn restore_workspace(
    window: WebviewWindow,
    app: tauri::AppHandle,
    state: tauri::State<'_, WorkspaceState>,
    windows: tauri::State<'_, crate::windows::Windows>,
) -> CmdResult<Option<RestoredWindowItem>> {
    let restoring = state.restoring(
        window.label(),
        || windows.new_label(),
        || {
            crate::connections::connection_tree()
                .map(|tree| tree.connections)
                .unwrap_or_default()
        },
    );
    for label in restoring.others {
        if crate::windows::build_window(&app, &label).is_err()
            && let Ok(mut waiting) = state.waiting.lock()
        {
            waiting.remove(&label);
        }
    }
    Ok(restoring.window)
}

/// A window is gone: it leaves the workspace, or, when it was the last, the app ends with the
/// workspace as it is.
pub(crate) fn window_gone(window: &tauri::Window) {
    let last = only_window(window.app_handle(), window.label());
    window
        .state::<WorkspaceState>()
        .leaves(window.label(), last);
}

/// Whether no window but `label` is open (it may already be gone from the list).
fn only_window(app: &tauri::AppHandle, label: &str) -> bool {
    app.webview_windows().keys().all(|open| open == label)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: &str) -> SavedLayoutItem {
        SavedLayoutItem::Pane {
            key: ConnectionKeyItem {
                folder: None,
                id: id.to_owned(),
            },
            custom_name: None,
        }
    }

    #[test]
    fn a_window_survives_the_store_and_back() {
        let item = SavedWindowItem {
            tabs: vec![
                SavedTabItem {
                    layout: pane("web-1"),
                    focused: 0,
                    zoomed: false,
                },
                SavedTabItem {
                    layout: SavedLayoutItem::Split {
                        direction: DirectionItem::Column,
                        children: vec![
                            pane("a"),
                            SavedLayoutItem::Pane {
                                key: ConnectionKeyItem {
                                    folder: Some("/teams/ops".to_owned()),
                                    id: "db".to_owned(),
                                },
                                custom_name: Some("primary".to_owned()),
                            },
                        ],
                        sizes: vec![0.4, 0.6],
                    },
                    focused: 1,
                    zoomed: true,
                },
            ],
            active: Some(1),
            files_width: Some(640.0),
            files_local_share: Some(0.4),
        };
        assert_eq!(item_of_window(&window_of_item(&item)), item);
    }

    #[test]
    fn a_tab_whose_layout_is_not_one_is_left_out_and_the_front_tab_follows() {
        let item = SavedWindowItem {
            tabs: vec![
                SavedTabItem {
                    layout: SavedLayoutItem::Split {
                        direction: DirectionItem::Row,
                        children: vec![pane("lonely")],
                        sizes: vec![1.0],
                    },
                    focused: 0,
                    zoomed: false,
                },
                SavedTabItem {
                    layout: pane("web-1"),
                    focused: 0,
                    zoomed: false,
                },
            ],
            active: Some(1),
            files_width: None,
            files_local_share: None,
        };
        let window = window_of_item(&item);
        assert_eq!(window.tabs.len(), 1);
        assert_eq!(window.active, Some(0));
    }

    #[test]
    fn a_files_panel_size_that_is_not_one_comes_back_as_the_default() {
        let item = SavedWindowItem {
            tabs: Vec::new(),
            active: None,
            files_width: Some(f64::NAN),
            files_local_share: Some(1.5),
        };
        let back = item_of_window(&window_of_item(&item));
        assert_eq!((back.files_width, back.files_local_share), (None, None));
    }

    fn key(id: &str) -> ConnectionKey {
        ConnectionKey::personal(spelaionssh_config::ConnectionId::new(id))
    }

    fn saved_window(id: &str) -> SavedWindow {
        window_of_item(&SavedWindowItem {
            tabs: vec![SavedTabItem {
                layout: pane(id),
                focused: 0,
                zoomed: false,
            }],
            active: Some(0),
            files_width: None,
            files_local_share: None,
        })
    }

    /// The app at start, with a saved window for each of `ids`.
    fn starting(ids: &[&str]) -> WorkspaceState {
        WorkspaceState {
            writer: None,
            layouts: Mutex::default(),
            restore: Mutex::new(Some(Restore {
                workspace: Workspace {
                    windows: ids.iter().map(|id| saved_window(id)).collect(),
                },
                reopen: Reopen::Wait,
                previous: spelaionssh_core::workspace::PreviousRun::Ended,
            })),
            waiting: Mutex::default(),
            connect: false,
            moves: Mutex::default(),
        }
    }

    /// The servers' files: each server's name by its path.
    type Files = Mutex<BTreeMap<String, String>>;

    fn files(servers: &[(&str, &str)]) -> Files {
        Mutex::new(
            servers
                .iter()
                .map(|(path, name)| ((*path).to_owned(), (*name).to_owned()))
                .collect(),
        )
    }

    fn rename(files: &Files, from: &str, to: &str) {
        let mut files = files.lock().unwrap();
        let name = files.remove(from).unwrap();
        files.insert(to.to_owned(), name);
    }

    fn listed(files: &Files) -> Vec<ConnectionItem> {
        files
            .lock()
            .unwrap()
            .iter()
            .map(|(path, name)| ConnectionItem {
                key: ConnectionKeyItem {
                    folder: None,
                    id: path.clone(),
                },
                listing: crate::connections::ConnectionListing::Unreachable {
                    host: Some(name.clone()),
                },
            })
            .collect()
    }

    /// Moves a server's file and tells of it, as `move_connection` does; its number.
    fn move_server(state: &WorkspaceState, files: &Files, from: &str, to: &str) -> u32 {
        let mut told = 0;
        state
            .moving(
                || {
                    rename(files, from, to);
                    Ok(vec![(key(from), key(to))])
                },
                |moved| moved,
                |number, _| told = number,
            )
            .unwrap();
        told
    }

    /// What `label` is answered, as the server each of its panes comes back on.
    fn servers_of(state: &WorkspaceState, files: &Files, label: &str) -> (Vec<String>, u32) {
        let mut windows = 1;
        let restoring = state.restoring(
            label,
            || {
                windows += 1;
                format!("window-{windows}")
            },
            || listed(files),
        );
        let restored = restoring.window.unwrap();
        let mut keys = Vec::new();
        for tab in &window_of_item(&restored.window).tabs {
            keys_of(&tab.layout, &mut keys);
        }
        let servers = keys
            .iter()
            .filter_map(|key| {
                let found = restored.connections.iter().find(|item| item.key == *key)?;
                match &found.listing {
                    crate::connections::ConnectionListing::Unreachable { host } => host.clone(),
                    other => panic!("{other:?}"),
                }
            })
            .collect();
        (servers, restored.moves)
    }

    #[test]
    fn a_tab_moved_before_its_window_asks_comes_back_on_its_own_server() {
        let state = starting(&["a"]);
        let files = files(&[("a", "ana"), ("c", "carlos")]);
        assert_eq!(move_server(&state, &files, "a", "b"), 1);
        assert_eq!(move_server(&state, &files, "c", "a"), 2);
        assert_eq!(
            servers_of(&state, &files, "main"),
            (vec!["ana".to_owned()], 2)
        );
    }

    #[test]
    fn a_window_still_opening_follows_the_moves_too() {
        let state = starting(&["a", "c"]);
        let files = files(&[("a", "ana"), ("c", "carlos")]);
        assert_eq!(
            servers_of(&state, &files, "main"),
            (vec!["ana".to_owned()], 0)
        );
        move_server(&state, &files, "c", "d");
        move_server(&state, &files, "a", "c");
        assert_eq!(
            servers_of(&state, &files, "window-2"),
            (vec!["carlos".to_owned()], 2)
        );
    }

    /// Between a move's change of the files and its number, the files say one thing and the
    /// layouts another: a page that asks then waits for both to agree.
    #[test]
    fn a_window_that_asks_while_the_files_change_gets_its_own_server() {
        let state = starting(&["a"]);
        let files = files(&[("a", "ana"), ("c", "carlos")]);
        let (changed, on_change) = mpsc::channel();
        let (answered, on_answer) = mpsc::channel();
        let (state, files) = (&state, &files);
        std::thread::scope(|threads| {
            threads.spawn(move || {
                state
                    .moving(
                        || {
                            rename(files, "a", "b");
                            rename(files, "c", "a");
                            changed.send(()).unwrap();
                            // An answer that does not wait comes now; one that waits, never.
                            let _ = on_answer.recv_timeout(Duration::from_millis(300));
                            Ok(vec![(key("a"), key("b")), (key("c"), key("a"))])
                        },
                        |moved| moved,
                        |_, _| {},
                    )
                    .unwrap();
            });
            on_change.recv().unwrap();
            let answer = servers_of(state, files, "main");
            let _ = answered.send(());
            assert_eq!(answer, (vec!["ana".to_owned()], 1));
        });
    }

    #[test]
    fn a_move_refused_has_no_number_and_changes_no_layout() {
        let state = starting(&["a"]);
        let files = files(&[("a", "ana")]);
        let refused = state.moving(
            || Err::<Vec<(ConnectionKey, ConnectionKey)>, _>(crate::error::CommandError::NotFound),
            |moved| moved,
            |_, _| panic!("told of a move that was not made"),
        );
        assert!(refused.is_err());
        assert_eq!(
            servers_of(&state, &files, "main"),
            (vec!["ana".to_owned()], 0)
        );
    }

    #[test]
    fn the_panes_of_a_split_tab_and_an_open_windows_layout_follow_too() {
        let state = starting(&[]);
        let mut window = saved_window("a");
        window.tabs[0].layout = SavedLayout::Split {
            direction: SplitDirection::Row,
            children: ["a", "x"]
                .map(|id| SharedLayout {
                    share: 0.5,
                    layout: layout_of_item(&pane(id)).unwrap(),
                })
                .into(),
        };
        state
            .layouts
            .lock()
            .unwrap()
            .by_label
            .insert("main".to_owned(), window);
        move_server(&state, &files(&[("a", "ana")]), "a", "b");
        let layouts = state.layouts.lock().unwrap();
        let mut keys = Vec::new();
        keys_of(&layouts.by_label["main"].tabs[0].layout, &mut keys);
        assert_eq!(
            keys.iter().map(|key| key.id.as_str()).collect::<Vec<_>>(),
            ["b", "x"]
        );
    }

    #[test]
    fn the_main_window_comes_first_then_the_others_as_they_opened() {
        let mut layouts = Layouts::default();
        for (label, id) in [("window-10", "c"), ("main", "a"), ("window-2", "b")] {
            layouts.by_label.insert(
                label.to_owned(),
                window_of_item(&SavedWindowItem {
                    tabs: vec![SavedTabItem {
                        layout: pane(id),
                        focused: 0,
                        zoomed: false,
                    }],
                    active: Some(0),
                    files_width: None,
                    files_local_share: None,
                }),
            );
        }
        let ids: Vec<String> = layouts
            .workspace()
            .windows
            .iter()
            .map(|window| match &window.tabs[0].layout {
                SavedLayout::Pane(pane) => pane.connection.id.clone(),
                SavedLayout::Split { .. } => String::new(),
            })
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }
}
