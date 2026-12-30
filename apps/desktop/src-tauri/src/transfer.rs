//! Moving personal servers between machines (SSH-74, ADR-023): the export and the import, as
//! the person asks for them in the app. The core seals, opens and checks everything, and reads
//! and writes the keychain; a passphrase arrives as `SecretText` and never comes back.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{ItemKind, personal_folder};
use spelaionssh_core::transfer::{
    ImportOutcome, PreviewState, TransferError, read_file, write_file,
};
use spelaionssh_desktop_macros::command;
use tauri::State;

use crate::error::{CmdResult, CommandError};
use crate::left::{ClearedItem, cleared_for};
use crate::prompts::SecretText;
use crate::sessions::{Sessions, core, load_config};

/// Which kind of personal file an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ItemKindItem {
    Server,
    Folder,
    Profile,
}

impl From<ItemKind> for ItemKindItem {
    fn from(kind: ItemKind) -> Self {
        match kind {
            ItemKind::Server => Self::Server,
            ItemKind::Folder => Self::Folder,
            ItemKind::Profile => Self::Profile,
        }
    }
}

impl From<ItemKindItem> for ItemKind {
    fn from(kind: ItemKindItem) -> Self {
        match kind {
            ItemKindItem::Server => Self::Server,
            ItemKindItem::Folder => Self::Folder,
            ItemKindItem::Profile => Self::Profile,
        }
    }
}

/// An item of a connections file, by kind and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ItemRef {
    pub kind: ItemKindItem,
    pub name: String,
}

/// What an export carried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportSummaryItem {
    pub servers: u32,
    pub folders: u32,
    pub profiles: u32,
    pub secrets: u32,
    pub without_keychain: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PreviewStateItem {
    New,
    Exists,
    Refused { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewItemView {
    pub item: ItemRef,
    pub state: PreviewStateItem,
    /// A server's host as its file writes it: where it would connect.
    pub host: Option<String>,
    /// The server forwards the person's SSH agent to that host.
    pub forwards_agent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImportOutcomeItem {
    Imported,
    Replaced,
    Skipped,
    Refused {
        reason: String,
    },
    Failed {
        reason: String,
        /// The entries where the keychain may still have a password of the file's.
        #[serde(rename = "passwordsLeft")]
        passwords_left: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportedItemView {
    pub item: ItemRef,
    pub outcome: ImportOutcomeItem,
    /// What an earlier server left at the path of a new one, removed before writing it.
    pub cleared: Vec<ClearedItem>,
    /// The keychain's entries that nothing uses now and may still be there.
    #[serde(rename = "passwordsLeft")]
    pub passwords_left: Vec<String>,
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn transfer_error(error: TransferError) -> CommandError {
    crate::reasons::transfer_not_done(crate::reasons::transfer(error))
}

fn reloaded(state: &State<'_, Option<Sessions>>) -> CmdResult<spelaionssh_core::Core> {
    let core = core(state)?;
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    core.reload(load_config(&personal));
    Ok(core)
}

/// Exports every personal server, with its folder files, profiles and keychain values, to the
/// file at `path`, sealed with `passphrase` (asked twice).
#[command]
pub async fn export_connections(
    path: String,
    passphrase: SecretText,
    confirm: SecretText,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ExportSummaryItem> {
    let core = reloaded(&state)?;
    let (sealed, summary) = core
        .export_personal(&[], &passphrase.into_secret(), &confirm.into_secret())
        .map_err(transfer_error)?;
    write_file(std::path::Path::new(path.trim()), &sealed).map_err(transfer_error)?;
    Ok(ExportSummaryItem {
        servers: count(summary.servers),
        folders: count(summary.folders),
        profiles: count(summary.profiles),
        secrets: count(summary.secrets),
        without_keychain: summary.without_keychain,
    })
}

/// What importing the file at `path` would do, item by item. Nothing is written.
#[command]
pub async fn preview_import(
    path: String,
    passphrase: SecretText,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<PreviewItemView>> {
    let core = reloaded(&state)?;
    let file = read_file(std::path::Path::new(path.trim())).map_err(transfer_error)?;
    let items = core
        .preview_import(&file, &passphrase.into_secret())
        .map_err(transfer_error)?;
    Ok(items
        .into_iter()
        .map(|item| PreviewItemView {
            item: ItemRef {
                kind: item.kind.into(),
                name: item.name,
            },
            state: match item.state {
                PreviewState::New => PreviewStateItem::New,
                PreviewState::Exists => PreviewStateItem::Exists,
                PreviewState::Refused(reason) => PreviewStateItem::Refused { reason },
            },
            host: item.host,
            forwards_agent: item.forwards_agent,
        })
        .collect())
}

/// Imports the file at `path`; the items in `replace` replace the ones of the same name here.
#[command]
pub async fn import_connections(
    path: String,
    passphrase: SecretText,
    replace: Vec<ItemRef>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<ImportedItemView>> {
    let core = reloaded(&state)?;
    let file = read_file(std::path::Path::new(path.trim())).map_err(transfer_error)?;
    let replace: Vec<(ItemKind, String)> = replace
        .into_iter()
        .map(|item| (item.kind.into(), item.name))
        .collect();
    let report = core
        .import_personal(&file, &passphrase.into_secret(), &replace)
        .map_err(transfer_error)?;
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    core.reload(load_config(&personal));
    Ok(report
        .into_iter()
        .map(|item| ImportedItemView {
            cleared: cleared_for(&item.name, item.cleared),
            passwords_left: item.passwords_left,
            item: ItemRef {
                kind: item.kind.into(),
                name: item.name,
            },
            outcome: match item.outcome {
                ImportOutcome::Imported => ImportOutcomeItem::Imported,
                ImportOutcome::Replaced => ImportOutcomeItem::Replaced,
                ImportOutcome::Skipped => ImportOutcomeItem::Skipped,
                ImportOutcome::Refused(reason) => ImportOutcomeItem::Refused { reason },
                ImportOutcome::Failed {
                    why,
                    passwords_left,
                } => ImportOutcomeItem::Failed {
                    reason: why,
                    passwords_left,
                },
            },
        })
        .collect())
}
