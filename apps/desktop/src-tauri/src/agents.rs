//! The agents page (SSH-64, SSH-232, MCP-2, MCP-5, MCP-6, MCP-8, CONT-12): what agents may do
//! on each server, in its containers and in each cluster entry's pods, written to the person's
//! `ssh/agents.toml` by the core, and the audit of their calls. These
//! commands only translate: whether a guarded server may be turned on is the core's to refuse,
//! and the page's two questions only say the person answered them.

use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{AgentAccess, AgentTarget, ClusterKey, ConnectionId, FolderRoot};
use spelaionssh_core::ConnectionKey;
use spelaionssh_core::agents::{
    AgentCluster, AgentServer, AuditAction, AuditOutcome, AuditQuery, AuditRecord, ConnectionRef,
    GuardedConfirmation,
};
use spelaionssh_desktop_macros::command;

use tauri::State;

use crate::error::{CmdResult, CommandError};
use crate::sessions::Sessions;

/// What agents may do on a server, each capability alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentAccessItem {
    pub run_commands: bool,
    pub read_files: bool,
    pub write_files: bool,
    /// Shells of the agent's own (ADR-028): a server's alone, never its containers' or a
    /// cluster's.
    pub interactive_shells: bool,
    /// The person approves each command, file written and input typed in the app (ADR-034): a
    /// server's alone, and not a capability.
    pub approve_in_app: bool,
}

impl From<AgentAccess> for AgentAccessItem {
    fn from(access: AgentAccess) -> Self {
        Self {
            run_commands: access.run_commands,
            read_files: access.read_files,
            write_files: access.write_files,
            interactive_shells: access.interactive_shells,
            approve_in_app: access.approve_in_app,
        }
    }
}

impl From<AgentAccessItem> for AgentAccess {
    fn from(access: AgentAccessItem) -> Self {
        Self {
            run_commands: access.run_commands,
            read_files: access.read_files,
            write_files: access.write_files,
            interactive_shells: access.interactive_shells,
            approve_in_app: access.approve_in_app,
        }
    }
}

/// A server, as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentServerItem {
    /// Its team folder's root; `null` for a personal server.
    pub folder: Option<String>,
    pub id: String,
    pub access: AgentAccessItem,
    /// What agents may do in its containers (CONT-12), turned on in `ssh/agents.toml`.
    pub containers: AgentAccessItem,
    /// Turning a capability on is asked twice (MCP-8).
    pub guarded: bool,
    /// Its environment type's name, when it resolves to one.
    pub environment: Option<crate::connections::EnvironmentNameItem>,
}

impl From<AgentServer> for AgentServerItem {
    fn from(server: AgentServer) -> Self {
        Self {
            folder: server
                .key
                .folder
                .map(|folder| folder.as_path().display().to_string()),
            id: server.key.id.to_string(),
            access: server.access.into(),
            containers: server.containers.into(),
            guarded: server.guarded,
            environment: server.environment.map(Into::into),
        }
    }
}

/// A cluster entry, as the page lists it (CONT-12): what agents may do in its pods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentClusterItem {
    /// Its team folder's root; `null` for a personal entry.
    pub folder: Option<String>,
    pub id: String,
    pub access: AgentAccessItem,
    /// Turning a capability on is asked twice (MCP-8).
    pub guarded: bool,
    /// Its environment type's name, when it resolves to one.
    pub environment: Option<crate::connections::EnvironmentNameItem>,
}

impl From<AgentCluster> for AgentClusterItem {
    fn from(cluster: AgentCluster) -> Self {
        Self {
            folder: cluster
                .key
                .folder
                .map(|folder| folder.as_path().display().to_string()),
            id: cluster.key.id,
            access: cluster.access.into(),
            guarded: cluster.guarded,
            environment: cluster.environment.map(Into::into),
        }
    }
}

/// Every server and cluster entry, and why the person's file does not load, when it does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentServersItem {
    /// Agents may propose new connections (ADR-035): the person's `propose_connections`.
    pub propose_connections: bool,
    pub servers: Vec<AgentServerItem>,
    pub clusters: Vec<AgentClusterItem>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AuditToolItem {
    ListConnections,
    RunCommand,
    ListDirectory,
    ReadFile,
    WriteFile,
    ListContainers,
    ListPods,
    ProposeConnections,
    AnswerProposal,
    OpenShell,
    SendInput,
    ReadScreen,
    CloseShell,
    /// The person's answer to an agent's call they approve in the app (ADR-034).
    ApproveInApp,
    /// A call of a tool that does not exist (ADR-036).
    UnknownTool,
}

