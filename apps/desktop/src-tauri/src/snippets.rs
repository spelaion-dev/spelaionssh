//! The snippets' commands (WORK-9, SSH-73): the person's library under `ssh/snippets/`, and a
//! snippet previewed and sent to the chosen sessions. The config crate reads and writes the
//! files and the core makes and sends each session's line; this only carries the answers.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    SCHEMA_VERSION, SNIPPETS_DIR, ServerField, SnippetFile, SnippetFileError, SnippetImport,
    ValueRefusal, personal_folder,
};
use spelaionssh_core::snippets::{SnippetFor, SnippetSendError, SnippetSent};
use spelaionssh_core::{Sending, SessionId};
use spelaionssh_desktop_macros::command;
use tauri::State;

use crate::command_bar::LineOutcome;
use crate::error::{CmdResult, CommandError};
use crate::problems::FileProblemItem;
use crate::sessions::{SessionIdItem, Sessions, core};

/// A snippet of the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SnippetItem {
    /// Its path under `ssh/snippets/` without the extension.
    pub id: String,
    /// Its name, or its id when it has none.
    pub name: String,
    pub description: Option<String>,
    pub line: String,
    /// Its shortcut, as the app's are written (`Ctrl+Alt+U`).
    pub keys: Option<String>,
    /// Pinned as a button above the terminal.
    pub button: bool,
}

/// The library, and the files of it that do not load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SnippetLibrary {
    pub snippets: Vec<SnippetItem>,
    pub problems: Vec<FileProblemItem>,
    /// Where the files are, for the page to say.
    pub folder: String,
}

/// A snippet as the page saves it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SnippetDraft {
    pub name: String,
    pub description: String,
    pub line: String,
    /// `""` for none.
    pub keys: String,
    pub button: bool,
}

/// A value of a session's server that a snippet uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ServerFieldItem {
    Name,
    Host,
    Port,
    User,
    Tags,
}

impl From<ServerField> for ServerFieldItem {
    fn from(field: ServerField) -> Self {
        match field {
            ServerField::Name => ServerFieldItem::Name,
            ServerField::Host => ServerFieldItem::Host,
            ServerField::Port => ServerFieldItem::Port,
            ServerField::User => ServerFieldItem::User,
            ServerField::Tags => ServerFieldItem::Tags,
        }
    }
}

/// Why a value someone else wrote (a team folder's server's, a container's name) cannot go into
/// a line (SSH-238).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ValueRefusalItem {
    Empty,
    /// It would be read as an option.
    LeadingDash,
    /// It holds a character that is not an ASCII letter or digit nor one of `. _ - : @ /`: the
    /// first one, by its code point.
    Character {
        code_point: u32,
    },
}

impl From<ValueRefusal> for ValueRefusalItem {
    fn from(reason: ValueRefusal) -> Self {
        match reason {
            ValueRefusal::Empty => ValueRefusalItem::Empty,
            ValueRefusal::LeadingDash => ValueRefusalItem::LeadingDash,
            ValueRefusal::Character(c) => ValueRefusalItem::Character {
                code_point: u32::from(c),
            },
        }
    }
}

/// What one chosen session would get.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SnippetGetsItem {
    Line {
        line: String,
    },
    /// Nothing: this value of its server cannot go into a line.
    Refused {
        field: ServerFieldItem,
        reason: ValueRefusalItem,
    },
}

/// The line one chosen session would get.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SnippetLineItem {
    pub session: SessionIdItem,
    pub name: String,
    pub gets: SnippetGetsItem,
    /// It is not connected: it would be skipped.
    pub connected: bool,
}

/// A chosen session that got no line: a value of its server cannot go into one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RefusedValueItem {
    pub session: SessionIdItem,
    pub name: String,
    pub field: ServerFieldItem,
    pub reason: ValueRefusalItem,
}

/// Why a snippet goes to none of the chosen sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SnippetRefusal {
    /// The line is not a snippet's: why.
    Invalid { detail: String },
    /// This session's server has no value the line uses (a local shell has no host).
    NoValue {
        session: String,
        field: ServerFieldItem,
    },
    /// A chosen session is not there any more.
    NoSession { session: SessionIdItem },
}

