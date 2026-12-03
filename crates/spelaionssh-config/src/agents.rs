//! Agent access (ADR-011, ADR-017, MCP-2): the person's own `ssh/agents.toml`, the only place
//! it is written. A server's file has no field for it, so a team folder has nowhere to turn it
//! on; an `agents.toml` inside a repository is never read here (`spelaionssh check` refuses
//! it). Everything is off for a server that is not in the person's file, and for every server
//! while that file does not load.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::model::SCHEMA_VERSION;
use crate::problem::{FileProblem, ProblemKind};
use crate::{AgentAccess, ConnectionId, ConnectionKey, FolderRoot};

/// The file of agent access, under the personal folder.
pub const AGENTS_FILE: &str = "ssh/agents.toml";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentsFile {
    schema_version: u32,
    #[serde(default)]
    access: Vec<AccessEntry>,
}

/// One server and what agents may do on it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessEntry {
    /// Its team folder's root; none for a personal server.
    #[serde(default)]
    folder: Option<String>,
    /// Its id.
    server: String,
    #[serde(default)]
    run_commands: bool,
    #[serde(default)]
    read_files: bool,
    #[serde(default)]
    write_files: bool,
}

/// `ssh/agents.toml` as loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AgentsState {
    /// Read, or no file (no access anywhere).
    Loaded(Vec<(ConnectionKey, AgentAccess)>),
    /// It does not load: no agent gets anything until it does.
    Broken(FileProblem),
}

impl AgentsState {
    /// What agents may do on `key`: off unless the person's file turns it on.
    pub(crate) fn access(&self, key: &ConnectionKey) -> AgentAccess {
        match self {
            AgentsState::Loaded(entries) => entries.iter().filter(|(entry, _)| entry == key).fold(
                AgentAccess::default(),
                |all, (_, access)| AgentAccess {
                    run_commands: all.run_commands || access.run_commands,
                    read_files: all.read_files || access.read_files,
                    write_files: all.write_files || access.write_files,
                },
            ),
            AgentsState::Broken(_) => AgentAccess::default(),
        }
    }
}

pub(crate) fn load_agents(personal: &Path) -> AgentsState {
    let file = personal.join(AGENTS_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return AgentsState::Loaded(Vec::new());
        }
        Err(error) => {
            return AgentsState::Broken(FileProblem::new(
                &file,
                ProblemKind::Unreadable,
                format!("it could not be read: {error}"),
            ));
        }
    };
    if let Err(problem) = crate::model::check_version(&file, &text) {
        return AgentsState::Broken(problem);
    }
    let parsed: AgentsFile = match toml::from_str(&text) {
        Ok(parsed) => parsed,
        Err(error) => return AgentsState::Broken(FileProblem::from_toml(&file, &text, &error)),
    };
    debug_assert_eq!(parsed.schema_version, SCHEMA_VERSION);
    AgentsState::Loaded(
        parsed
            .access
            .into_iter()
            .map(|entry| {
                let key = ConnectionKey {
                    folder: entry.folder.as_deref().map(folder_root),
                    id: ConnectionId::new(entry.server.trim()),
                };
                let access = AgentAccess {
                    run_commands: entry.run_commands,
                    read_files: entry.read_files,
                    write_files: entry.write_files,
                };
                (key, access)
            })
            .collect(),
    )
}

/// A folder as the person wrote it, made the canonical root the app names it by when it can
/// be (it may be written another way, or not exist now: then as written).
fn folder_root(written: &str) -> FolderRoot {
    crate::open_folders::team_folder_root(Path::new(written.trim()))
        .unwrap_or_else(|_| FolderRoot::new(written.trim()))
}