impl From<AuditAction> for AuditToolItem {
    fn from(action: AuditAction) -> Self {
        match action {
            AuditAction::ListConnections => Self::ListConnections,
            AuditAction::RunCommand => Self::RunCommand,
            AuditAction::ListDirectory => Self::ListDirectory,
            AuditAction::ReadFile => Self::ReadFile,
            AuditAction::WriteFile => Self::WriteFile,
            AuditAction::ListContainers => Self::ListContainers,
            AuditAction::ListPods => Self::ListPods,
            AuditAction::ProposeConnections => Self::ProposeConnections,
            AuditAction::AnswerProposal => Self::AnswerProposal,
            AuditAction::OpenShell => Self::OpenShell,
            AuditAction::SendInput => Self::SendInput,
            AuditAction::ReadScreen => Self::ReadScreen,
            AuditAction::CloseShell => Self::CloseShell,
            AuditAction::ApproveInApp => Self::ApproveInApp,
            AuditAction::UnknownTool => Self::UnknownTool,
        }
    }
}

impl From<AuditToolItem> for AuditAction {
    fn from(tool: AuditToolItem) -> Self {
        match tool {
            AuditToolItem::ListConnections => Self::ListConnections,
            AuditToolItem::RunCommand => Self::RunCommand,
            AuditToolItem::ListDirectory => Self::ListDirectory,
            AuditToolItem::ReadFile => Self::ReadFile,
            AuditToolItem::WriteFile => Self::WriteFile,
            AuditToolItem::ListContainers => Self::ListContainers,
            AuditToolItem::ListPods => Self::ListPods,
            AuditToolItem::ProposeConnections => Self::ProposeConnections,
            AuditToolItem::AnswerProposal => Self::AnswerProposal,
            AuditToolItem::OpenShell => Self::OpenShell,
            AuditToolItem::SendInput => Self::SendInput,
            AuditToolItem::ReadScreen => Self::ReadScreen,
            AuditToolItem::CloseShell => Self::CloseShell,
            AuditToolItem::ApproveInApp => Self::ApproveInApp,
            AuditToolItem::UnknownTool => Self::UnknownTool,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AuditOutcomeItem {
    Done,
    Failed,
    Refused,
}

impl From<AuditOutcome> for AuditOutcomeItem {
    fn from(outcome: AuditOutcome) -> Self {
        match outcome {
            AuditOutcome::Done => Self::Done,
            AuditOutcome::Failed => Self::Failed,
            AuditOutcome::Refused => Self::Refused,
        }
    }
}

impl From<AuditOutcomeItem> for AuditOutcome {
    fn from(outcome: AuditOutcomeItem) -> Self {
        match outcome {
            AuditOutcomeItem::Done => Self::Done,
            AuditOutcomeItem::Failed => Self::Failed,
            AuditOutcomeItem::Refused => Self::Refused,
        }
    }
}

/// A connection, as an audit entry names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditConnectionItem {
    pub folder: Option<String>,
    pub id: String,
}

/// One call of an agent.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntryItem {
    /// Counted from 1, in the order calls were recorded.
    pub sequence: u32,
    /// When, in milliseconds since the Unix epoch.
    pub at_ms: f64,
    pub client: String,
    pub connection: Option<AuditConnectionItem>,
    /// The cluster entry it was about (its id under `clusters/`), for a call in a pod.
    pub cluster: Option<AuditConnectionItem>,
    /// The container or pod it ran in, in the core's words.
    pub inside: Option<String>,
    pub tool: AuditToolItem,
    /// The command or path, as the agent sent it.
    pub request: String,
    pub outcome: AuditOutcomeItem,
    /// The core's words for how it ended: an exit status, a size, why it was refused.
    pub message: String,
}

impl From<AuditRecord> for AuditEntryItem {
    fn from(record: AuditRecord) -> Self {
        let entry = record.entry;
        Self {
            sequence: u32::try_from(record.sequence).unwrap_or(u32::MAX),
            at_ms: entry
                .at
                .duration_since(UNIX_EPOCH)
                .map(|since| since.as_millis() as f64)
                .unwrap_or(0.0),
            client: entry.client,
            connection: entry.connection.map(|connection| AuditConnectionItem {
                folder: connection.folder.map(|folder| folder.display().to_string()),
                id: connection.id,
            }),
            cluster: entry.cluster.map(|cluster| AuditConnectionItem {
                folder: cluster.folder.map(|folder| folder.display().to_string()),
                id: cluster.id,
            }),
            inside: entry.inside,
            tool: entry.action.into(),
            request: entry.request,
            outcome: entry.outcome.into(),
            message: entry.message,
        }
    }
}

/// Which entries the audit view shows: the latest `limit` that match every filter given, and
/// that were recorded before `older_than`, when it is given.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditFilterItem {
    pub connection: Option<AuditConnectionItem>,
    /// Only calls in this cluster entry's pods.
    pub cluster: Option<AuditConnectionItem>,
    pub tool: Option<AuditToolItem>,
    pub outcome: Option<AuditOutcomeItem>,
    /// Only calls whose request, message, server or cluster entry contains this text, ignoring
    /// case; `%` and `_` are only themselves.
    pub search: Option<String>,
    /// Only calls recorded before the one with this sequence: the page after the one that
    /// ended with it.
    pub older_than: Option<u32>,
    pub limit: u32,
}