/// The lines a snippet would send, or why it cannot be sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SnippetPreview {
    Lines { lines: Vec<SnippetLineItem> },
    Refused { refusal: SnippetRefusal },
}

/// What became of a snippet sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SnippetOutcome {
    /// As the command bar's line: sent, or the names of the sessions that ask first; and the
    /// chosen sessions that get no line (SSH-238), sent or not.
    Line {
        outcome: LineOutcome,
        refused: Vec<RefusedValueItem>,
    },
    Refused {
        refusal: SnippetRefusal,
    },
}

fn sessions_of(sessions: &[SessionIdItem]) -> Vec<SessionId> {
    sessions
        .iter()
        .map(|session| SessionId(session.0))
        .collect()
}

fn items(sessions: Vec<SessionId>) -> Vec<SessionIdItem> {
    sessions
        .into_iter()
        .map(|session| SessionIdItem(session.0))
        .collect()
}

fn refusal(error: SnippetSendError) -> Result<SnippetRefusal, Vec<String>> {
    match error {
        SnippetSendError::Invalid(detail) => Ok(SnippetRefusal::Invalid { detail }),
        SnippetSendError::NoValue { session, field } => Ok(SnippetRefusal::NoValue {
            session,
            field: field.into(),
        }),
        SnippetSendError::NoSession(session) => Ok(SnippetRefusal::NoSession {
            session: SessionIdItem(session),
        }),
        SnippetSendError::MustAsk { names } => Err(names),
    }
}

fn personal() -> CmdResult<std::path::PathBuf> {
    personal_folder().ok_or(CommandError::NoPersonalFolder)
}

fn file_error(
    error: SnippetFileError,
    wrap: fn(crate::reasons::ReasonItem) -> CommandError,
) -> CommandError {
    match error {
        SnippetFileError::NotFound(_) => CommandError::NotFound,
        other => wrap(crate::reasons::snippet_file(other)),
    }
}

/// The person's snippets, sorted by id, and the files that do not load.
#[command]
pub async fn list_snippets() -> CmdResult<SnippetLibrary> {
    let personal = personal()?;
    let (snippets, problems) = spelaionssh_config::load_snippets(&personal);
    Ok(SnippetLibrary {
        snippets: snippets
            .into_iter()
            .map(|snippet| SnippetItem {
                id: snippet.id,
                name: snippet.name,
                description: snippet.description,
                line: snippet.line,
                keys: snippet.keys,
                button: snippet.button,
            })
            .collect(),
        problems: problems.iter().map(FileProblemItem::from).collect(),
        folder: personal.join(SNIPPETS_DIR).display().to_string(),
    })
}

/// Saves `draft` as the snippet `id`, or as a new one when `id` is `None`; returns its id.
#[command]
pub async fn save_snippet(id: Option<String>, draft: SnippetDraft) -> CmdResult<String> {
    let some = |text: String| {
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };
    let snippet = SnippetFile {
        schema_version: SCHEMA_VERSION,
        name: some(draft.name),
        description: some(draft.description),
        line: draft.line,
        keys: some(draft.keys),
        button: draft.button.then_some(true),
    };
    spelaionssh_config::save_snippet(&personal()?, id.as_deref(), &snippet)
        .map_err(|error| file_error(error, crate::reasons::not_saved))
}

/// Deletes the snippet `id`'s file.
#[command]
pub async fn delete_snippet(id: String) -> CmdResult<()> {
    spelaionssh_config::delete_snippet(&personal()?, &id)
        .map_err(|error| file_error(error, crate::reasons::not_deleted))
}

