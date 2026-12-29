//! The transfers panel's commands (SSH-55, FILE-4): the core's queue (`Core::transfers`), shared
//! by every window, listed, changed by id, and told to every window as it changes. A download
//! started from an explorer goes to the system's Downloads folder, or to the folder the local
//! pane shows (SSH-54), under the remote name, which is checked here: the page names at most
//! the folder, never the file. An upload takes a local file or folder the person dragged, and
//! goes into a server's folder under its own name. File contents never pass through the page.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::files::{FilesError, RemotePath};
use spelaionssh_core::sync::Direction;
use spelaionssh_core::transfers::{
    Job, SyncCounts, SyncProblem, SyncTrouble, TransferEvent, TransferFailure, TransferId,
    TransferState, TransferSummary, Waiting, WhenExists,
};
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_specta::Event;

use crate::connections::ConnectionKeyItem;
use crate::error::{CmdResult, CommandError};
use crate::sessions::Sessions;

/// A transfer's id on the page. Exact up to 2^53, far past any run of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct TransferIdItem(#[specta(type = u32)] pub u64);

/// Why a queued transfer waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WaitingItem {
    /// Behind others: two already run on its server's connection.
    InLine,
    /// The server takes no more sessions on its connection; it starts when one is free.
    NoFreeSession { message: String },
}

/// A transfer's lifecycle, as the core has it (`TransferState`). Byte counts are exact up to
/// 2^53 (8 PiB).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TransferStateItem {
    Queued {
        waiting: WaitingItem,
    },
    #[serde(rename_all = "camelCase")]
    Running {
        #[specta(type = u32)]
        done: u64,
        #[specta(type = Option<u32>)]
        total: Option<u64>,
        #[specta(type = u32)]
        bytes_per_second: u64,
    },
    Paused {
        #[specta(type = u32)]
        done: u64,
        #[specta(type = Option<u32>)]
        total: Option<u64>,
    },
    Done {
        #[specta(type = u32)]
        bytes: u64,
        #[specta(type = u32)]
        files: u64,
        /// What a synchronisation did besides; `null` for any other transfer.
        sync: Option<SyncCountsItem>,
    },
    Failed {
        failure: TransferFailureItem,
    },
    Cancelled,
}

/// What a synchronisation did, besides the files it copied (`SyncCounts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncCountsItem {
    pub deleted: u32,
    pub skipped: u32,
    pub times_not_kept: u32,
}

impl From<SyncCounts> for SyncCountsItem {
    fn from(counts: SyncCounts) -> Self {
        SyncCountsItem {
            deleted: counts.deleted,
            skipped: counts.skipped,
            times_not_kept: counts.times_not_kept,
        }
    }
}

/// An entry a synchronisation skipped, failed on, or whose time was not kept (`SyncProblem`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct SyncProblemItem {
    pub path: String,
    pub what: SyncTroubleItem,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SyncTroubleItem {
    Changed,
    NotEmpty,
    TimeNotKept,
    Failed { message: String },
}

impl From<SyncProblem> for SyncProblemItem {
    fn from(problem: SyncProblem) -> Self {
        SyncProblemItem {
            path: problem.path,
            what: match problem.what {
                SyncTrouble::Changed => SyncTroubleItem::Changed,
                SyncTrouble::NotEmpty => SyncTroubleItem::NotEmpty,
                SyncTrouble::TimeNotKept => SyncTroubleItem::TimeNotKept,
                SyncTrouble::Failed { message } => SyncTroubleItem::Failed { message },
            },
        }
    }
}

/// Why a transfer failed (`TransferFailure`): a lost connection and a closed channel are said
/// in the page's language; anything else is the core's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TransferFailureItem {
    /// The connection to `server` ended while `path` was being transferred.
    ConnectionLost {
        path: String,
        server: String,
    },
    /// `server` closed the file channel `path` was being transferred on.
    ChannelClosed {
        path: String,
        server: String,
    },
    /// So many entries of a synchronisation could not be done (`transfer_sync_problems`).
    SyncInPart {
        failed: u32,
    },
    /// An update of the app was being installed, which would have cut it.
    UpdateInstalling,
    Other {
        message: String,
    },
}

impl From<TransferFailure> for TransferFailureItem {
    fn from(failure: TransferFailure) -> Self {
        match failure {
            TransferFailure::ConnectionLost { path, server } => {
                TransferFailureItem::ConnectionLost { path, server }
            }
            TransferFailure::ChannelClosed { path, server } => {
                TransferFailureItem::ChannelClosed { path, server }
            }
            TransferFailure::SyncInPart { failed } => TransferFailureItem::SyncInPart { failed },
            TransferFailure::UpdateInstalling => TransferFailureItem::UpdateInstalling,
            TransferFailure::Other { message } => TransferFailureItem::Other { message },
        }
    }
}

