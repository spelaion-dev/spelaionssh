//! The snippets' commands (WORK-9, SSH-73): the person's library under `ssh/snippets/`, the
//! snippets of the trusted team folders (ADR-031), and a snippet previewed and sent to the
//! chosen sessions. The config crate reads and writes the files and decides which team snippets
//! may be used, and the core makes and sends each session's line; this only carries the
//! answers. A team snippet is sent by its key, never by a line the page gives: the core reads
//! the line the person reviewed.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    FolderRoot, SCHEMA_VERSION, SNIPPETS_DIR, ServerField, SnippetFile, SnippetFileError,
    SnippetImport, TeamSnippetError, TeamSnippetKey, ValueRefusal, personal_folder,
};
use spelaionssh_core::snippets::{RefusedValue, SnippetSendError};
use spelaionssh_core::{LineSent, Sending, SessionId};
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

/// A trusted team folder's snippet, as it was reviewed (ADR-031): no keys and no button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamSnippetItem {
    /// Its team folder's root, as connections' keys name it.
    pub folder: String,
    /// Its team folder's directory name.
    pub folder_name: String,
    /// Its path under the folder's `snippets/` without the extension.
    pub id: String,
    /// Its name, or its id when it has none.
    pub name: String,
    pub description: Option<String>,
    pub line: String,
}

/// The library, and the files of it that do not load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SnippetLibrary {
    pub snippets: Vec<SnippetItem>,
    /// The snippets of the trusted team folders that are as they were trusted, by folder and
    /// id. One that is new or changed is in its folder's review, not here.
    pub team: Vec<TeamSnippetItem>,
    /// The person's files and the open team folders' that do not load.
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

/// Which snippet to preview or send: the person's own line, or a team folder's snippet by its
/// key, whose line the core reads itself.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SnippetSourceItem {
    Own { line: String },
    Team { folder: String, id: String },
}

/// Why a team folder's snippet may not be used now (ADR-031).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TeamSnippetRefusalItem {
    /// It is not there any more.
    NotFound,
    Unreachable {
        folder: String,
    },
    Untrusted {
        folder: String,
    },
    /// It changed since it was trusted: the folder's review shows how.
    NeedsReview {
        folder: String,
    },
    DoesNotLoad {
        problem: FileProblemItem,
    },
}

impl From<TeamSnippetError> for TeamSnippetRefusalItem {
    fn from(error: TeamSnippetError) -> Self {
        let folder = |root: &FolderRoot| crate::connections::root_text(root);
        match error {
            TeamSnippetError::NotFound { .. } => Self::NotFound,
            TeamSnippetError::Unreachable { folder: root } => Self::Unreachable {
                folder: folder(&root),
            },
            TeamSnippetError::Untrusted { folder: root } => Self::Untrusted {
                folder: folder(&root),
            },
            TeamSnippetError::NeedsReview { key, .. } => Self::NeedsReview {
                folder: folder(&key.folder),
            },
            TeamSnippetError::DoesNotLoad(problem) => Self::DoesNotLoad {
                problem: FileProblemItem::from(&*problem),
            },
        }
    }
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
    LeadingAt,
    /// `.` or `..`: a folder itself or its parent in a path.
    OnlyDots,
    /// It holds a character that is not an ASCII letter or digit nor one of `. _ - : @`: the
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
            ValueRefusal::LeadingAt => ValueRefusalItem::LeadingAt,
            ValueRefusal::OnlyDots => ValueRefusalItem::OnlyDots,
            ValueRefusal::Character(c) => ValueRefusalItem::Character {
                code_point: u32::from(c),
            },
        }
    }
}

/// The line one chosen session would get.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SnippetLineItem {
    pub session: SessionIdItem,
    pub name: String,
    pub line: String,
    /// It is not connected: it would be skipped.
    pub connected: bool,
}

/// A chosen session whose server's value cannot go into a line.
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
    Invalid {
        problem: crate::invalid::SnippetProblemItem,
    },
    /// A value of this session's server would put a control character in the line.
    ControlCharacter { session: String },
    /// This session's server has no value the line uses (a local shell has no host).
    NoValue {
        session: String,
        field: ServerFieldItem,
    },
    /// A chosen session is not there any more.
    NoSession { session: SessionIdItem },
    /// Values someone else wrote cannot go into a line (SSH-245): every such session.
    Refused { refused: Vec<RefusedValueItem> },
    /// A team folder's snippet that may not be used now (ADR-031).
    Team { reason: TeamSnippetRefusalItem },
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
    /// As the command bar's line: sent, or the names of the sessions that ask first.
    Line {
        outcome: LineOutcome,
    },
    Refused {
        refusal: SnippetRefusal,
    },
}