/// The line each of `sessions` would get from `line`. Nothing is sent.
#[command]
pub async fn preview_snippet(
    sessions: Vec<SessionIdItem>,
    line: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SnippetPreview> {
    Ok(
        match core(&state)?.preview_snippet(&sessions_of(&sessions), &line) {
            Ok(lines) => SnippetPreview::Lines {
                lines: lines
                    .into_iter()
                    .map(|one| SnippetLineItem {
                        session: SessionIdItem(one.session.0),
                        name: one.name,
                        gets: match one.line {
                            SnippetFor::Line(line) => SnippetGetsItem::Line { line },
                            SnippetFor::Refused { field, reason } => SnippetGetsItem::Refused {
                                field: field.into(),
                                reason: reason.into(),
                            },
                        },
                        connected: one.connected,
                    })
                    .collect(),
            },
            Err(error) => match refusal(error) {
                Ok(refusal) => SnippetPreview::Refused { refusal },
                // A preview asks no one: only sending does.
                Err(_) => SnippetPreview::Lines { lines: Vec::new() },
            },
        },
    )
}

/// Sends `line` to `sessions`, each with its own values, as the command bar sends (never to
/// their input groups). `agreed`: the person was asked, naming every session whose connection
/// asks first, and said yes.
#[command]
pub async fn send_snippet(
    sessions: Vec<SessionIdItem>,
    line: String,
    agreed: bool,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SnippetOutcome> {
    let sending = if agreed {
        Sending::PersonAgreed
    } else {
        Sending::NotAsked
    };
    Ok(
        match core(&state)?.send_snippet(&sessions_of(&sessions), &line, sending) {
            Ok(SnippetSent {
                sent,
                not_connected,
                refused,
            }) => SnippetOutcome::Line {
                outcome: LineOutcome::Sent {
                    sent: items(sent),
                    not_connected: items(not_connected),
                },
                refused: refused
                    .into_iter()
                    .map(|one| RefusedValueItem {
                        session: SessionIdItem(one.session.0),
                        name: one.name,
                        field: one.field.into(),
                        reason: one.reason.into(),
                    })
                    .collect(),
            },
            Err(error) => match refusal(error) {
                Ok(refusal) => SnippetOutcome::Refused { refusal },
                Err(names) => SnippetOutcome::Line {
                    outcome: LineOutcome::MustAsk { names },
                    refused: Vec::new(),
                },
            },
        },
    )
}

/// What became of one snippet of an import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SnippetImportItem {
    Imported {
        id: String,
    },
    /// One of that id is here: left as it is.
    Exists {
        id: String,
    },
    Refused {
        id: String,
        reason: String,
    },
}

/// Writes every snippet to the file at `path`; returns how many.
#[command]
pub async fn export_snippets(path: String) -> CmdResult<u32> {
    let (snippets, _) = spelaionssh_config::load_snippets(&personal()?);
    let text = spelaionssh_config::export_snippets(&snippets)
        .map_err(|error| crate::reasons::transfer_not_done(crate::reasons::snippet_file(error)))?;
    let path = std::path::Path::new(path.trim());
    std::fs::write(path, text)
        .map_err(|error| crate::reasons::transfer_not_done(crate::reasons::io(path, &error)))?;
    Ok(u32::try_from(snippets.len()).unwrap_or(u32::MAX))
}

/// Imports the snippets of the file at `path` whose ids are free.
#[command]
pub async fn import_snippets(path: String) -> CmdResult<Vec<SnippetImportItem>> {
    let path = std::path::Path::new(path.trim());
    let text = std::fs::read_to_string(path)
        .map_err(|error| crate::reasons::transfer_not_done(crate::reasons::io(path, &error)))?;
    let report = spelaionssh_config::import_snippets(&personal()?, path, &text)
        .map_err(|error| crate::reasons::transfer_not_done(crate::reasons::snippet_file(error)))?;
    Ok(report
        .into_iter()
        .map(|(id, outcome)| match outcome {
            SnippetImport::Imported => SnippetImportItem::Imported { id },
            SnippetImport::Exists => SnippetImportItem::Exists { id },
            SnippetImport::Refused(reason) => SnippetImportItem::Refused { id, reason },
        })
        .collect())
}

/// The members of the input group `session` is in, in the order they joined; none when it is
/// in no group. Read only: a snippet's dialog offers them as one destination.
#[command]
pub async fn input_group_of(
    session: SessionIdItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<SessionIdItem>> {
    let session = SessionId(session.0);
    Ok(core(&state)?
        .groups()
        .into_iter()
        .find(|group| group.members.contains(&session))
        .map(|group| items(group.members))
        .unwrap_or_default())
}
