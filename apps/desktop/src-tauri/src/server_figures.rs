//! A server's CPU, memory and disk in the status line (ADR-041, TERM-13): what the core read,
//! as the page shows it; where the person turned it on, for the tree's menus; and which
//! sessions each window shows now, which is what decides whether the core reads at all.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{Config, FiguresTarget, FolderRoot, TreeFolder};
use spelaionssh_core::{Figures, NoFigures, ServerFigures, SessionId};
use spelaionssh_desktop_macros::command;
use tauri::{Manager, State, WebviewWindow};

use crate::connections::ConnectionKeyItem;
use crate::error::CmdResult;
use crate::folders::TreeFolderItem;
use crate::sessions::{SessionIdItem, Sessions};

/// What a session shows of its server's load: the core's `ServerFigures`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ServerFiguresItem {
    /// On, and nothing read yet.
    Starting,
    Reading {
        figures: FiguresItem,
    },
    /// Nothing was typed or printed for a while: the last figures, and when they were read, in
    /// seconds since 1970.
    Paused {
        figures: FiguresItem,
        at: u32,
    },
    NotAvailable {
        why: NoFiguresItem,
    },
}

/// One reading; `null` for what the server did not give.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FiguresItem {
    /// 0 to 100.
    pub cpu_percent: Option<u8>,
    pub memory: Option<MemoryFiguresItem>,
    /// Of `/`, 0 to 100.
    pub disk_percent: Option<u8>,
}

/// In MiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MemoryFiguresItem {
    pub used_mib: u32,
    pub total_mib: u32,
}

/// Why a server gives no figures: the core's `NoFigures`, by its names.
#[expect(clippy::enum_variant_names)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum NoFiguresItem {
    NoSftp,
    NoProc,
    NoFreeSession,
    NoAnswer,
}

impl From<ServerFigures> for ServerFiguresItem {
    fn from(shown: ServerFigures) -> Self {
        match shown {
            ServerFigures::Starting => Self::Starting,
            ServerFigures::Reading { figures } => Self::Reading {
                figures: figures.into(),
            },
            ServerFigures::Paused { figures, at } => Self::Paused {
                figures: figures.into(),
                at: at.duration_since(UNIX_EPOCH).map_or(0, |since| {
                    u32::try_from(since.as_secs()).unwrap_or(u32::MAX)
                }),
            },
            ServerFigures::NotAvailable { why } => Self::NotAvailable {
                why: match why {
                    NoFigures::NoSftp => NoFiguresItem::NoSftp,
                    NoFigures::NoProc => NoFiguresItem::NoProc,
                    NoFigures::NoFreeSession => NoFiguresItem::NoFreeSession,
                    NoFigures::NoAnswer => NoFiguresItem::NoAnswer,
                },
            },
        }
    }
}

impl From<Figures> for FiguresItem {
    fn from(figures: Figures) -> Self {
        Self {
            cpu_percent: figures.cpu_percent,
            memory: figures.memory.map(|memory| MemoryFiguresItem {
                used_mib: mib(memory.used),
                total_mib: mib(memory.total),
            }),
            disk_percent: figures.disk_percent,
        }
    }
}

fn mib(bytes: u64) -> u32 {
    u32::try_from(bytes >> 20).unwrap_or(u32::MAX)
}

/// Where the figures are on, for the tree's menus: what the nearest entry of the person's
/// `ssh/server-figures.toml` says of each server and folder there is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FiguresShownItem {
    pub servers: Vec<ConnectionKeyItem>,
    /// Folders of the tree, each open team folder's own row (`path` `""`) among them.
    pub folders: Vec<TreeFolderItem>,
    /// The file does not load: nothing is on until it does. Why, with its file and line.
    pub problem: Option<crate::problems::FileProblemItem>,
}

