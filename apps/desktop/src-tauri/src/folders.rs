//! The connection tree's folders changed from the window (CONN-6, SSH-304): created, renamed,
//! moved, copied, deleted, and their own defaults (`_folder.toml`) edited. The configuration
//! and the core do it all and refuse what must be refused; these commands translate, and tell
//! every window what a server's path is now.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    ConnectionKey, FolderContents, FolderFile, FolderRoot, Protocol, SCHEMA_VERSION, ServerFile,
    TreeFolder,
};
use spelaionssh_core::folders::FolderChanged;
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, Manager as _, State};
use tauri_specta::Event as _;

use crate::at_hand::Change;
use crate::connections::{
    ConnectionFields, ConnectionKeyItem, InheritedItem, ProtocolItem, changed_here,
    inherited_items, load, root_text,
};
use crate::error::{CmdResult, CommandError};
use crate::left::{ClearedItem, cleared_items};
use crate::refusals::{count, folder_change_error, folder_error, ids};
use crate::sessions::Sessions;
use crate::workspace::WorkspaceState;

/// A folder of the tree: its team folder (`null`: personal) and its path under `servers/`, `""`
/// for the top.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TreeFolderItem {
    pub team: Option<String>,
    pub path: String,
}

impl From<TreeFolderItem> for TreeFolder {
    fn from(folder: TreeFolderItem) -> Self {
        Self {
            layer: folder.team.map(|root| FolderRoot::new(PathBuf::from(root))),
            path: folder.path,
        }
    }
}

impl From<&TreeFolder> for TreeFolderItem {
    fn from(folder: &TreeFolder) -> Self {
        Self {
            team: folder.layer.as_ref().map(root_text),
            path: folder.path.clone(),
        }
    }
}

/// How much is in a folder, for the question before deleting it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FolderContentsItem {
    /// The servers in it and in the folders below.
    pub servers: u32,
    /// The folders below it, at any depth.
    pub folders: u32,
}

/// Where a folder that moved is, and what the person must know did not follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderMovedItem {
    pub folder: TreeFolderItem,
    /// The servers, by their new ids, agents had access to and have no more.
    pub agents_off: Vec<String>,
    /// The servers, by their new ids, whose saved password the keychain did not move.
    pub passwords_lost: Vec<String>,
    /// The ids where the keychain may still hold a password that is not of the server there.
    pub passwords_left: Vec<String>,
}

/// A server that is now at another path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ConnectionMoveItem {
    pub from: ConnectionKeyItem,
    pub to: ConnectionKeyItem,
}

/// Servers are at other paths now, one or a folder's: a window's tabs of them follow. Numbered
/// in the order they were made, so a window tells which its restored layout has already
/// (`RestoredWindowItem::moves`).
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ConnectionsMoved {
    pub number: u32,
    pub moves: Vec<ConnectionMoveItem>,
}

pub(crate) fn sessions<'a>(state: &'a State<'_, Option<Sessions>>) -> CmdResult<&'a Sessions> {
    state.as_ref().ok_or(CommandError::NoPersonalFolder)
}

/// How many servers and folders are in `folder`.
#[command]
pub async fn folder_contents(folder: TreeFolderItem) -> CmdResult<FolderContentsItem> {
    let contents = load()?
        .folder_contents(&folder.into())
        .map_err(folder_error)?;
    Ok(FolderContentsItem {
        servers: count(contents.servers),
        folders: count(contents.folders),
    })
}

/// The defaults a folder's own `_folder.toml` says, as the connection editor's fields. A folder
/// has no name (it is its directory's), host or certificate there.
#[command]
pub async fn folder_fields(folder: TreeFolderItem) -> CmdResult<ConnectionFields> {
    let defaults = load()?
        .folder_defaults(&folder.into())
        .map_err(folder_error)?;
    Ok(ConnectionFields::of(&as_server(defaults)))
}

/// What a folder takes from the folders above it, each value with its file.
#[command]
pub async fn folder_inherited(folder: TreeFolderItem) -> CmdResult<Vec<InheritedItem>> {
    let config = load()?;
    let folder = TreeFolder::from(folder);
    Ok(config
        .folder_inherited(folder.layer.as_ref(), &folder.path)
        .map(|inherited| inherited_items(&config, folder.layer.as_ref(), &inherited))
        .unwrap_or_default())
}

/// Creates the folder `name` in `parent`; where it is.
#[command]
pub async fn create_folder(
    parent: TreeFolderItem,
    name: String,
    app: AppHandle,
) -> CmdResult<TreeFolderItem> {
    let folder = load()?
        .create_folder(&parent.into(), &name)
        .map_err(folder_error)?;
    changed_here(&app);
    Ok(TreeFolderItem::from(&folder))
}

