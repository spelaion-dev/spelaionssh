//! Agent access (ADR-011, ADR-015, ADR-017, MCP-2, CONT-12): the person's own
//! `ssh/agents.toml`, the only place it is written. A server's file and a cluster's file have
//! no field for it, so a team folder has nowhere to turn it on; an `agents.toml` inside a
//! repository is never read here (`spelaionssh check` refuses it). Everything is off for a
//! server, a server's containers or a cluster that is not in the person's file, and for every
//! one while that file does not load.
//!
//! Each entry names one thing, turned on alone ([`AgentTarget`]): a server itself
//! (`server = "web"`), the containers of a server's Docker or Podman (`server = "web"` with
//! `containers = true`), or the pods of a cluster entry (`cluster = "shop"`). Access to a
//! server never reaches its containers, nor theirs the server.
//!
//! `interactive_shells` (ADR-028) goes beside a server itself only: a server's containers and
//! a cluster's pods never get an agent's shell, and an entry that turns it on for them makes
//! the file give nothing to anyone. `approve_in_app` (ADR-034) goes beside a server itself only
//! too: it is the person's second look at what an agent runs on that server, and an entry that
//! sets it for containers or pods names nothing it may, so the file gives nothing to anyone.
//!
//! Four fields at the top hold for every agent, wherever it calls (ADR-039, [`AgentRules`]):
//! `read_only`, `approve_every_write`, `approval_wait_seconds` and `approval_notice`. None of
//! them gives an agent anything. A wait out of its range makes the file give nothing to anyone.

use std::io;
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::model::SCHEMA_VERSION;
use crate::problem::{FileProblem, ProblemKind};
use crate::{
    AgentAccess, AgentChange, ClusterKey, ConnectionId, ConnectionKey, FolderRoot, ItemPath,
};

/// The file of agent access, under the personal folder.
pub const AGENTS_FILE: &str = "ssh/agents.toml";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentsFile {
    schema_version: u32,
    /// Agents may propose new connections, which the person reviews in the app (ADR-035).
    #[serde(default)]
    propose_connections: bool,
    /// Every agent may only read, wherever it calls (ADR-039).
    #[serde(default)]
    read_only: bool,
    /// Every call that runs or writes something waits for the person's approval in the app, on
    /// every server and in every container and pod (ADR-039).
    #[serde(default)]
    approve_every_write: bool,
    /// How long such a call waits for the answer, in seconds.
    #[serde(default = "default_wait", deserialize_with = "wait_in_range")]
    approval_wait_seconds: u32,
    /// The app shows a notification of the system when a call waits.
    #[serde(default = "default_notice")]
    approval_notice: bool,
    #[serde(default)]
    access: Vec<AccessEntry>,
}

fn default_wait() -> u32 {
    AgentRules::default().approval_wait_seconds
}

fn default_notice() -> bool {
    AgentRules::default().approval_notice
}

/// `approval_wait_seconds`, refused out of its range where the file says it, so the problem
/// names its line.
fn wait_in_range<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let seconds = i64::deserialize(deserializer)?;
    u32::try_from(seconds)
        .ok()
        .filter(|seconds| APPROVAL_WAIT_SECONDS.contains(seconds))
        .ok_or_else(|| {
            serde::de::Error::custom(format!(
                "approval_wait_seconds goes from {} to {}, not {seconds}",
                APPROVAL_WAIT_SECONDS.start(),
                APPROVAL_WAIT_SECONDS.end()
            ))
        })
}

/// One server, one server's containers or one cluster, and what agents may do there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessEntry {
    /// Its team folder's root; none for a personal server or cluster.
    #[serde(default)]
    folder: Option<String>,
    /// A server's id. Exactly one of `server` and `cluster`.
    #[serde(default)]
    server: Option<String>,
    /// The entry is about the server's containers, not the server itself.
    #[serde(default)]
    containers: bool,
    /// A cluster entry's id (its path under `clusters/`): the entry is about its pods.
    #[serde(default)]
    cluster: Option<String>,
    #[serde(default)]
    run_commands: bool,
    #[serde(default)]
    read_files: bool,
    #[serde(default)]
    write_files: bool,
    /// Shells of the agent's own (ADR-028): beside a server itself only.
    #[serde(default)]
    interactive_shells: bool,
    /// Every command, file written and input typed waits for the person's approval in the app
    /// (ADR-034): beside a server itself only.
    #[serde(default)]
    approve_in_app: bool,
}

