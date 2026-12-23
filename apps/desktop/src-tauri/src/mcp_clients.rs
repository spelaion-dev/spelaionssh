//! Setting an AI client up from the MCP agents page (SSH-300): the clients' states, the change to
//! one's file, and writing it once the person has seen it. These commands only translate: the
//! configuration finds the files, works the change out, hides every value that is not ours and
//! refuses to write anything but what was shown (`spelaionssh_config`'s `mcp_clients.rs`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    AiClient, ChangeLine, ClientHomes, ClientState, ClientSystem, ServerCommand,
    claude_code_command, client_change, client_state, lasting_program, manual_configuration,
    set_up_client,
};
use spelaionssh_desktop_macros::command;

use crate::error::{CmdResult, CommandError};
use crate::reasons::{self, ReasonItem, path_text};

/// An AI client the app can set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AiClientItem {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
}

impl From<AiClient> for AiClientItem {
    fn from(client: AiClient) -> Self {
        match client {
            AiClient::ClaudeCode => Self::ClaudeCode,
            AiClient::ClaudeDesktop => Self::ClaudeDesktop,
            AiClient::Codex => Self::Codex,
        }
    }
}

impl From<AiClientItem> for AiClient {
    fn from(client: AiClientItem) -> Self {
        match client {
            AiClientItem::ClaudeCode => Self::ClaudeCode,
            AiClientItem::ClaudeDesktop => Self::ClaudeDesktop,
            AiClientItem::Codex => Self::Codex,
        }
    }
}

/// Whether a client starts our server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum McpClientStateItem {
    /// Its file does not exist yet.
    NoFile,
    /// Its file has no entry of ours.
    NotSetUp,
    SetUp,
    /// Our entry runs another command: the app was moved, or the person wrote it.
    OtherCommand,
    /// Its file is left alone: why.
    Unreadable {
        reason: ReasonItem,
    },
}

/// A client, as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpClientItem {
    pub client: AiClientItem,
    /// Its configuration file on this computer.
    pub file: String,
    pub state: McpClientStateItem,
    /// The configuration to add to its file by hand.
    pub manual: String,
    /// The command line that does the same, for a client that has one.
    pub add_command: Option<String>,
}

/// Every client, and the program they run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpClientsItem {
    /// This app's own path; `null` when it runs from a copy that will not be there later, and
    /// then no client can be set up.
    pub program: Option<String>,
    pub clients: Vec<McpClientItem>,
}

/// One line of a change to a client's file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum McpChangeLineItem {
    Same {
        text: String,
    },
    Added {
        text: String,
    },
    Removed {
        text: String,
    },
    /// Unchanged lines left out.
    Gap,
}

impl From<ChangeLine> for McpChangeLineItem {
    fn from(line: ChangeLine) -> Self {
        match line {
            ChangeLine::Same(text) => Self::Same { text },
            ChangeLine::Added(text) => Self::Added { text },
            ChangeLine::Removed(text) => Self::Removed { text },
            ChangeLine::Gap => Self::Gap,
        }
    }
}

/// The change that sets a client up, to show before writing it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpClientChangeItem {
    pub client: AiClientItem,
    pub file: String,
    /// The file does not exist yet.
    pub creates: bool,
    pub lines: Vec<McpChangeLineItem>,
    /// Given back to write this change and no other.
    pub fingerprint: String,
}

/// This app's path as an AI client can start it.
fn program() -> Option<String> {
    let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
    lasting_program(
        &std::env::current_exe().ok()?,
        variable("APPIMAGE").as_deref(),
        variable("APPDIR").as_deref(),
    )
}

fn homes() -> CmdResult<ClientHomes> {
    ClientHomes::of_the_person().ok_or_else(|| reasons::unreadable(ReasonItem::HomeFolderNotFound))
}

fn command_to_write() -> CmdResult<ServerCommand> {
    program()
        .map(ServerCommand::new)
        .ok_or_else(|| reasons::not_saved(ReasonItem::ProgramWillNotLast))
}

/// Every AI client: its file, whether it starts our server, and its configuration to copy.
#[command]
pub async fn mcp_clients() -> CmdResult<McpClientsItem> {
    let homes = homes()?;
    let program = program();
    // With no path to give, the bare name of the command line, for one installed on the PATH.
    let command = ServerCommand::new(program.as_deref().unwrap_or("spelaionssh"));
    let clients = AiClient::ALL
        .into_iter()
        .map(|client| McpClientItem {
            client: client.into(),
            file: path_text(&homes.file_of(client)),
            state: match client_state(client, &homes, &command) {
                ClientState::NoFile => McpClientStateItem::NoFile,
                ClientState::NotSetUp => McpClientStateItem::NotSetUp,
                ClientState::SetUp => McpClientStateItem::SetUp,
                ClientState::OtherCommand => McpClientStateItem::OtherCommand,
                ClientState::Unreadable(error) => McpClientStateItem::Unreadable {
                    reason: reasons::client_file(error),
                },
            },
            manual: manual_configuration(client, &command),
            add_command: match client {
                AiClient::ClaudeCode => {
                    Some(claude_code_command(&command, ClientSystem::current()))
                }
                AiClient::ClaudeDesktop | AiClient::Codex => None,
            },
        })
        .collect();
    Ok(McpClientsItem { program, clients })
}

/// The change that sets `client` up. Nothing is written.
#[command]
pub async fn mcp_client_change(client: AiClientItem) -> CmdResult<McpClientChangeItem> {
    let change = client_change(client.into(), &homes()?, &command_to_write()?)
        .map_err(|error| reasons::unreadable(reasons::client_file(error)))?;
    Ok(McpClientChangeItem {
        client: change.client.into(),
        file: path_text(&change.file),
        creates: change.creates,
        lines: change.lines.into_iter().map(Into::into).collect(),
        fingerprint: change.fingerprint,
    })
}

/// Writes the change the person was shown and no other (the configuration checks its
/// `fingerprint`). Returns the copy kept of the file as it was, if there was one.
#[command]
pub async fn set_up_mcp_client(
    client: AiClientItem,
    fingerprint: String,
) -> CmdResult<Option<String>> {
    set_up_client(client.into(), &homes()?, &command_to_write()?, &fingerprint)
        .map(|copy| copy.as_deref().map(path_text))
        .map_err(|error| -> CommandError { reasons::not_saved(reasons::client_file(error)) })
}