impl From<TransferState> for TransferStateItem {
    fn from(state: TransferState) -> Self {
        match state {
            TransferState::Queued { waiting } => TransferStateItem::Queued {
                waiting: match waiting {
                    Waiting::InLine => WaitingItem::InLine,
                    Waiting::NoFreeSession { message } => WaitingItem::NoFreeSession { message },
                },
            },
            TransferState::Running {
                done,
                total,
                bytes_per_second,
            } => TransferStateItem::Running {
                done,
                total,
                bytes_per_second,
            },
            TransferState::Paused { done, total } => TransferStateItem::Paused { done, total },
            TransferState::Done { bytes, files, sync } => TransferStateItem::Done {
                bytes,
                files,
                sync: sync.map(SyncCountsItem::from),
            },
            TransferState::Failed { failure } => TransferStateItem::Failed {
                failure: failure.into(),
            },
            TransferState::Cancelled => TransferStateItem::Cancelled,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TransferDirectionItem {
    Download,
    Upload,
}

/// One transfer, as the panel lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TransferItem {
    pub id: TransferIdItem,
    pub connection: ConnectionKeyItem,
    pub direction: TransferDirectionItem,
    /// Whether it is a synchronisation of two folders.
    pub sync: bool,
    /// The path on the server, as its bytes read as text.
    pub remote: String,
    /// The path on this computer.
    pub local: String,
    pub state: TransferStateItem,
}

impl From<TransferSummary> for TransferItem {
    fn from(summary: TransferSummary) -> Self {
        let sync = matches!(summary.job, Job::Sync(_));
        let (direction, remote, local) = match summary.job {
            Job::Download { remote, local } => (TransferDirectionItem::Download, remote, local),
            Job::Upload { local, remote } => (TransferDirectionItem::Upload, remote, local),
            Job::Sync(sync) => {
                let direction = match sync.direction {
                    Direction::ToServer => TransferDirectionItem::Upload,
                    Direction::ToComputer => TransferDirectionItem::Download,
                };
                (direction, sync.remote.clone(), sync.local.clone())
            }
        };
        TransferItem {
            id: TransferIdItem(summary.id.0),
            connection: ConnectionKeyItem::from(&summary.connection),
            direction,
            sync,
            remote: remote.display(),
            local: local.to_string_lossy().into_owned(),
            state: summary.state.into(),
        }
    }
}

/// A transfer changed, told to every window: the panel of each shows the same queue.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct TransferChanged {
    pub id: TransferIdItem,
    pub state: TransferStateItem,
}

/// The finished transfers were cleared, told to every window: each lists the queue again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct TransfersCleared;

/// What to do with a file that already exists where it goes, asked once for the batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WhenExistsItem {
    Replace,
    Skip,
    Resume,
    /// Kept, and the new one saved beside it under a numbered name.
    Rename,
    /// Replaced only by a file changed after it.
    NewerOnly,
}

impl From<WhenExistsItem> for WhenExists {
    fn from(item: WhenExistsItem) -> Self {
        match item {
            WhenExistsItem::Replace => WhenExists::Replace,
            WhenExistsItem::Skip => WhenExists::Skip,
            WhenExistsItem::Resume => WhenExists::Resume,
            WhenExistsItem::Rename => WhenExists::Rename,
            WhenExistsItem::NewerOnly => WhenExists::NewerOnly,
        }
    }
}

/// Where an upload would go on the server, and whether something is there already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UploadPlaceItem {
    pub remote: String,
    pub exists: bool,
}

/// Where a download would go, and whether something is there already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DownloadPlaceItem {
    pub local: String,
    pub exists: bool,
}

/// Tells every window of every change of the queue, in order (SSH-55).
pub fn announce_to(sessions: &Sessions, app: AppHandle) {
    let transfers = sessions.core().transfers().clone();
    let mut events = transfers.subscribe();
    tauri::async_runtime::spawn(async move {
        while let Some(TransferEvent { id, state }) = events.recv().await {
            let _ = TransferChanged {
                id: TransferIdItem(id.0),
                state: state.into(),
            }
            .emit(&app);
        }
    });
}

fn sessions<'a>(state: &'a State<'_, Option<Sessions>>) -> CmdResult<&'a Sessions> {
    state.as_ref().ok_or(CommandError::NoPersonalFolder)
}

// The queue starts its transfers as tasks of the async runtime, so its commands run there (a
// sync command runs on the main thread, outside it).

/// Every transfer, oldest first.
#[command]
pub async fn transfers_list(state: State<'_, Option<Sessions>>) -> CmdResult<Vec<TransferItem>> {
    Ok(sessions(&state)?
        .core()
        .transfers()
        .list()
        .into_iter()
        .map(TransferItem::from)
        .collect())
}