/// What one entry of agent access is about, each turned on alone (CONT-12).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AgentTarget {
    /// A server itself: commands on it, its files.
    Server(ConnectionKey),
    /// The containers of a server's Docker or Podman: commands and files in them.
    Containers(ConnectionKey),
    /// The pods of a cluster entry: commands and files in them.
    Cluster(ClusterKey),
}

/// How long a call may wait for the person's answer (`approval_wait_seconds`): from 10 seconds
/// to 10 minutes.
pub const APPROVAL_WAIT_SECONDS: RangeInclusive<u32> = 10..=600;

/// What the person's `ssh/agents.toml` says of every agent, wherever it calls (ADR-039). It
/// only takes away or asks: it gives no agent access to anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentRules {
    /// Every agent may only read: whatever runs, writes or types is refused.
    pub read_only: bool,
    /// Whatever runs, writes or types waits for the person's approval in the app, on every
    /// server and in every container and pod.
    pub approve_every_write: bool,
    /// How long it waits, within [`APPROVAL_WAIT_SECONDS`].
    pub approval_wait_seconds: u32,
    /// The app shows a notification of the system when a call waits and no window has the focus.
    pub approval_notice: bool,
}

impl Default for AgentRules {
    fn default() -> Self {
        Self {
            read_only: false,
            approve_every_write: false,
            approval_wait_seconds: 120,
            approval_notice: true,
        }
    }
}

/// One of [`AgentRules`], as the person sets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRule {
    ReadOnly(bool),
    ApproveEveryWrite(bool),
    ApprovalWaitSeconds(u32),
    ApprovalNotice(bool),
}

/// `ssh/agents.toml` as loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AgentsState {
    /// Read, or no file (no access anywhere, and no proposing).
    Loaded {
        entries: Vec<(AgentTarget, AgentAccess)>,
        /// `propose_connections` (ADR-035): off when the file does not say it.
        propose: bool,
        rules: AgentRules,
    },
    /// It does not load: no agent gets anything until it does.
    Broken(FileProblem),
}

impl AgentsState {
    /// What agents may do on `target`: off unless the person's file turns it on.
    pub(crate) fn access(&self, target: &AgentTarget) -> AgentAccess {
        match self {
            AgentsState::Loaded { entries, .. } => entries
                .iter()
                .filter(|(entry, _)| entry == target)
                .fold(AgentAccess::default(), |all, (_, access)| AgentAccess {
                    run_commands: all.run_commands || access.run_commands,
                    read_files: all.read_files || access.read_files,
                    write_files: all.write_files || access.write_files,
                    interactive_shells: all.interactive_shells || access.interactive_shells,
                    // Any entry for the server that asks for approval makes it asked: two
                    // entries never loosen each other.
                    approve_in_app: all.approve_in_app || access.approve_in_app,
                }),
            AgentsState::Broken(_) => AgentAccess::default(),
        }
    }

    /// Whether agents may propose new connections (ADR-035): only when the person's own file
    /// loads and turns it on.
    pub(crate) fn may_propose(&self) -> bool {
        match self {
            AgentsState::Loaded { propose, .. } => *propose,
            AgentsState::Broken(_) => false,
        }
    }

    /// What holds for every agent (ADR-039). While the file does not load no agent gets
    /// anything, so there is nothing for a rule to take away.
    pub(crate) fn rules(&self) -> AgentRules {
        match self {
            AgentsState::Loaded { rules, .. } => *rules,
            AgentsState::Broken(_) => AgentRules::default(),
        }
    }
}

