//! The file explorer's commands (SSH-53, FILE-2, ADR-010): a server's files opened through the
//! core (`Core::open_files`, on its route's connection), listed and changed by path. These
//! commands only translate: a file's contents never pass through the page, only listings and
//! what the person asks to do to a path.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use specta::Type;
use spelaionssh_core::files::{
    EntryKind, FileAction, Files, FilesError, RemotePath, StartupFileAdded, StartupShell,
};
use spelaionssh_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::connections::ConnectionKeyItem;
use crate::containers::ContainerEngineItem;
use crate::error::{CmdResult, CommandError};
use crate::sessions::Sessions;

/// An open explorer: its server's connection, and its files.
#[derive(Clone)]
pub(crate) struct Opened {
    pub(crate) key: spelaionssh_core::ConnectionKey,
    pub(crate) files: Arc<Files>,
}

/// The open explorers, by the handle the page holds.
static OPEN: Mutex<Option<HashMap<u32, Opened>>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);

/// The explorer `handle` names, with its connection: what a transfer from it needs.
pub(crate) fn opened(handle: u32) -> CmdResult<Opened> {
    OPEN.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .and_then(|open| open.get(&handle).cloned())
        .ok_or(CommandError::NotFound)
}

fn explorer(handle: u32) -> CmdResult<Arc<Files>> {
    opened(handle).map(|opened| opened.files)
}

pub(crate) fn failed(error: FilesError) -> CommandError {
    crate::reasons::files(error).into_error(crate::reasons::files_failed)
}

/// What the explorer does to a container's files that its image may lack a program for
/// (SSH-97).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum FileActionItem {
    Download,
    Upload,
    MakeFolder,
    Rename,
    Delete,
    Permissions,
}

impl From<FileAction> for FileActionItem {
    fn from(action: FileAction) -> Self {
        match action {
            FileAction::Download => Self::Download,
            FileAction::Upload => Self::Upload,
            FileAction::MakeFolder => Self::MakeFolder,
            FileAction::Rename => Self::Rename,
            FileAction::Delete => Self::Delete,
            FileAction::Permissions => Self::Permissions,
        }
    }
}

/// An action the container's image has no program for, and that program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct UnavailableItem {
    pub action: FileActionItem,
    pub program: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum EntryKindItem {
    File,
    Folder,
    Link,
    Other,
}

/// One entry of a folder, as the explorer lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct EntryItem {
    /// As the server's bytes read as text; a name that is not UTF-8 shows its bytes replaced,
    /// and nothing is done to it (`readable` is false).
    pub name: String,
    pub readable: bool,
    pub kind: EntryKindItem,
    /// Bytes; `null` when the server says none. Whole numbers up to 2^53 reach the page exactly.
    #[specta(type = Option<f64>)]
    pub size: Option<u64>,
    /// Seconds since 1970.
    pub modified: Option<u32>,
    /// The permission bits (`0o7777`).
    pub permissions: Option<u32>,
    /// The owner's name, else its number.
    pub owner: Option<String>,
    pub group: Option<String>,
}

/// An explorer opened: its handle, and the folder it starts in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExplorerItem {
    pub handle: u32,
    /// The server's start directory (SSH-120) when it could be opened, else the home folder.
    pub home: String,
    /// The server's start directory, as its file writes it, when it could not be opened: the
    /// explorer starts in the home folder instead.
    pub start_not_opened: Option<String>,
    /// Which connection of its server it is on (ADR-021).
    pub connection: u32,
    /// The server has no SFTP: its files go by commands and SCP (SSH-57), and names that are
    /// not UTF-8, times and owner names cannot be shown or changed.
    pub without_sftp: bool,
    /// The container whose files these are (SSH-97), by its name; `null` for the server's.
    pub container: Option<String>,
    /// What its image has no program for: turned off in the explorer, saying why.
    pub unavailable: Vec<UnavailableItem>,
}

/// Opens the files of a connection's server, on its route's connection: a session's, or a new
/// one with its questions asked in this window.
#[command]
pub async fn files_open(
    key: ConnectionKeyItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ExplorerItem> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let core = sessions.reloaded_core()?;
    let key: spelaionssh_core::ConnectionKey = key.into();
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, key.id.to_string());
    let files = core.open_files(&key, interaction).await.map_err(failed)?;
    explorer_opened(key, files).await
}