#[command]
pub async fn transfer_cancel(
    id: TransferIdItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    sessions(&state)?
        .core()
        .transfers()
        .cancel(TransferId(id.0));
    Ok(())
}

#[command]
pub async fn transfer_pause(
    id: TransferIdItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    sessions(&state)?.core().transfers().pause(TransferId(id.0));
    Ok(())
}

/// Continues a paused transfer, or tries a failed one again from what is already there: a
/// failed one's server's files are opened again first, asking in this window what a new
/// connection asks (SSH-204).
#[command]
pub async fn transfer_resume(
    id: TransferIdItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let sessions = sessions(&state)?;
    let core = sessions.core();
    let key = core
        .transfers()
        .list()
        .into_iter()
        .find(|transfer| transfer.id == TransferId(id.0))
        .map(|transfer| transfer.connection.id.to_string())
        .unwrap_or_default();
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, key);
    core.resume_transfer(TransferId(id.0), interaction)
        .await
        .map_err(crate::files::failed)
}

/// The entries of the synchronisation `id` that were skipped, failed or did not keep their
/// time.
#[command]
pub async fn transfer_sync_problems(
    id: TransferIdItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<SyncProblemItem>> {
    Ok(sessions(&state)?
        .core()
        .transfers()
        .sync_problems(TransferId(id.0))
        .into_iter()
        .map(SyncProblemItem::from)
        .collect())
}

/// Forgets the finished transfers, in every window. Returns how many.
#[command]
pub async fn transfers_clear_finished(
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<u32> {
    let cleared = sessions(&state)?.core().transfers().clear_finished();
    let _ = TransfersCleared.emit(&app);
    Ok(u32::try_from(cleared).unwrap_or(u32::MAX))
}

/// The last part of a remote path, if it can be a file's name on this computer: valid UTF-8,
/// not `.` or `..`, and nothing a path or this system's file names would read otherwise.
pub(crate) fn local_name(remote: &RemotePath) -> Option<String> {
    let bytes = remote.as_bytes();
    let trimmed = bytes
        .iter()
        .rposition(|byte| *byte != b'/')
        .map(|end| &bytes[..=end])?;
    let last = match trimmed.iter().rposition(|byte| *byte == b'/') {
        Some(at) => &trimmed[at + 1..],
        None => trimmed,
    };
    let name = std::str::from_utf8(last).ok()?;
    let forbidden = |c: char| {
        c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
    };
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.chars().any(forbidden)
        || name.ends_with(' ')
        || name.ends_with('.')
        || is_reserved_on_windows(name)
    {
        return None;
    }
    Some(name.to_owned())
}

/// `CON`, `NUL`, `COM1`… with or without an extension: Windows opens a device for them.
fn is_reserved_on_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit())
}

fn download_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    app.path()
        .download_dir()
        .map_err(|error| CommandError::FilesFailed {
            reason: crate::reasons::ReasonItem::DownloadsUnknown {
                detail: error.to_string(),
            },
        })
}

fn place(folder: &Path, remote: &RemotePath) -> CmdResult<PathBuf> {
    let name = local_name(remote).ok_or_else(|| CommandError::FilesFailed {
        reason: crate::reasons::ReasonItem::NameNotLocal {
            path: remote.display().to_string(),
        },
    })?;
    Ok(folder.join(name))
}

/// The folder a download goes into: `folder`, the local pane's (SSH-54), or the Downloads
/// folder.
fn destination(folder: Option<String>, app: &AppHandle) -> CmdResult<PathBuf> {
    match folder {
        Some(folder) => Ok(PathBuf::from(folder)),
        None => download_dir(app),
    }
}

/// Where downloading `remote` into `folder` (the Downloads folder when `null`) would put it,
/// and whether something is there already: the page asks what to do then, once.
#[command]
pub async fn download_place(
    remote: String,
    folder: Option<String>,
    app: AppHandle,
) -> CmdResult<DownloadPlaceItem> {
    let local = place(
        &destination(folder, &app)?,
        &RemotePath::from(remote.as_str()),
    )?;
    Ok(DownloadPlaceItem {
        exists: local.symlink_metadata().is_ok(),
        local: local.to_string_lossy().into_owned(),
    })
}