pub(crate) fn load_agents(personal: &Path) -> AgentsState {
    let file = personal.join(AGENTS_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return AgentsState::Loaded {
                entries: Vec::new(),
                propose: false,
                rules: AgentRules::default(),
            };
        }
        Err(error) => {
            return AgentsState::Broken(FileProblem::unreadable(&file, &error));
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
    let mut entries = Vec::with_capacity(parsed.access.len());
    for (number, entry) in parsed.access.into_iter().enumerate() {
        let target = match target_of(&entry) {
            Ok(target) => target,
            Err(why) => {
                return AgentsState::Broken(FileProblem::new(
                    &file,
                    ProblemKind::Invalid,
                    format!("access entry {} {why}", number + 1),
                ));
            }
        };
        let access = AgentAccess {
            run_commands: entry.run_commands,
            read_files: entry.read_files,
            write_files: entry.write_files,
            interactive_shells: entry.interactive_shells,
            approve_in_app: entry.approve_in_app,
        };
        entries.push((target, access));
    }
    AgentsState::Loaded {
        entries,
        propose: parsed.propose_connections,
        rules: AgentRules {
            read_only: parsed.read_only,
            approve_every_write: parsed.approve_every_write,
            approval_wait_seconds: parsed.approval_wait_seconds,
            approval_notice: parsed.approval_notice,
        },
    }
}

/// What an entry is about, or why it names nothing it may: exactly one of `server` and
/// `cluster`, `containers` only beside a server, and `interactive_shells` and `approve_in_app`
/// only beside a server itself (ADR-028, ADR-034). A file that breaks this does not load, so no
/// agent gets anything from it.
fn target_of(entry: &AccessEntry) -> Result<AgentTarget, &'static str> {
    if entry.interactive_shells && (entry.containers || entry.cluster.is_some()) {
        return Err(
            "turns on `interactive_shells` for containers or pods: agents get shells of \
                    their own on a server itself only",
        );
    }
    if entry.approve_in_app && (entry.containers || entry.cluster.is_some()) {
        return Err(
            "sets `approve_in_app` for containers or pods: the app approves an agent's \
                    commands on a server itself only",
        );
    }
    let folder = entry.folder.as_deref().map(folder_root);
    match (&entry.server, &entry.cluster) {
        (Some(server), None) => {
            let key = ConnectionKey {
                folder,
                id: ConnectionId::new(server.trim()),
            };
            Ok(if entry.containers {
                AgentTarget::Containers(key)
            } else {
                AgentTarget::Server(key)
            })
        }
        (None, Some(cluster)) if !entry.containers => Ok(AgentTarget::Cluster(ClusterKey {
            folder,
            id: cluster.trim().to_owned(),
        })),
        (None, Some(_)) => Err("has `containers` beside `cluster`: it goes beside `server` only"),
        (Some(_), Some(_)) => Err("names both a `server` and a `cluster`: name one"),
        (None, None) => Err("names neither a `server` nor a `cluster`"),
    }
}

/// A folder as the person wrote it, made the canonical root the app names it by when it can
/// be (it may be written another way, or not exist now: then as written).
pub(crate) fn folder_root(written: &str) -> FolderRoot {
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
    /// A wait the file could not hold: nothing is written.
    #[error(
        "agents' calls wait from {} to {} seconds for an answer, not {seconds}",
        APPROVAL_WAIT_SECONDS.start(),
        APPROVAL_WAIT_SECONDS.end()
    )]
    WaitOutOfRange { seconds: u32 },
}

/// Held by whoever changes `ssh/agents.toml`, from reading it to its last write: a move takes
/// entries out and writes them back later, and what another change took out or turned off
/// meanwhile would come back with them. In this process; the app is the only one that writes it.
pub(crate) fn changing_access() -> MutexGuard<'static, ()> {
    static CHANGING: Mutex<()> = Mutex::new(());
    CHANGING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Turns on or off whether agents may propose new connections (ADR-035), as
