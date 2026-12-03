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

/// Why agent access could not be written.
#[derive(Debug, thiserror::Error)]
pub enum AgentsWriteError {
    /// The file does not load: it is not overwritten, so nothing the person wrote is lost.
    #[error("{0}; fix it before changing agent access here")]
    Broken(FileProblem),
    #[error("{file} could not be written: {source}", file = file.display())]
    Io {
        file: std::path::PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Sets what agents may do on `key` in the person's `ssh/agents.toml`, created if missing: its
/// entries for `key` are replaced by one with `access`, or removed when it turns nothing on.
/// Every other entry, and every comment, is kept as written. A file that does not load is
/// refused, never overwritten. This writes and decides nothing else: whether a guarded server
/// may be turned on here is the core's to ask (MCP-8).
pub fn set_agent_access(
    personal: &Path,
    key: &ConnectionKey,
    access: AgentAccess,
) -> Result<(), AgentsWriteError> {
    let file = personal.join(AGENTS_FILE);
    let io_error = |source| AgentsWriteError::Io {
        file: file.clone(),
        source,
    };
    if let AgentsState::Broken(problem) = load_agents(personal) {
        return Err(AgentsWriteError::Broken(problem));
    }
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(io_error(error)),
    };
    let mut document: toml_edit::DocumentMut =
        text.parse().map_err(|error: toml_edit::TomlError| {
            AgentsWriteError::Broken(FileProblem::new(
                &file,
                ProblemKind::Invalid,
                error.message().to_owned(),
            ))
        })?;
    if !document.contains_key("schema_version") {
        document["schema_version"] = toml_edit::value(i64::from(SCHEMA_VERSION));
    }
    let same = |table: &toml_edit::Table| {
        let server = table.get("server").and_then(|item| item.as_str());
        let folder = table.get("folder").and_then(|item| item.as_str());
        server.is_some_and(|server| ConnectionId::new(server.trim()) == key.id)
            && folder.map(folder_root) == key.folder
    };
    if let Some(entries) = document
        .get_mut("access")
        .and_then(|item| item.as_array_of_tables_mut())
    {
        entries.retain(|table| !same(table));
    }
    if access.any() {
        let mut table = toml_edit::Table::new();
        if let Some(folder) = &key.folder {
            table["folder"] = toml_edit::value(folder.as_path().display().to_string());
        }
        table["server"] = toml_edit::value(key.id.to_string());
        for (name, on) in [
            ("run_commands", access.run_commands),
            ("read_files", access.read_files),
            ("write_files", access.write_files),
        ] {
            if on {
                table[name] = toml_edit::value(true);
            }
        }
        match document
            .get_mut("access")
            .and_then(|item| item.as_array_of_tables_mut())
        {
            Some(entries) => entries.push(table),
            None => {
                let mut entries = toml_edit::ArrayOfTables::new();
                entries.push(table);
                document["access"] = toml_edit::Item::ArrayOfTables(entries);
            }
        }
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    crate::atomic::replace(&file, document.to_string().as_bytes()).map_err(io_error)
}