/// Saves a folder's defaults into its `_folder.toml`, keeping its comments and whatever else it
/// says.
#[command]
pub async fn edit_folder(
    folder: TreeFolderItem,
    fields: ConnectionFields,
    app: AppHandle,
) -> CmdResult<()> {
    let config = load()?;
    let folder = TreeFolder::from(folder);
    let mut defaults = config.folder_defaults(&folder).map_err(folder_error)?;
    apply(fields, &mut defaults);
    config
        .save_folder_defaults(&folder, &defaults)
        .map_err(folder_error)?;
    changed_here(&app);
    Ok(())
}

/// Renames a folder, in its place.
#[command]
pub async fn rename_folder(
    folder: TreeFolderItem,
    name: String,
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<FolderMovedItem> {
    let sessions = sessions(&state)?;
    let change = || {
        let changed = sessions
            .reloaded_core()?
            .rename_folder(&folder.into(), &name);
        sessions.reloaded_core()?;
        changed.map_err(folder_change_error)
    };
    let changed = moving(&app, change, |changed| &changed.moved.servers).await?;
    Ok(folder_moved(&changed))
}

/// Moves a folder, with all that is in it, into `parent`, in the same layer or another.
#[command]
pub async fn move_folder(
    folder: TreeFolderItem,
    parent: TreeFolderItem,
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<FolderMovedItem> {
    let sessions = sessions(&state)?;
    let change = || {
        let changed = sessions
            .reloaded_core()?
            .move_folder(&folder.into(), &parent.into());
        sessions.reloaded_core()?;
        changed.map_err(folder_change_error)
    };
    let changed = moving(&app, change, |changed| &changed.moved.servers).await?;
    Ok(folder_moved(&changed))
}

/// A folder copied: where the copy is, and what was removed from its servers' paths first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FolderCopiedItem {
    pub folder: TreeFolderItem,
    pub cleared: Vec<ClearedItem>,
}

/// Copies a folder beside it, under `name` or the first free name after it.
#[command]
pub async fn duplicate_folder(
    folder: TreeFolderItem,
    name: String,
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<FolderCopiedItem> {
    let copy = sessions(&state)?
        .reloaded_core()?
        .duplicate_folder(&folder.into(), &name)
        .map_err(folder_change_error)?;
    changed_here(&app);
    Ok(FolderCopiedItem {
        folder: TreeFolderItem::from(&copy.folder),
        cleared: cleared_items(&copy.cleared),
    })
}

/// Deletes a folder and what is in it, which must still be what the person was `shown`; the ids of
/// its servers whose saved password the keychain may still hold.
#[command]
pub async fn delete_folder(
    folder: TreeFolderItem,
    shown: FolderContentsItem,
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    let sessions = sessions(&state)?;
    let shown = FolderContents {
        servers: shown.servers as usize,
        folders: shown.folders as usize,
    };
    let gone = sessions
        .reloaded_core()?
        .delete_folder(&folder.into(), shown);
    sessions.reloaded_core()?;
    let gone = gone.map_err(folder_change_error)?;
    crate::at_hand::record(&app, Change::Deleted(gone.servers)).await;
    changed_here(&app);
    Ok(ids(&gone.passwords_left))
}

fn folder_moved(changed: &FolderChanged) -> FolderMovedItem {
    FolderMovedItem {
        folder: (&changed.moved.folder).into(),
        agents_off: ids(&changed.moved.agents_off),
        passwords_lost: ids(&changed.passwords_lost),
        passwords_left: ids(&changed.passwords_left),
    }
}

/// Makes `change`, which moves servers (`servers`, one or a folder's), and all that follows them:
/// the layouts still to be restored and every window's tabs, told in the order the moves were
/// made (`WorkspaceState::moving`), then the pinned and recent ones, and every window's tree.
pub(crate) async fn moving<T>(
    app: &AppHandle,
    change: impl FnOnce() -> CmdResult<T>,
    servers: impl Fn(&T) -> &[(ConnectionKey, ConnectionKey)],
) -> CmdResult<T> {
    let changed = app
        .state::<WorkspaceState>()
        .moving(change, &servers, |number, moved| {
            let moves = moved
                .iter()
                .map(|(from, to)| ConnectionMoveItem {
                    from: from.into(),
                    to: to.into(),
                })
                .collect();
            let _ = ConnectionsMoved { number, moves }.emit(app);
        })?;
    let moved = servers(&changed).to_vec();
    crate::at_hand::record(app, Change::Moved(moved)).await;
    changed_here(app);
    Ok(changed)
}

/// A folder's defaults as a server that says the same, for the editor's fields. Every field is
/// named, so one added to the format is not forgotten here.
fn as_server(folder: FolderFile) -> ServerFile {
    let FolderFile {
        schema_version: _,
        name: _,
        description,
        tags,
        protocol,
        env,
        port,
        user,
        auth,
        identity_file,
        password,
        tunnel,
        keepalive_interval,
        keepalive_count,
        connect_timeout,
        knock,
        knock_pause_ms,
        legacy_algorithms,
        terminal,
        session,
        files,
        tools,
        before_connect,
        forwards,
    } = folder;
    ServerFile {
        description,
        tags,
        protocol,
        env,
        port,
        user,
        auth,
        identity_file,
        password,
        tunnel,
        keepalive_interval,
        keepalive_count,
        connect_timeout,
        knock,
        knock_pause_ms,
        legacy_algorithms,
        terminal,
        session,
        files,
        tools,
        before_connect,
        forwards,
        ..ServerFile::new(String::new())
    }
}

/// Writes the editor's fields into `folder`, keeping what the editor does not show: its name and
/// `before_connect`. Every default is kept whatever the protocol: the servers below may have
/// others, and each takes only what its own has.
fn apply(mut fields: ConnectionFields, folder: &mut FolderFile) {
    let protocol = match (fields.protocol, folder.protocol) {
        (ProtocolItem::Ssh, None) => None,
        (protocol, _) => Some(Protocol::from(protocol)),
    };
    let name = folder.name.take();
    let mut server = as_server(std::mem::take(folder));
    fields.protocol = ProtocolItem::Ssh;
    fields.apply_to(&mut server);
    *folder = FolderFile {
        schema_version: SCHEMA_VERSION,
        name,
        description: server.description,
        tags: server.tags,
        protocol,
        env: server.env,
        port: server.port,
        user: server.user,
        auth: server.auth,
        identity_file: server.identity_file,
        password: server.password,
        tunnel: server.tunnel,
        keepalive_interval: server.keepalive_interval,
        keepalive_count: server.keepalive_count,
        connect_timeout: server.connect_timeout,
        knock: server.knock,
        knock_pause_ms: server.knock_pause_ms,
        legacy_algorithms: server.legacy_algorithms,
        terminal: server.terminal,
        session: server.session,
        files: server.files,
        tools: server.tools,
        before_connect: server.before_connect,
        forwards: server.forwards,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(text: &str) -> FolderFile {
        spelaionssh_config::parse_folder(std::path::Path::new("_folder.toml"), text).unwrap()
    }

    const EVERYTHING: &str = r#"
schema_version = 1
name = "Production"
description = "The live ones"
tags = ["web"]
env = "prod"
port = 2222
user = "deploy"
auth = ["agent", "key"]
identity_file = "~/.ssh/prod"
password = { secret = "prompt" }
tunnel = "bastion"
keepalive_interval = 10
keepalive_count = 2
connect_timeout = 5
knock = [{ port = 7000 }]
knock_pause_ms = 100
legacy_algorithms = false
before_connect = "vpn"
terminal = { type = "xterm" }
session = { command = "tmux", env = { LANG = "C" } }
files = { protocol = "scp" }
tools = [{ name = "rdp" }]
forwards = [{ type = "local", port = 8080, to_host = "db", to_port = 5432 }]
"#;

    /// What the editor reads and saves with nothing changed leaves every default as it was, what
    /// it does not show included.
    #[test]
    fn a_folders_defaults_come_back_as_they_were() {
        for text in [EVERYTHING, "schema_version = 1\n"] {
            let mut saved = folder(text);
            let fields = ConnectionFields::of(&as_server(saved.clone()));
            apply(fields, &mut saved);
            assert_eq!(saved, folder(text));
        }
    }

    /// A folder whose default is Telnet keeps what its SSH servers take from it.
    #[test]
    fn a_telnet_default_keeps_the_ssh_ones() {
        let mut saved = folder(EVERYTHING);
        let mut fields = ConnectionFields::of(&as_server(saved.clone()));
        fields.protocol = ProtocolItem::Telnet;
        apply(fields, &mut saved);
        assert_eq!(saved.protocol, Some(Protocol::Telnet));
        saved.protocol = None;
        assert_eq!(saved, folder(EVERYTHING));
    }
}