/// Opens the files of the container `name` of a connection's host, run by its `engine`
/// (SSH-97, CONT-5): through the host's engine on its connection, the core checking the name
/// and what the image has.
#[command]
pub async fn files_open_container(
    key: ConnectionKeyItem,
    engine: ContainerEngineItem,
    name: String,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ExplorerItem> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let core = sessions.reloaded_core()?;
    let key: spelaionssh_core::ConnectionKey = key.into();
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, key.id.to_string());
    let files = core
        .open_container_files(&key, engine.into(), &name, interaction)
        .await
        .map_err(failed)?;
    explorer_opened(key, files).await
}

/// Opens the files of a pod's container through the `kubectl` of a connection's host (SSH-105,
/// CONT-5): the same explorer as a container's, the core checking every name and what the image
/// has. `target`'s session is not used.
#[command]
pub async fn files_open_pod(
    key: ConnectionKeyItem,
    target: crate::kube::PodTargetItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ExplorerItem> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let core = sessions.reloaded_core()?;
    let key: spelaionssh_core::ConnectionKey = key.into();
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, key.id.to_string());
    let files = core
        .open_pod_files(&key, &target.into(), interaction)
        .await
        .map_err(failed)?;
    explorer_opened(key, files).await
}

/// Keeps `files` under a new handle, and says where they start.
async fn explorer_opened(
    key: spelaionssh_core::ConnectionKey,
    files: Files,
) -> CmdResult<ExplorerItem> {
    let start = files.start_folder().await;
    let home = start.path.display();
    let start_not_opened = start.not_opened.map(|not_opened| not_opened.directory);
    let handle = NEXT.fetch_add(1, Ordering::Relaxed);
    let connection = files.connection_number();
    let without_sftp = files.without_sftp_subsystem();
    let container = files.container().map(str::to_owned);
    let unavailable = files
        .unavailable()
        .into_iter()
        .map(|(action, program)| UnavailableItem {
            action: action.into(),
            program: program.to_owned(),
        })
        .collect();
    OPEN.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(
            handle,
            Opened {
                key,
                files: Arc::new(files),
            },
        );
    Ok(ExplorerItem {
        handle,
        home,
        start_not_opened,
        connection,
        without_sftp,
        container,
        unavailable,
    })
}

/// Closes an explorer: its SFTP channel goes, and its connection with it if nothing else uses it.
#[command]
pub async fn files_close(handle: u32, state: State<'_, Option<Sessions>>) -> CmdResult<()> {
    // Its edits go with it, and their local copies.
    if let Some(sessions) = state.as_ref() {
        sessions.core().edits().close_owner(u64::from(handle));
    }
    // And the comparison it was making.
    crate::sync::explorer_closed(handle);
    OPEN.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
        .and_then(|open| open.remove(&handle));
    Ok(())
}

/// Every entry of the folder `path`, its owners named where the server can say.
#[command]
pub async fn files_list(handle: u32, path: String) -> CmdResult<Vec<EntryItem>> {
    let files = explorer(handle)?;
    let entries = files
        .list_all(&RemotePath::from(path.as_str()))
        .await
        .map_err(failed)?;
    // Each owner once: a folder of 50,000 entries usually has one or two.
    let uids: Vec<u32> = entries
        .iter()
        .filter_map(|e| e.metadata.uid)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let gids: Vec<u32> = entries
        .iter()
        .filter_map(|e| e.metadata.gid)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let (users, groups) = files.owner_names(&uids, &gids).await;
    Ok(entries
        .into_iter()
        .map(|entry| {
            let readable = std::str::from_utf8(&entry.name).is_ok();
            let meta = entry.metadata;
            EntryItem {
                name: String::from_utf8_lossy(&entry.name).into_owned(),
                readable,
                kind: kind_item(meta.kind),
                size: meta.size,
                modified: meta.modified,
                permissions: meta.permissions,
                owner: meta
                    .uid
                    .map(|uid| users.get(&uid).cloned().unwrap_or_else(|| uid.to_string())),
                group: meta
                    .gid
                    .map(|gid| groups.get(&gid).cloned().unwrap_or_else(|| gid.to_string())),
            }
        })
        .collect())
}

/// What `path` is, following a link: whether it is a folder, for opening a link.
#[command]
pub async fn files_is_folder(handle: u32, path: String) -> CmdResult<bool> {
    let files = explorer(handle)?;
    let meta = files
        .stat(&RemotePath::from(path.as_str()))
        .await
        .map_err(failed)?;
    Ok(meta.kind == EntryKind::Folder)
}

/// A path found on the server (SSH-58): absolute, and what it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct LocatedItem {
    pub path: String,
    pub kind: EntryKindItem,
}