/// How an MCP client starts SpelaionSSH's server: the program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpSetupItem {
    pub command: String,
    pub args: Vec<String>,
    /// The `spelaionssh` program was found beside the app; when not, `command` is its bare
    /// name, for one installed where the client can find it.
    pub found: bool,
}

/// What a change of the page is about: a server itself, its containers, or a cluster entry's
/// pods, each turned on apart.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AgentTargetItem {
    Server { folder: Option<String>, id: String },
    Containers { folder: Option<String>, id: String },
    Cluster { folder: Option<String>, id: String },
}

fn folder_of(folder: Option<String>) -> Option<FolderRoot> {
    folder.map(|folder| FolderRoot::new(PathBuf::from(folder)))
}

fn key_of(folder: Option<String>, id: String) -> ConnectionKey {
    ConnectionKey {
        folder: folder_of(folder),
        id: ConnectionId::new(id),
    }
}

impl From<AgentTargetItem> for AgentTarget {
    fn from(target: AgentTargetItem) -> Self {
        match target {
            AgentTargetItem::Server { folder, id } => Self::Server(key_of(folder, id)),
            AgentTargetItem::Containers { folder, id } => Self::Containers(key_of(folder, id)),
            AgentTargetItem::Cluster { folder, id } => Self::Cluster(ClusterKey {
                folder: folder_of(folder),
                id,
            }),
        }
    }
}

fn sessions<'a>(state: &'a State<'_, Option<Sessions>>) -> CmdResult<&'a Sessions> {
    state.as_ref().ok_or(CommandError::NoPersonalFolder)
}

/// Every server and what agents may do on it, with the files read again first.
#[command]
pub async fn agent_servers(state: State<'_, Option<Sessions>>) -> CmdResult<AgentServersItem> {
    let core = sessions(&state)?.reloaded_core()?;
    let servers = core.agent_servers();
    Ok(AgentServersItem {
        propose_connections: core.agents_may_propose(),
        servers: servers.servers.into_iter().map(Into::into).collect(),
        clusters: servers.clusters.into_iter().map(Into::into).collect(),
        problem: servers.problem,
    })
}

/// Sets what agents may do on a server, in its containers or in a cluster entry's pods.
/// `confirmed_twice` says the person answered the page's two questions for a guarded one;
/// without it the core refuses to turn one on.
#[command]
pub async fn set_agent_access(
    target: AgentTargetItem,
    access: AgentAccessItem,
    confirmed_twice: bool,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let sessions = sessions(&state)?;
    let confirmation = if confirmed_twice {
        GuardedConfirmation::GivenTwice
    } else {
        GuardedConfirmation::NotGiven
    };
    let result = sessions.reloaded_core()?.set_agent_target_access(
        &target.into(),
        access.into(),
        confirmation,
    );
    sessions.reloaded_core()?;
    result.map_err(|error| crate::reasons::not_saved(crate::reasons::agent_access(error)))
}

/// Turns on or off whether agents may propose new connections (ADR-035 §3), in the person's
/// `ssh/agents.toml`, at once and asking nothing: turning it on writes nothing else, and every
/// proposal is reviewed in the app.
#[command]
pub async fn set_propose_connections(
    on: bool,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let sessions = sessions(&state)?;
    let result = sessions.reloaded_core()?.set_propose_connections(on);
    sessions.reloaded_core()?;
    result.map_err(|error| crate::reasons::not_saved(crate::reasons::agents_write(error)))
}

/// The latest audit entries the filter keeps, the latest first, from before `older_than`.
#[command]
pub async fn agent_audit(
    filter: AuditFilterItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<AuditEntryItem>> {
    let query = AuditQuery {
        connection: filter.connection.map(|connection| ConnectionRef {
            folder: connection.folder.map(PathBuf::from),
            id: connection.id,
        }),
        cluster: filter.cluster.map(|cluster| ConnectionRef {
            folder: cluster.folder.map(PathBuf::from),
            id: cluster.id,
        }),
        action: filter.tool.map(Into::into),
        outcome: filter.outcome.map(Into::into),
        search: filter.search,
        older_than: filter.older_than.map(u64::from),
        limit: usize::try_from(filter.limit).unwrap_or(usize::MAX),
    };
    let records = sessions(&state)?
        .core()
        .agent_audit(query)
        .await
        .map_err(|error| crate::reasons::unreadable(crate::reasons::store(error)))?;
    Ok(records.into_iter().map(Into::into).collect())
}

/// How an MCP client starts SpelaionSSH's server: `spelaionssh mcp`, from beside the app when
/// it is there.
#[command]
pub async fn mcp_setup() -> CmdResult<McpSetupItem> {
    let name = if cfg!(windows) {
        "spelaionssh.exe"
    } else {
        "spelaionssh"
    };
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join(name)))
        .filter(|path| path.is_file());
    Ok(McpSetupItem {
        command: beside.as_ref().map_or_else(
            || "spelaionssh".to_owned(),
            |path| path.display().to_string(),
        ),
        args: vec!["mcp".to_owned()],
        found: beside.is_some(),
    })
}
