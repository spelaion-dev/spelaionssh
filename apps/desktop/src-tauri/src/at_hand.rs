//! The servers at hand (SSH-137, CONN-9): pinning, and the pinned and recent servers the side
//! panel, the palette and the Servers menu show. What is kept and how it reads is the core's
//! (`spelaionssh_core::at_hand`); this module only carries keys, and tells every window when
//! the list changed.
//!
//! Opening one of them goes through the page's own path, the tree's: nothing here opens a
//! session, and a team folder's server is checked by the configuration when it opens.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{ConnectionKey, personal_folder};
use spelaionssh_core::at_hand::AtHand;
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::connections::ConnectionKeyItem;
use crate::error::{CmdResult, CommandError};

/// The app's hold on the servers at hand; none without a personal folder or a store that opens,
/// and then nothing is pinned or recorded.
pub struct AtHandState(Option<AtHand>);

impl AtHandState {
    pub(crate) fn start() -> Self {
        Self(personal_folder().and_then(|personal| {
            tauri::async_runtime::block_on(async move { AtHand::open(&personal).await.ok() })
        }))
    }
}

/// The pinned servers in the order they were pinned, then the recent ones that are not pinned,
/// the latest first. A key that no longer names a server is the page's to leave out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AtHandItem {
    pub pinned: Vec<ConnectionKeyItem>,
    pub recent: Vec<ConnectionKeyItem>,
}

/// A server was pinned, unpinned, opened, moved or deleted: every window reads the list again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct AtHandChanged;

fn held<'a>(state: &'a State<'_, AtHandState>) -> CmdResult<&'a AtHand> {
    state.0.as_ref().ok_or(CommandError::NoPersonalFolder)
}

/// The servers at hand.
#[command]
pub async fn at_hand(state: State<'_, AtHandState>) -> CmdResult<AtHandItem> {
    let list = held(&state)?
        .list()
        .await
        .map_err(|error| crate::reasons::unreadable(crate::reasons::store(error)))?;
    Ok(AtHandItem {
        pinned: list.pinned.iter().map(ConnectionKeyItem::from).collect(),
        recent: list.recent.iter().map(ConnectionKeyItem::from).collect(),
    })
}

/// Pins a server: it stays at hand, after the ones pinned before it.
#[command]
pub async fn pin_connection(
    key: ConnectionKeyItem,
    app: AppHandle,
    state: State<'_, AtHandState>,
) -> CmdResult<()> {
    held(&state)?
        .pin(&key.into())
        .await
        .map_err(|error| crate::reasons::not_saved(crate::reasons::store(error)))?;
    let _ = AtHandChanged.emit(&app);
    Ok(())
}

/// Unpins a server.
#[command]
pub async fn unpin_connection(
    key: ConnectionKeyItem,
    app: AppHandle,
    state: State<'_, AtHandState>,
) -> CmdResult<()> {
    held(&state)?
        .unpin(&key.into())
        .await
        .map_err(|error| crate::reasons::not_saved(crate::reasons::store(error)))?;
    let _ = AtHandChanged.emit(&app);
    Ok(())
}

/// What happened to one server, or a folder's, that changes the list.
pub(crate) enum Change {
    /// The person opened a session to it.
    Opened(ConnectionKey),
    /// Files moved, one or a folder's: each pair's first server is now the second.
    Moved(Vec<(ConnectionKey, ConnectionKey)>),
    /// Their files were deleted.
    Deleted(Vec<ConnectionKey>),
}

/// Records `change` and tells every window. A store that fails loses only this: the session,
/// the move or the delete has happened all the same.
pub(crate) async fn record(app: &AppHandle, change: Change) {
    let Some(at_hand) = app
        .try_state::<AtHandState>()
        .and_then(|state| state.0.clone())
    else {
        return;
    };
    let done = match &change {
        Change::Opened(key) => at_hand.opened(key).await,
        Change::Moved(servers) => at_hand.moved(servers).await,
        Change::Deleted(servers) => at_hand.forget(servers).await,
    };
    if done.is_ok() {
        let _ = AtHandChanged.emit(app);
    }
}
