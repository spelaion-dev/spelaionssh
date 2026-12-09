//! Editing a server's file in the person's own editor (SSH-56, FILE-5): the core downloads it to
//! a private folder, watches it and uploads each save (`Core::edits`); this module opens the
//! local copy in the editor the person's settings name, else the system's editor for that kind
//! of file (SSH-170), tells every window of each
//! change, and closes an explorer's edits with it. The file's contents never pass through the
//! page.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::edits::{EditEvent, EditId, EditState, Resolution};
use spelaionssh_core::files::RemotePath;
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::error::{CmdResult, CommandError};
use crate::sessions::Sessions;

/// An edit's id on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct EditIdItem(#[specta(type = u32)] pub u64);

/// An edit's lifecycle, as the core has it (`EditState`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EditStateItem {
    Downloading,
    Watching { uploads: u32 },
    Uploading { uploads: u32 },
    Conflict { uploads: u32 },
    Failed { uploads: u32, message: String },
    Closed,
}

impl From<EditState> for EditStateItem {
    fn from(state: EditState) -> Self {
        match state {
            EditState::Downloading => Self::Downloading,
            EditState::Watching { uploads } => Self::Watching { uploads },
            EditState::Uploading { uploads } => Self::Uploading { uploads },
            EditState::Conflict { uploads } => Self::Conflict { uploads },
            EditState::Failed { uploads, message } => Self::Failed { uploads, message },
            EditState::Closed => Self::Closed,
        }
    }
}

/// An edit opened: its id, and its local copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct EditItem {
    pub id: EditIdItem,
    pub local: String,
}

/// An edit changed, told to every window.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct EditChanged {
    pub id: EditIdItem,
    pub state: EditStateItem,
}

/// The window's answer to a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ResolutionItem {
    Overwrite,
    TakeServers,
}

/// Tells every window of every change of the edits, in order.
pub fn announce_to(sessions: &Sessions, app: AppHandle) {
    let mut events = sessions.core().edits().subscribe();
    tauri::async_runtime::spawn(async move {
        while let Some(EditEvent { id, state }) = events.recv().await {
            let _ = EditChanged {
                id: EditIdItem(id.0),
                state: state.into(),
            }
            .emit(&app);
        }
    });
}

fn sessions<'a>(state: &'a State<'_, Option<Sessions>>) -> CmdResult<&'a Sessions> {
    state.as_ref().ok_or(CommandError::NoPersonalFolder)
}

/// "Edit": downloads `remote`, a regular file of explorer `handle`'s server, to a private
/// folder, watches it, and opens it in the settings' editor, else the system's editor for its
/// kind of file. Closing the explorer closes the edit and deletes the copy.
#[command]
pub async fn edit_open(
    handle: u32,
    remote: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<EditItem> {
    let opened = crate::files::opened(handle)?;
    let edits = sessions(&state)?.core().edits().clone();
    let (id, local) = edits
        .open(
            u64::from(handle),
            opened.key,
            opened.files,
            RemotePath::from(remote.as_str()),
        )
        .await
        .map_err(crate::files::failed)?;
    // The editor the person's own settings name, else the system's for the file's kind: the
    // path as one argument either way, never a shell line (SSH-170).
    let settings = crate::settings::current();
    let opened = match settings.files.editor_program() {
        Some(program) => spelaionssh_core::edits::open_in_program(program, &local)
            .map_err(crate::reasons::editor),
        None => open::that_detached(&local).map_err(|error| crate::reasons::io(&local, &error)),
    };
    if let Err(reason) = opened {
        edits.close(id);
        return Err(CommandError::NotOpened { reason });
    }
    Ok(EditItem {
        id: EditIdItem(id.0),
        local: local.display().to_string(),
    })
}

/// The answer to a conflict: upload the local copy over the server's, or take the server's.
#[command]
pub async fn edit_resolve(
    id: EditIdItem,
    resolution: ResolutionItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let edits = sessions(&state)?.core().edits().clone();
    edits
        .resolve(
            EditId(id.0),
            match resolution {
                ResolutionItem::Overwrite => Resolution::Overwrite,
                ResolutionItem::TakeServers => Resolution::TakeServers,
            },
        )
        .await;
    Ok(())
}

/// "Stop editing": stops watching, and deletes the local copy.
#[command]
pub async fn edit_close(id: EditIdItem, state: State<'_, Option<Sessions>>) -> CmdResult<()> {
    sessions(&state)?.core().edits().close(EditId(id.0));
    Ok(())
}