impl FiguresShownItem {
    pub(crate) fn of(config: &Config, teams: &[FolderRoot]) -> Self {
        let servers: Vec<_> = config
            .list()
            .into_iter()
            .map(|summary| summary.key)
            .collect();
        let mut folders: BTreeSet<(Option<FolderRoot>, String)> = teams
            .iter()
            .map(|root| (Some(root.clone()), String::new()))
            .collect();
        // A folder may be only a directory that the servers' ids name.
        for key in &servers {
            let mut path = key.id.as_str();
            while let Some((above, _)) = path.rsplit_once('/') {
                folders.insert((key.folder.clone(), above.to_owned()));
                path = above;
            }
        }
        for folder in config.folders() {
            folders.insert((folder.layer, folder.path));
        }
        Self {
            servers: servers
                .iter()
                .filter(|key| config.shows_server_figures(&FiguresTarget::Server((*key).clone())))
                .map(ConnectionKeyItem::from)
                .collect(),
            folders: folders
                .into_iter()
                .filter(|(layer, path)| {
                    config.shows_server_figures(&FiguresTarget::Folder(TreeFolder {
                        layer: layer.clone(),
                        path: path.clone(),
                    }))
                })
                .map(|(layer, path)| TreeFolderItem {
                    team: layer.as_ref().map(crate::connections::root_text),
                    path,
                })
                .collect(),
            problem: config.server_figures_problem().map(Into::into),
        }
    }
}

/// A server, or a folder of the tree and what is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FiguresTargetItem {
    Server { key: ConnectionKeyItem },
    Folder { folder: TreeFolderItem },
}

impl From<FiguresTargetItem> for FiguresTarget {
    fn from(target: FiguresTargetItem) -> Self {
        match target {
            FiguresTargetItem::Server { key } => Self::Server(key.into()),
            FiguresTargetItem::Folder { folder } => Self::Folder(folder.into()),
        }
    }
}

/// Turns the figures on or off for a server or a folder, in the person's own file: a team
/// folder's file has no field for it. The sessions open now follow at once, and every window's
/// tree.
#[command]
pub async fn set_server_figures(
    target: FiguresTargetItem,
    on: bool,
    app: tauri::AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let sessions = state
        .as_ref()
        .ok_or(crate::error::CommandError::NoPersonalFolder)?;
    let personal = spelaionssh_config::personal_folder()
        .ok_or(crate::error::CommandError::NoPersonalFolder)?;
    spelaionssh_config::set_server_figures(&personal, &target.into(), on)
        .map_err(|error| crate::reasons::not_saved(crate::reasons::figures_write(error)))?;
    sessions.reloaded_core()?;
    crate::connections::changed_here(&app);
    Ok(())
}

/// The sessions whose panes each window shows, by the window's label. A minimised window shows
/// none of them.
#[derive(Default)]
pub struct InView(Mutex<HashMap<String, WindowView>>);

#[derive(Default)]
struct WindowView {
    sessions: Vec<SessionId>,
    minimised: bool,
}

impl WindowView {
    fn seen(&self) -> Vec<SessionId> {
        if self.minimised {
            Vec::new()
        } else {
            self.sessions.clone()
        }
    }
}

impl InView {
    /// The page of `label` shows `sessions` now: which of them somebody can see.
    fn shows(&self, label: &str, sessions: Vec<SessionId>) -> Vec<SessionId> {
        let Ok(mut windows) = self.0.lock() else {
            return Vec::new();
        };
        let view = windows.entry(label.to_owned()).or_default();
        view.sessions = sessions;
        view.seen()
    }

    /// Whether `label` is minimised now: what is seen of it, when that changed.
    fn minimised(&self, label: &str, minimised: bool) -> Option<Vec<SessionId>> {
        let mut windows = self.0.lock().ok()?;
        let view = windows.entry(label.to_owned()).or_default();
        (view.minimised != minimised).then(|| {
            view.minimised = minimised;
            view.seen()
        })
    }