/// Where `path` is and what it is, a link followed (SSH-58, FILE-7): a path selected in a
/// terminal or pasted in the path bar, opened or downloaded through the file client and never
/// run. A relative path is taken from the home folder; the page resolves one from the
/// directory the shell reported before it asks.
#[command]
pub async fn files_locate(handle: u32, path: String) -> CmdResult<LocatedItem> {
    let files = explorer(handle)?;
    let located = files
        .locate(&RemotePath::from(path.as_str()))
        .await
        .map_err(failed)?;
    Ok(LocatedItem {
        path: located.path.display(),
        kind: kind_item(located.kind),
    })
}

fn kind_item(kind: EntryKind) -> EntryKindItem {
    match kind {
        EntryKind::File => EntryKindItem::File,
        EntryKind::Folder => EntryKindItem::Folder,
        EntryKind::Link => EntryKindItem::Link,
        EntryKind::Fifo
        | EntryKind::Socket
        | EntryKind::CharDevice
        | EntryKind::BlockDevice
        | EntryKind::Unknown => EntryKindItem::Other,
    }
}

#[command]
pub async fn files_make_folder(handle: u32, path: String) -> CmdResult<()> {
    explorer(handle)?
        .make_folder(&RemotePath::from(path.as_str()))
        .await
        .map_err(failed)
}

/// Renames `from` to `to`; an existing `to` is an error, never replaced.
#[command]
pub async fn files_rename(handle: u32, from: String, to: String) -> CmdResult<()> {
    explorer(handle)?
        .rename(
            &RemotePath::from(from.as_str()),
            &RemotePath::from(to.as_str()),
            false,
        )
        .await
        .map_err(failed)
}

/// Deletes `path`: a file, or a folder with everything in it. The page asks first.
#[command]
pub async fn files_delete(handle: u32, path: String, folder: bool) -> CmdResult<()> {
    let files = explorer(handle)?;
    let path = RemotePath::from(path.as_str());
    if folder {
        files.remove_tree(&path).await
    } else {
        files.remove_file(&path).await
    }
    .map_err(failed)
}

/// Sets `path`'s permission bits (`0o7777`).
#[command]
pub async fn files_set_permissions(handle: u32, path: String, mode: u32) -> CmdResult<()> {
    explorer(handle)?
        .set_permissions(&RemotePath::from(path.as_str()), mode & 0o7777)
        .await
        .map_err(failed)
}

/// A shell the follow-the-terminal snippet is given for (SSH-58, SSH-279).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SnippetShellItem {
    Bash,
    Zsh,
    Sh,
}

impl From<SnippetShellItem> for StartupShell {
    fn from(shell: SnippetShellItem) -> Self {
        match shell {
            SnippetShellItem::Bash => StartupShell::Bash,
            SnippetShellItem::Zsh => StartupShell::Zsh,
            SnippetShellItem::Sh => StartupShell::Sh,
        }
    }
}

/// What makes a shell report its directory, and where it is added: the core's text, shown and
/// copied as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FollowSnippetItem {
    /// The snippet, for the person to copy.
    pub snippet: String,
    /// The startup file it is added to, as a person reads it: `~/.bashrc`.
    pub file: String,
    /// The exact text "Add to my startup file" appends: the snippet between its marker lines.
    pub addition: String,
}

/// The follow-the-terminal snippet for `shell`, its startup file and what adding it appends.
#[command]
pub fn follow_snippet(shell: SnippetShellItem) -> FollowSnippetItem {
    let shell = StartupShell::from(shell);
    FollowSnippetItem {
        snippet: shell.snippet().to_owned(),
        file: shell.file_shown(),
        addition: shell.addition(),
    }
}

/// What adding the snippet did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum StartupFileAddedItem {
    /// The startup file now ends with it.
    Added,
    /// Its markers were already there: nothing was written.
    AlreadyThere,
}

/// Adds `shell`'s snippet to the login user's startup file in its home, over the explorer
/// `handle`'s file channel (SSH-279): the core reads the file, appends the snippet between its
/// markers unless they are there, and writes it back. Only on the person's click; nothing is
/// typed into a terminal.
#[command]
pub async fn files_add_to_startup_file(
    handle: u32,
    shell: SnippetShellItem,
) -> CmdResult<StartupFileAddedItem> {
    let added = explorer(handle)?
        .add_to_startup_file(shell.into())
        .await
        .map_err(failed)?;
    Ok(match added {
        StartupFileAdded::Added => StartupFileAddedItem::Added,
        StartupFileAdded::AlreadyThere => StartupFileAddedItem::AlreadyThere,
    })
}