impl From<RefusedValue> for RefusedValueItem {
    fn from(one: RefusedValue) -> Self {
        RefusedValueItem {
            session: SessionIdItem(one.session.0),
            name: one.name,
            field: one.field.into(),
            reason: one.reason.into(),
        }
    }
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
        SnippetSendError::Invalid(problem) => Ok(SnippetRefusal::Invalid {
            problem: problem.into(),
        }),
        SnippetSendError::ControlCharacter { session } => {
            Ok(SnippetRefusal::ControlCharacter { session })
        }
        SnippetSendError::NoValue { session, field } => Ok(SnippetRefusal::NoValue {
            session,
            field: field.into(),
        }),
        SnippetSendError::NoSession(session) => Ok(SnippetRefusal::NoSession {
            session: SessionIdItem(session),
        }),
        SnippetSendError::Refused { refused } => Ok(SnippetRefusal::Refused {
            refused: refused.into_iter().map(RefusedValueItem::from).collect(),
        }),
        SnippetSendError::MustAsk { names } => Err(names),
        SnippetSendError::Team(error) => Ok(SnippetRefusal::Team {
            reason: error.into(),
        }),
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

/// The person's snippets, sorted by id, the trusted team folders' that are as they were
/// trusted, and the files that do not load.
#[command]
pub async fn list_snippets() -> CmdResult<SnippetLibrary> {
    let personal = personal()?;
    let (snippets, mut problems) = spelaionssh_config::load_snippets(&personal);
    let (team, team_problems) = crate::connections::load()?.team_snippets();
    problems.extend(team_problems);
    Ok(SnippetLibrary {
        team: team
            .into_iter()
            .map(|snippet| TeamSnippetItem {
                folder: crate::connections::root_text(&snippet.key.folder),
                folder_name: snippet.key.folder.as_path().file_name().map_or_else(
                    || crate::connections::root_text(&snippet.key.folder),
                    |name| name.to_string_lossy().into_owned(),
                ),
                id: snippet.key.id,
                name: snippet.name,
                description: snippet.description,
                line: snippet.line,
            })
            .collect(),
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

/// A team snippet's key, as the page names it.
fn team_key(folder: String, id: String) -> TeamSnippetKey {
    TeamSnippetKey {
        folder: FolderRoot::new(folder),
        id,
    }
}

/// The core, with the files read again first for a team snippet: its folder's trust and the
/// snippet are checked as they are now.
fn core_for(
    source: &SnippetSourceItem,
    state: &State<'_, Option<Sessions>>,
) -> CmdResult<spelaionssh_core::Core> {
    match source {
        SnippetSourceItem::Own { .. } => core(state),
        SnippetSourceItem::Team { .. } => state
            .as_ref()
            .ok_or(CommandError::NoPersonalFolder)?
            .reloaded_core(),
    }
}

/// The line each of `sessions` would get from the snippet `source`. Nothing is sent.
#[command]
pub async fn preview_snippet(
    sessions: Vec<SessionIdItem>,
    source: SnippetSourceItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SnippetPreview> {
    let core = core_for(&source, &state)?;
    let sessions = sessions_of(&sessions);
    let previewed = match source {
        SnippetSourceItem::Own { line } => core.preview_snippet(&sessions, &line),
        SnippetSourceItem::Team { folder, id } => {
            core.preview_team_snippet(&sessions, &team_key(folder, id))
        }
    };
    Ok(match previewed {
        Ok(lines) => SnippetPreview::Lines {
            lines: lines
                .into_iter()
                .map(|one| SnippetLineItem {
                    session: SessionIdItem(one.session.0),
                    name: one.name,
                    line: one.line,
                    connected: one.connected,
                })
                .collect(),
        },
        Err(error) => match refusal(error) {
            Ok(refusal) => SnippetPreview::Refused { refusal },
            // A preview asks no one: only sending does.
            Err(_) => SnippetPreview::Lines { lines: Vec::new() },
        },
    })
}

/// Sends the snippet `source` to `sessions`, each with its own values, as the command bar sends
/// (never to their input groups). `agreed`: the person was asked, naming every session whose
/// connection asks first, and said yes.
#[command]
pub async fn send_snippet(
    sessions: Vec<SessionIdItem>,
    source: SnippetSourceItem,
    agreed: bool,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SnippetOutcome> {
    let sending = if agreed {
        Sending::PersonAgreed
    } else {
        Sending::NotAsked
    };
    let core = core_for(&source, &state)?;
    let sessions = sessions_of(&sessions);
    let sent = match source {
        SnippetSourceItem::Own { line } => core.send_snippet(&sessions, &line, sending),
        SnippetSourceItem::Team { folder, id } => {
            core.send_team_snippet(&sessions, &team_key(folder, id), sending)
        }
    };
    Ok(match sent {
        Ok(LineSent {
            sent,
            not_connected,
        }) => SnippetOutcome::Line {
            outcome: LineOutcome::Sent {
                sent: items(sent),
                not_connected: items(not_connected),
            },
        },
        Err(error) => match refusal(error) {
            Ok(refusal) => SnippetOutcome::Refused { refusal },
            Err(names) => SnippetOutcome::Line {
                outcome: LineOutcome::MustAsk { names },
            },
        },
    })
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