/// `propose_connections` at the top of the person's `ssh/agents.toml`, created if missing.
/// Every entry and every comment is kept as written; a file that does not load is refused,
/// never overwritten. Turning it on writes nothing else and asks nothing: every proposal is
/// reviewed by the person in the app before any file is written.
pub fn set_propose_connections(personal: &Path, on: bool) -> Result<(), AgentsWriteError> {
    let _changing = changing_access();
    let file = personal.join(AGENTS_FILE);
    let io_error = |source| AgentsWriteError::Io {
        file: file.clone(),
        source,
    };
    let mut document = editable(personal, &file)?;
    if on {
        document["propose_connections"] = toml_edit::value(true);
    } else {
        document.remove("propose_connections");
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    crate::atomic::replace(&file, document.to_string().as_bytes()).map_err(io_error)
}

/// Sets what holds for every agent (ADR-039) at the top of the person's `ssh/agents.toml`,
/// created if missing, under the lock every change of it takes. Every entry and every comment is
/// kept as written; a file that does not load is refused, never overwritten. This writes and
/// decides nothing else: what must be confirmed first is the core's to ask (MCP-8).
pub fn set_agent_rule(personal: &Path, rule: AgentRule) -> Result<(), AgentsWriteError> {
    if let AgentRule::ApprovalWaitSeconds(seconds) = rule
        && !APPROVAL_WAIT_SECONDS.contains(&seconds)
    {
        return Err(AgentsWriteError::WaitOutOfRange { seconds });
    }
    let _changing = changing_access();
    let file = personal.join(AGENTS_FILE);
    let mut document = editable(personal, &file)?;
    let (name, value) = match rule {
        AgentRule::ReadOnly(on) => ("read_only", toml_edit::Value::from(on)),
        AgentRule::ApproveEveryWrite(on) => ("approve_every_write", toml_edit::Value::from(on)),
        AgentRule::ApprovalWaitSeconds(seconds) => (
            "approval_wait_seconds",
            toml_edit::Value::from(i64::from(seconds)),
        ),
        AgentRule::ApprovalNotice(on) => ("approval_notice", toml_edit::Value::from(on)),
    };
    match document.get_mut(name).and_then(|item| item.as_value_mut()) {
        // In place, with the comment beside it.
        Some(written) => {
            let decor = written.decor().clone();
            *written = value;
            *written.decor_mut() = decor;
        }
        None => document[name] = toml_edit::value(value),
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|source| AgentsWriteError::Io {
            file: file.clone(),
            source,
        })?;
    }
    write_document(&file, &document)
}

/// The person's file as a document to edit, with its `schema_version`: refused when it does not
/// load, so nothing the person wrote is lost.
fn editable(personal: &Path, file: &Path) -> Result<toml_edit::DocumentMut, AgentsWriteError> {
    if let AgentsState::Broken(problem) = load_agents(personal) {
        return Err(AgentsWriteError::Broken(problem));
    }
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(AgentsWriteError::Io {
                file: file.to_path_buf(),
                source,
            });
        }
    };
    let mut document: toml_edit::DocumentMut =
        text.parse().map_err(|error: toml_edit::TomlError| {
            AgentsWriteError::Broken(FileProblem::new(
                file,
                ProblemKind::Invalid,
                error.message().to_owned(),
            ))
        })?;
    if !document.contains_key("schema_version") {
        document["schema_version"] = toml_edit::value(i64::from(SCHEMA_VERSION));
    }
    Ok(document)
}

/// The person's `ssh/agents.toml` as it was before a move or a deletion of servers took out what
/// it said of them ([`take_access`]).
#[derive(Debug)]
pub(crate) struct TakenAccess {
    before: String,
}

impl TakenAccess {
    /// Writes the whole file back as it was: nothing the entries were taken out for was done.
    pub(crate) fn put_back(&self, personal: &Path) -> Result<(), AgentsWriteError> {
        write_text(&personal.join(AGENTS_FILE), &self.before)
    }
}

/// Takes out of the person's `ssh/agents.toml` every entry of a server that is one of `theirs`,
/// or of its containers, before the servers' files change: whatever fails afterwards, no entry is
/// left naming a path where another server could be. `None` when it says nothing of them, and
/// then nothing is written. A file that does not load is refused, and with it the change: what
/// it would give once it loads cannot be told. The caller holds [`changing_access`] until its
/// change is done.
pub(crate) fn take_access(
    personal: &Path,
    theirs: &dyn Fn(&ConnectionKey) -> bool,
) -> Result<Option<TakenAccess>, AgentsWriteError> {
    take_access_at(personal, &|path| match path {
        ItemPath::Server(key) => theirs(key),
        ItemPath::Cluster(_) => false,
    })
}

