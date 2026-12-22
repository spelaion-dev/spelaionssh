//! The explorer's local pane (SSH-54, FILE-3): this machine's folders, listed by the core in the
//! explorer's own shape, so the page sorts and draws them as a server's. Nothing of a file's
//! contents is read.

use std::path::Path;

use spelaionssh_core::local_files::{LocalEntry, LocalKind, list_local, local_parent};
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::error::{CmdResult, CommandError};
use crate::files::{EntryItem, EntryKindItem};

impl From<LocalEntry> for EntryItem {
    fn from(entry: LocalEntry) -> Self {
        EntryItem {
            name: entry.name,
            readable: entry.readable,
            kind: match entry.kind {
                LocalKind::File => EntryKindItem::File,
                LocalKind::Folder => EntryKindItem::Folder,
                LocalKind::Link => EntryKindItem::Link,
                LocalKind::Other => EntryKindItem::Other,
            },
            size: entry.size,
            modified: entry
                .modified
                .and_then(|seconds| u32::try_from(seconds).ok()),
            permissions: None,
            owner: None,
            group: None,
        }
    }
}

/// The folder the local pane starts in: the person's home.
#[command]
pub async fn local_home(app: AppHandle) -> CmdResult<String> {
    app.path()
        .home_dir()
        .map(|home| home.to_string_lossy().into_owned())
        .map_err(|error| CommandError::FilesFailed {
            reason: crate::reasons::ReasonItem::HomeUnknown {
                detail: error.to_string(),
            },
        })
}

/// Every entry of the local folder `path`.
#[command]
pub async fn local_list(path: String) -> CmdResult<Vec<EntryItem>> {
    tauri::async_runtime::spawn_blocking(move || list_local(Path::new(&path)))
        .await
        .map_err(|error| CommandError::FilesFailed {
            reason: crate::reasons::ReasonItem::System {
                detail: error.to_string(),
            },
        })?
        .map(|entries| entries.into_iter().map(EntryItem::from).collect())
        .map_err(|error| crate::reasons::files_failed(crate::reasons::local_files(error)))
}

/// "Upload files…" and "Upload a folder…" (SSH-357): the system's dialog to choose what to
/// upload, some files or, with `folder`, one folder, as a dialog chooses one or the other. Empty
/// when the person closed it. What was chosen is uploaded as what is dropped is: the page asks
/// first about what is there already.
#[command]
pub async fn browse_to_upload(folder: bool, window: WebviewWindow) -> CmdResult<Vec<String>> {
    use tauri_plugin_dialog::DialogExt;
    let dialog = window.dialog().file().set_parent(&window);
    let chosen = tauri::async_runtime::spawn_blocking(move || {
        if folder {
            dialog.blocking_pick_folder().map(|chosen| vec![chosen])
        } else {
            dialog.blocking_pick_files()
        }
    })
    .await
    .map_err(|error| CommandError::FilesFailed {
        reason: crate::reasons::ReasonItem::System {
            detail: error.to_string(),
        },
    })?;
    Ok(chosen
        .unwrap_or_default()
        .into_iter()
        .filter_map(|file| file.into_path().ok())
        .map(|path| path.to_string_lossy().into_owned())
        .collect())
}

/// The local folder `name` inside `folder`, and the folder above `path`: joined and split by
/// this system's rules, which the page does not know.
#[command]
pub async fn local_join(folder: String, name: String) -> CmdResult<String> {
    Ok(Path::new(&folder).join(name).to_string_lossy().into_owned())
}

#[command]
pub async fn local_up(path: String) -> CmdResult<String> {
    Ok(local_parent(Path::new(&path))
        .to_string_lossy()
        .into_owned())
}