    fn gone(&self, label: &str) {
        if let Ok(mut windows) = self.0.lock() {
            windows.remove(label);
        }
    }
}

/// The calling window's panes on screen are these sessions' and no others: it says so each time
/// that changes. Not `async`, so two calls are taken in the order they were made.
#[command]
pub fn sessions_in_view(
    sessions: Vec<SessionIdItem>,
    window: WebviewWindow,
    in_view: State<'_, InView>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    if let Some(core) = state.as_ref() {
        let sessions = sessions.into_iter().map(|session| SessionId(session.0));
        let seen = in_view.shows(window.label(), sessions.collect());
        core.core.window_shows(window.label(), seen);
    }
    Ok(())
}

/// A window minimised, brought back or gone changes what is seen. No event says "minimised":
/// Windows tells it with the size, and the window is asked. Where neither event comes, the page
/// itself says it is hidden (`App.tsx`).
pub(crate) fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    let in_view = window.state::<InView>();
    let seen = match event {
        tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Focused(_) => window
            .is_minimized()
            .ok()
            .and_then(|minimised| in_view.minimised(window.label(), minimised)),
        tauri::WindowEvent::Destroyed => {
            in_view.gone(window.label());
            Some(Vec::new())
        }
        _ => None,
    };
    let state = window.state::<Option<Sessions>>();
    if let (Some(seen), Some(sessions)) = (seen, state.as_ref()) {
        sessions.core.window_shows(window.label(), seen);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use spelaionssh_core::MemoryFigures;

    use super::*;

    #[test]
    fn a_minimised_window_shows_none_of_its_sessions_until_it_is_back() {
        let in_view = InView::default();
        let both = vec![SessionId(1), SessionId(2)];
        assert_eq!(in_view.shows("main", both.clone()), both);
        // Its size changing is not news.
        assert_eq!(in_view.minimised("main", false), None);
        assert_eq!(in_view.minimised("main", true), Some(Vec::new()));
        assert_eq!(in_view.minimised("main", true), None);
        // Another tab comes to the front of it meanwhile: still nobody sees it.
        assert_eq!(in_view.shows("main", vec![SessionId(2)]), Vec::new());
        // Another window is another matter.
        assert_eq!(
            in_view.shows("window-2", vec![SessionId(3)]),
            vec![SessionId(3)]
        );
        assert_eq!(in_view.minimised("main", false), Some(vec![SessionId(2)]));
    }

    #[test]
    fn a_window_that_is_gone_is_forgotten() {
        let in_view = InView::default();
        in_view.shows("window-2", vec![SessionId(1)]);
        in_view.minimised("window-2", true);
        in_view.gone("window-2");
        assert_eq!(
            in_view.shows("window-2", vec![SessionId(4)]),
            vec![SessionId(4)]
        );
    }

    #[test]
    fn the_page_gets_the_figures_as_numbers_and_nothing_else() {
        let figures = Figures {
            cpu_percent: Some(12),
            memory: Some(MemoryFigures {
                used: 5_476_083_302,
                total: 16_642_998_272,
            }),
            disk_percent: None,
        };
        let paused = ServerFigures::Paused {
            figures,
            at: UNIX_EPOCH + Duration::from_secs(1_500),
        };
        assert_eq!(
            serde_json::to_value(ServerFiguresItem::from(paused)).unwrap(),
            serde_json::json!({
                "state": "paused",
                "figures": {
                    "cpuPercent": 12,
                    "memory": { "usedMib": 5_222, "totalMib": 15_872 },
                    "diskPercent": null,
                },
                "at": 1500,
            })
        );
        assert_eq!(
            serde_json::to_value(ServerFiguresItem::from(ServerFigures::NotAvailable {
                why: NoFigures::NoFreeSession
            }))
            .unwrap(),
            serde_json::json!({ "state": "notAvailable", "why": "noFreeSession" })
        );
    }
}