/// [`take_access`], of a server's path or a cluster's: every entry of agent access goes through
/// here to be taken out.
pub(crate) fn take_access_at(
    personal: &Path,
    theirs: &dyn Fn(&ItemPath) -> bool,
) -> Result<Option<TakenAccess>, AgentsWriteError> {
    let file = personal.join(AGENTS_FILE);
    let mut document = editable(personal, &file)?;
    let before = document.to_string();
    let mut taken = false;
    each_access(&mut document, &mut |entry| {
        let named = path_named(entry).is_some_and(|path| theirs(&path));
        taken |= named;
        !named
    });
    if !taken {
        return Ok(None);
    }
    write_document(&file, &document)?;
    Ok(Some(TakenAccess { before }))
}

/// Writes back what [`take_access`] took out, each entry as `place` says: at the server
/// it now names, or not at all (`None`). Every other entry, and every comment, is as it was
/// written.
pub(crate) fn give_access(
    personal: &Path,
    access: &TakenAccess,
    place: &dyn Fn(&ConnectionKey) -> Option<ConnectionId>,
) -> Result<(), AgentsWriteError> {
    let file = personal.join(AGENTS_FILE);
    let mut document: toml_edit::DocumentMut =
        access
            .before
            .parse()
            .map_err(|error: toml_edit::TomlError| {
                AgentsWriteError::Broken(FileProblem::new(
                    &file,
                    ProblemKind::Invalid,
                    error.message().to_owned(),
                ))
            })?;
    each_access(&mut document, &mut |entry| {
        let Some(key) = server_named(entry) else {
            return true;
        };
        let Some(id) = place(&key) else {
            return false;
        };
        if id != key.id
            && let Some(value) = entry.get_mut("server").and_then(|item| item.as_value_mut())
        {
            let decor = value.decor().clone();
            *value = toml_edit::Value::from(id.as_str());
            *value.decor_mut() = decor;
        }
        true
    });
    write_document(&file, &document)
}

/// Runs `keep` over every access entry, written as `[[access]]` or in one line, and leaves out
/// those it says no to.
fn each_access(
    document: &mut toml_edit::DocumentMut,
    keep: &mut dyn FnMut(&mut dyn toml_edit::TableLike) -> bool,
) {
    let Some(access) = document.get_mut("access") else {
        return;
    };
    if let Some(tables) = access.as_array_of_tables_mut() {
        let kept: Vec<bool> = tables.iter_mut().map(|table| keep(table)).collect();
        let mut kept = kept.into_iter();
        tables.retain(|_| kept.next().unwrap_or(true));
    } else if let Some(tables) = access.as_array_mut() {
        let kept: Vec<bool> = tables
            .iter_mut()
            .map(|value| value.as_inline_table_mut().is_none_or(|table| keep(table)))
            .collect();
        let mut kept = kept.into_iter();
        tables.retain(|_| kept.next().unwrap_or(true));
    }
}

/// The server an access entry is about, itself or its containers; `None` for a cluster's.
fn server_named(entry: &dyn toml_edit::TableLike) -> Option<ConnectionKey> {
    let text = |name: &str| entry.get(name).and_then(|item| item.as_str());
    Some(ConnectionKey {
        id: ConnectionId::new(text("server")?.trim()),
        folder: text("folder").map(folder_root),
    })
}

/// The path an access entry is about: a server's, for itself or its containers, or a cluster's.
fn path_named(entry: &dyn toml_edit::TableLike) -> Option<ItemPath> {
    let text = |name: &str| entry.get(name).and_then(|item| item.as_str());
    match (server_named(entry), text("cluster")) {
        (Some(key), _) => Some(ItemPath::Server(key)),
        (None, Some(cluster)) => Some(ItemPath::Cluster(ClusterKey {
            folder: text("folder").map(folder_root),
            id: cluster.trim().to_owned(),
        })),
        (None, None) => None,
    }
}

fn write_document(file: &Path, document: &toml_edit::DocumentMut) -> Result<(), AgentsWriteError> {
    write_text(file, &document.to_string())
}