/// Queues the download of `remote` (a file or a folder's tree), from explorer `handle`'s
/// server, into `folder` (the Downloads folder when `null`) under its own name.
#[command]
pub async fn transfer_download(
    handle: u32,
    remote: String,
    exists: WhenExistsItem,
    folder: Option<String>,
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<TransferIdItem> {
    let opened = crate::files::opened(handle)?;
    let remote = RemotePath::from(remote.as_str());
    let local = place(&destination(folder, &app)?, &remote)?;
    let id = sessions(&state)?.core().transfers().add(
        opened.key,
        opened.files,
        Job::Download { remote, local },
        exists.into(),
    );
    Ok(TransferIdItem(id.0))
}

/// Where uploading the local `local` into the server's folder `folder` puts it: the folder
/// and its own name, which must be text a server's path can hold.
fn remote_place(local: &Path, folder: &str) -> CmdResult<RemotePath> {
    let name = local
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty() && !name.contains('/'))
        .ok_or_else(|| CommandError::FilesFailed {
            reason: crate::reasons::ReasonItem::NameNotRemote {
                path: local.display().to_string(),
            },
        })?;
    let joined = if folder.ends_with('/') {
        format!("{folder}{name}")
    } else {
        format!("{folder}/{name}")
    };
    Ok(RemotePath::from(joined.as_str()))
}

/// Where uploading `local` into the server's `folder` would put it, and whether something is
/// there already: the page asks what to do then, once.
#[command]
pub async fn upload_place(
    handle: u32,
    local: String,
    folder: String,
) -> CmdResult<UploadPlaceItem> {
    let opened = crate::files::opened(handle)?;
    let remote = remote_place(Path::new(&local), &folder)?;
    let exists = match opened.files.lstat(&remote).await {
        Ok(_) => true,
        Err(FilesError::NoSuchFile { .. }) => false,
        Err(error) => return Err(crate::files::failed(error)),
    };
    Ok(UploadPlaceItem {
        remote: remote.display().to_string(),
        exists,
    })
}

/// Queues the upload of the local `local` (a file or a folder's tree) to explorer `handle`'s
/// server, into its folder `folder` under its own name (SSH-54).
#[command]
pub async fn transfer_upload(
    handle: u32,
    local: String,
    folder: String,
    exists: WhenExistsItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<TransferIdItem> {
    let opened = crate::files::opened(handle)?;
    let local = PathBuf::from(local);
    let remote = remote_place(&local, &folder)?;
    let id = sessions(&state)?.core().transfers().add(
        opened.key,
        opened.files,
        Job::Upload { local, remote },
        exists.into(),
    );
    Ok(TransferIdItem(id.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upload_goes_into_the_folder_under_its_own_name() {
        let local = std::env::temp_dir().join("notes.txt");
        let place = |folder: &str| remote_place(&local, folder).unwrap().display().to_string();
        assert_eq!(place("/srv/site"), "/srv/site/notes.txt");
        assert_eq!(place("/"), "/notes.txt");
        assert_eq!(place("/srv/site/"), "/srv/site/notes.txt");
        assert!(
            remote_place(Path::new("/"), "/srv").is_err(),
            "a root has no name to take"
        );
    }

    fn name(path: &[u8]) -> Option<String> {
        local_name(&RemotePath::new(path.to_vec()))
    }

    #[test]
    fn a_download_takes_the_last_part_of_the_remote_path() {
        assert_eq!(name(b"/var/log/syslog").as_deref(), Some("syslog"));
        assert_eq!(name(b"/srv/site/").as_deref(), Some("site"));
        assert_eq!(name(b"notes.txt").as_deref(), Some("notes.txt"));
    }

    #[test]
    fn a_remote_name_never_becomes_a_path_or_a_device_here() {
        for hostile in [
            &b"/"[..],
            b"/tmp/..",
            b"/tmp/.",
            b"/tmp/a\\..\\..\\evil",
            b"/tmp/C:evil",
            b"/tmp/na\xffme",
            b"/tmp/line\nbreak",
            b"/tmp/NUL",
            b"/tmp/com1.txt",
            b"/tmp/trailing.",
            b"/tmp/trailing ",
            b"/tmp/what?",
        ] {
            assert_eq!(
                name(hostile),
                None,
                "{:?}",
                String::from_utf8_lossy(hostile)
            );
        }
        assert_eq!(name(b"/tmp/console.log").as_deref(), Some("console.log"));
        assert_eq!(name(b"/tmp/COM10").as_deref(), Some("COM10"));
    }

    #[test]
    fn every_state_reaches_the_page_as_the_core_has_it() {
        let running = TransferStateItem::from(TransferState::Running {
            done: 5,
            total: Some(10),
            bytes_per_second: 2,
        });
        assert_eq!(
            serde_json::to_value(running).unwrap(),
            serde_json::json!({"kind": "running", "done": 5, "total": 10, "bytesPerSecond": 2})
        );
        let waiting = TransferStateItem::from(TransferState::Queued {
            waiting: Waiting::NoFreeSession {
                message: "full".into(),
            },
        });
        assert_eq!(
            serde_json::to_value(waiting).unwrap(),
            serde_json::json!({"kind": "queued", "waiting": {"kind": "noFreeSession", "message": "full"}})
        );
    }
}