fn write_text(file: &Path, text: &str) -> Result<(), AgentsWriteError> {
    crate::atomic::replace(file, text.as_bytes()).map_err(|source| AgentsWriteError::Io {
        file: file.to_path_buf(),
        source,
    })
}

/// Makes one change to what agents may do on `target`, in the person's `ssh/agents.toml`, created
/// if missing, and leaves the rest of what it says there as it is now. It is the only way to write
/// it: there is none for a whole [`AgentAccess`], which whoever sends it may have read long ago.
/// `allowed` is given what the file says now
/// and refuses the change, or not: nobody changes the file between its answer and the write
/// (SSH-368). This decides nothing itself: whether a guarded server or cluster may be turned on is
/// the core's to ask (MCP-8). A change to what is so already writes nothing, and a file that does
/// not load is refused, never overwritten.
pub fn change_agent_access<E: From<AgentsWriteError>>(
    personal: &Path,
    target: &AgentTarget,
    change: AgentChange,
    allowed: impl FnOnce(AgentAccess) -> Result<(), E>,
) -> Result<(), E> {
    let _changing = changing_access();
    let state = load_agents(personal);
    let before = state.access(target);
    if let AgentsState::Broken(problem) = state {
        return Err(AgentsWriteError::Broken(problem).into());
    }
    allowed(before)?;
    let after = change.applied(before);
    if after != before {
        write_access(personal, target, after)?;
    }
    Ok(())
}

/// Writes `access` as what agents may do on `target`, for whoever holds [`changing_access`]: its
/// entries are replaced by one, or removed when it turns nothing on. Every other entry, and every
/// comment, is kept as written.
fn write_access(
    personal: &Path,
    target: &AgentTarget,
    access: AgentAccess,
) -> Result<(), AgentsWriteError> {
    let file = personal.join(AGENTS_FILE);
    let io_error = |source| AgentsWriteError::Io {
        file: file.clone(),
        source,
    };
    // An agent's shell and approval in the app are a server's alone (ADR-028, ADR-034): never
    // written for its containers or a cluster, which would make the file give nothing to anyone.
    let access = match target {
        AgentTarget::Server(_) => access,
        AgentTarget::Containers(_) | AgentTarget::Cluster(_) => AgentAccess {
            interactive_shells: false,
            approve_in_app: false,
            ..access
        },
    };
    let mut document = editable(personal, &file)?;
    let same = |table: &toml_edit::Table| {
        let text = |name: &str| {
            table
                .get(name)
                .and_then(|item| item.as_str())
                .map(str::to_owned)
        };
        let entry = AccessEntry {
            folder: text("folder"),
            server: text("server"),
            containers: table
                .get("containers")
                .and_then(|item| item.as_bool())
                .unwrap_or(false),
            cluster: text("cluster"),
            ..AccessEntry::default()
        };
        target_of(&entry).is_ok_and(|entry| &entry == target)
    };
    if let Some(entries) = document
        .get_mut("access")
        .and_then(|item| item.as_array_of_tables_mut())
    {
        entries.retain(|table| !same(table));
    }
    // An entry that only asks for approval is kept: turning a capability off and on again
    // finds the server still asked.
    if access.any() || access.approve_in_app {
        let mut table = toml_edit::Table::new();
        let folder = match target {
            AgentTarget::Server(key) | AgentTarget::Containers(key) => key.folder.as_ref(),
            AgentTarget::Cluster(key) => key.folder.as_ref(),
        };
        if let Some(folder) = folder {
            table["folder"] = toml_edit::value(folder.as_path().display().to_string());
        }
        match target {
            AgentTarget::Server(key) => table["server"] = toml_edit::value(key.id.to_string()),
            AgentTarget::Containers(key) => {
                table["server"] = toml_edit::value(key.id.to_string());
                table["containers"] = toml_edit::value(true);
            }
            AgentTarget::Cluster(key) => table["cluster"] = toml_edit::value(key.id.clone()),
        }
        for (name, on) in [
            ("run_commands", access.run_commands),
            ("read_files", access.read_files),
            ("write_files", access.write_files),
            ("interactive_shells", access.interactive_shells),
            ("approve_in_app", access.approve_in_app),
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
