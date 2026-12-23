//! The agents page (SSH-64, SSH-232, MCP-2, MCP-5, MCP-6, MCP-8, CONT-12): what agents may do
//! on each server, in its containers and in each cluster entry's pods, written to the person's
//! `ssh/agents.toml` by the core, and the audit of their calls. These
//! commands only translate: whether a guarded server may be turned on is the core's to refuse,
//! and the page's two questions only say the person answered them.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    APPROVAL_WAIT_SECONDS, AgentAccess, AgentChange, AgentRule, AgentRules, AgentSwitch,
    AgentTarget, ClusterKey, ConnectionId, FolderRoot, ItemPath, LeftAccess, LeftPlace,
};
use spelaionssh_core::ConnectionKey;
use spelaionssh_core::agents::{
    AgentCluster, AgentServer, AuditAction, AuditClearable, AuditCleared, AuditOutcome, AuditQuery,
    AuditRecord, AuditSession, ConnectionRef, GuardedConfirmation,
};
use spelaionssh_core::audit_export::{AuditExportError, AuditFormat};
use spelaionssh_desktop_macros::command;

use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::error::{CmdResult, CommandError};
use crate::left::LeftPasswordItem;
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

/// What the page showed of access left at a path, to be sure it is still that (ADR-040). Never to
/// write it: [`change_agent_access`] takes one switch.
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

/// One thing the person turns on or off for agents, one of [`AgentAccessItem`]'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AgentSwitchItem {
    RunCommands,
    ReadFiles,
    WriteFiles,
    InteractiveShells,
    ApproveInApp,
}

impl From<AgentSwitchItem> for AgentSwitch {
    fn from(switch: AgentSwitchItem) -> Self {
        match switch {
            AgentSwitchItem::RunCommands => Self::RunCommands,
            AgentSwitchItem::ReadFiles => Self::ReadFiles,
            AgentSwitchItem::WriteFiles => Self::WriteFiles,
            AgentSwitchItem::InteractiveShells => Self::InteractiveShells,
            AgentSwitchItem::ApproveInApp => Self::ApproveInApp,
        }
    }
}

/// One box the person ticked or unticked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentChangeItem {
    pub switch: AgentSwitchItem,
    pub on: bool,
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

/// What holds for every agent (ADR-039), as the person's file says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentRulesItem {
    /// Nothing runs, is written or typed, whatever each server says.
    pub read_only: bool,
    /// The person approves every write, on every server, container and pod.
    pub approve_every_write: bool,
    /// How long a call waits for the person's answer.
    pub approval_wait_seconds: u32,
    /// The shortest and the longest wait the file may say.
    pub shortest_wait_seconds: u32,
    pub longest_wait_seconds: u32,
    /// A notification says that a call waits while no window has the focus.
    pub approval_notice: bool,
}

impl From<AgentRules> for AgentRulesItem {
    fn from(rules: AgentRules) -> Self {
        Self {
            read_only: rules.read_only,
            approve_every_write: rules.approve_every_write,
            approval_wait_seconds: rules.approval_wait_seconds,
            shortest_wait_seconds: *APPROVAL_WAIT_SECONDS.start(),
            longest_wait_seconds: *APPROVAL_WAIT_SECONDS.end(),
            approval_notice: rules.approval_notice,
        }
    }
}

/// One of them, set to a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AgentRuleItem {
    ReadOnly { on: bool },
    ApproveEveryWrite { on: bool },
    ApprovalWaitSeconds { seconds: u32 },
    ApprovalNotice { on: bool },
}

impl From<AgentRuleItem> for AgentRule {
    fn from(rule: AgentRuleItem) -> Self {
        match rule {
            AgentRuleItem::ReadOnly { on } => Self::ReadOnly(on),
            AgentRuleItem::ApproveEveryWrite { on } => Self::ApproveEveryWrite(on),
            AgentRuleItem::ApprovalWaitSeconds { seconds } => Self::ApprovalWaitSeconds(seconds),
            AgentRuleItem::ApprovalNotice { on } => Self::ApprovalNotice(on),
        }
    }
}

/// What holds for every agent was set, on the page or from a waiting call: every window reads it
/// again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct AgentRulesChanged;

/// Every server and cluster entry, and why the person's file does not load, when it does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentServersItem {
    /// What holds for every agent.
    pub rules: AgentRulesItem,
    /// Agents may propose new connections (ADR-035): the person's `propose_connections`.
    pub propose_connections: bool,
    pub servers: Vec<AgentServerItem>,
    pub clusters: Vec<AgentClusterItem>,
    /// Access given where there is no server (ADR-040).
    pub left: Vec<LeftAccessItem>,
    pub problem: Option<String>,
}

/// Which of the two a path of agent access is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LeftKindItem {
    Server,
    Cluster,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LeftPlaceItem {
    /// Its folder is read, and there is no such server.
    NoServer,
    /// Its folder cannot be read now: the server may still be there.
    Unavailable,
}

/// Agent access given at a path with no server. The page sends back the one the person removes as
/// it was shown it; the core removes it only if it is still exactly so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LeftAccessItem {
    pub kind: LeftKindItem,
    /// Its team folder's root; `null` for a personal one.
    pub folder: Option<String>,
    pub id: String,
    /// On the server itself, or in the cluster's pods.
    pub access: AgentAccessItem,
    pub containers: AgentAccessItem,
    pub place: LeftPlaceItem,
}

impl From<LeftAccess> for LeftAccessItem {
    fn from(left: LeftAccess) -> Self {
        Self {
            kind: match &left.path {
                ItemPath::Server(_) => LeftKindItem::Server,
                ItemPath::Cluster(_) => LeftKindItem::Cluster,
            },
            folder: left
                .path
                .folder()
                .map(|folder| folder.as_path().display().to_string()),
            id: left.path.id().to_owned(),
            access: left.access.into(),
            containers: left.containers.into(),
            place: match left.place {
                LeftPlace::NoServer => LeftPlaceItem::NoServer,
                LeftPlace::Unavailable => LeftPlaceItem::Unavailable,
            },
        }
    }
}

impl From<LeftAccessItem> for LeftAccess {
    fn from(item: LeftAccessItem) -> Self {
        Self {
            path: match item.kind {
                LeftKindItem::Server => ItemPath::Server(key_of(item.folder, item.id)),
                LeftKindItem::Cluster => ItemPath::Cluster(ClusterKey {
                    folder: folder_of(item.folder),
                    id: item.id,
                }),
            },
            access: item.access.into(),
            containers: item.containers.into(),
            place: match item.place {
                LeftPlaceItem::NoServer => LeftPlace::NoServer,
                LeftPlaceItem::Unavailable => LeftPlace::Unavailable,
            },
        }
    }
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
    /// The person cleared the record of calls (ADR-038): what stays of the ones that went.
    ClearAudit,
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
            AuditAction::ClearAudit => Self::ClearAudit,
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
            AuditToolItem::ClearAudit => Self::ClearAudit,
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

/// Calls that a clearing deletes, or deleted: how many, and when the oldest and the newest ended,
/// in milliseconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditClearedItem {
    pub count: u32,
    pub oldest_ms: f64,
    pub newest_ms: f64,
}

impl From<AuditCleared> for AuditClearedItem {
    fn from(cleared: AuditCleared) -> Self {
        Self {
            count: u32::try_from(cleared.count).unwrap_or(u32::MAX),
            oldest_ms: milliseconds(cleared.oldest),
            newest_ms: milliseconds(cleared.newest),
        }
    }
}

/// What clearing the record of calls would delete now, and the sequence of the last call
/// counted: a call recorded after it stays.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditClearableItem {
    pub what: AuditClearedItem,
    pub up_to: u32,
}

impl From<AuditClearable> for AuditClearableItem {
    fn from(clearable: AuditClearable) -> Self {
        Self {
            what: clearable.what.into(),
            up_to: u32::try_from(clearable.up_to).unwrap_or(u32::MAX),
        }
    }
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
    /// The run of the MCP server it came to; none for one recorded before it was kept and for what
    /// the person did in the app.
    pub session: Option<String>,
    /// How long the call took, in milliseconds; none as `session` is.
    pub duration_ms: Option<u32>,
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
    /// What went, for the record of a clearing; none for any other.
    pub cleared: Option<AuditClearedItem>,
}

impl From<AuditRecord> for AuditEntryItem {
    fn from(record: AuditRecord) -> Self {
        let entry = record.entry;
        Self {
            sequence: u32::try_from(record.sequence).unwrap_or(u32::MAX),
            at_ms: milliseconds(entry.at),
            client: entry.client,
            session: entry.session,
            duration_ms: entry
                .duration
                .map(|took| u32::try_from(took.as_millis()).unwrap_or(u32::MAX)),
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
            cleared: record.cleared.map(Into::into),
        }
    }
}

/// Milliseconds since the Unix epoch.
fn milliseconds(at: SystemTime) -> f64 {
    at.duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as f64)
        .unwrap_or(0.0)
}

/// What the audit view shows of the audit at once, and how many entries the filter keeps in
/// all, whatever `older_than` and `limit` say.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditPageItem {
    pub entries: Vec<AuditEntryItem>,
    pub total: u32,
}

/// One run of the MCP server, from its calls.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditSessionItem {
    pub session: String,
    pub client: String,
    /// When its first call came and its last one ended, in milliseconds since the Unix epoch.
    pub started_ms: f64,
    pub last_call_ms: f64,
    pub calls: u32,
    pub refused: u32,
    pub failed: u32,
}

impl From<AuditSession> for AuditSessionItem {
    fn from(session: AuditSession) -> Self {
        let count = |calls: u64| u32::try_from(calls).unwrap_or(u32::MAX);
        Self {
            session: session.session,
            client: session.client,
            started_ms: milliseconds(session.started),
            last_call_ms: milliseconds(session.last_call),
            calls: count(session.calls),
            refused: count(session.refused),
            failed: count(session.failed),
        }
    }
}

/// The kind of file the audit is exported to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AuditFormatItem {
    Csv,
    Json,
}

impl From<AuditFormatItem> for AuditFormat {
    fn from(format: AuditFormatItem) -> Self {
        match format {
            AuditFormatItem::Csv => Self::Csv,
            AuditFormatItem::Json => Self::Json,
        }
    }
}

/// An export that was written: how many entries, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditExportedItem {
    pub count: u32,
    pub file: String,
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
    /// Only calls of this run of the MCP server.
    pub session: Option<String>,
    /// Only calls whose request, message, server or cluster entry contains this text, ignoring
    /// case; `%` and `_` are only themselves.
    pub search: Option<String>,
    /// Only calls recorded before the one with this sequence: the page after the one that
    /// ended with it.
    pub older_than: Option<u32>,
    /// Leaves out the records of the person's clearings, which are not calls.
    pub calls_only: bool,
    pub limit: u32,
}

impl From<AuditFilterItem> for AuditQuery {
    fn from(filter: AuditFilterItem) -> Self {
        let named = |item: AuditConnectionItem| ConnectionRef {
            folder: item.folder.map(PathBuf::from),
            id: item.id,
        };
        Self {
            connection: filter.connection.map(named),
            cluster: filter.cluster.map(named),
            action: filter.tool.map(Into::into),
            outcome: filter.outcome.map(Into::into),
            session: filter.session,
            search: filter.search,
            older_than: filter.older_than.map(u64::from),
            calls_only: filter.calls_only,
            limit: usize::try_from(filter.limit).unwrap_or(usize::MAX),
        }
    }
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
        rules: servers.rules.into(),
        propose_connections: core.agents_may_propose(),
        servers: servers.servers.into_iter().map(Into::into).collect(),
        clusters: servers.clusters.into_iter().map(Into::into).collect(),
        left: core.access_left().into_iter().map(Into::into).collect(),
        problem: servers.problem,
    })
}

/// Removes, as the person asked, agent access given where there is no server, and the password
/// saved at its path; what was done about the password.
#[command]
pub async fn remove_left_access(
    shown: LeftAccessItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<LeftPasswordItem> {
    let sessions = sessions(&state)?;
    let cleared = sessions.reloaded_core()?.remove_left_access(&shown.into());
    sessions.reloaded_core()?;
    Ok(cleared
        .map_err(crate::refusals::left_access_error)?
        .password
        .into())
}

/// Turns one thing on or off for agents on a server, in its containers or in a cluster entry's
/// pods. Only that change is sent, never what the page shows of the rest, which may be old
/// (SSH-368). `confirmed_twice` says the person answered the page's two questions about it for a
/// guarded one; without it the core refuses what needs them.
#[command]
pub async fn change_agent_access(
    target: AgentTargetItem,
    change: AgentChangeItem,
    confirmed_twice: bool,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let sessions = sessions(&state)?;
    let confirmation = if confirmed_twice {
        GuardedConfirmation::GivenTwice
    } else {
        GuardedConfirmation::NotGiven
    };
    let change = AgentChange {
        switch: change.switch.into(),
        on: change.on,
    };
    let result =
        sessions
            .reloaded_core()?
            .change_agent_access(&target.into(), change, confirmation);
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

/// Sets one of what holds for every agent (ADR-039), at once. `confirmed_twice` says the person
/// answered the page's two questions; without it the core refuses to turn read-only, or asking
/// before every write, off where that loosens a guarded server or cluster.
#[command]
pub async fn set_agent_rule(
    rule: AgentRuleItem,
    confirmed_twice: bool,
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let sessions = sessions(&state)?;
    let confirmation = if confirmed_twice {
        GuardedConfirmation::GivenTwice
    } else {
        GuardedConfirmation::NotGiven
    };
    let result = sessions
        .reloaded_core()?
        .set_agent_rule(rule.into(), confirmation);
    sessions.reloaded_core()?;
    let _ = AgentRulesChanged.emit(&app);
    result.map_err(|error| crate::reasons::not_saved(crate::reasons::agent_access(error)))
}

/// The latest audit entries the filter keeps, the latest first, from before `older_than`, and
/// how many it keeps in all.
#[command]
pub async fn agent_audit(
    filter: AuditFilterItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<AuditPageItem> {
    let page = sessions(&state)?
        .core()
        .agent_audit(filter.into())
        .await
        .map_err(|error| crate::reasons::unreadable(crate::reasons::store(error)))?;
    Ok(AuditPageItem {
        entries: page.records.into_iter().map(Into::into).collect(),
        total: u32::try_from(page.total).unwrap_or(u32::MAX),
    })
}

/// The `limit` latest runs of the MCP server, the one that called last first.
#[command]
pub async fn agent_audit_sessions(
    limit: u32,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<AuditSessionItem>> {
    let found = sessions(&state)?
        .core()
        .agent_audit_sessions(usize::try_from(limit).unwrap_or(usize::MAX))
        .await
        .map_err(|error| crate::reasons::unreadable(crate::reasons::store(error)))?;
    Ok(found.into_iter().map(Into::into).collect())
}

/// Writes every audit entry the filter keeps to `path` (`~/` is the home folder), replacing a
/// file that is there: the person chose it, in the page's dialog.
#[command]
pub async fn export_agent_audit(
    filter: AuditFilterItem,
    format: AuditFormatItem,
    path: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<AuditExportedItem> {
    let file = spelaionssh_config::expand_home(path.trim());
    let file = std::path::absolute(&file).unwrap_or(file);
    let count = sessions(&state)?
        .core()
        .export_agent_audit(filter.into(), format.into(), &file)
        .await
        .map_err(|error| match error {
            AuditExportError::Store(error) => {
                crate::reasons::unreadable(crate::reasons::store(error))
            }
            AuditExportError::Io { file, source } => {
                crate::reasons::not_saved(crate::reasons::io(&file, &source))
            }
        })?;
    Ok(AuditExportedItem {
        count: u32::try_from(count).unwrap_or(u32::MAX),
        file: file.display().to_string(),
    })
}

/// What clearing the record of calls would delete now (ADR-038), for the page's dialog; none when
/// there is nothing to clear.
#[command]
pub async fn agent_audit_clearable(
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Option<AuditClearableItem>> {
    let clearable = sessions(&state)?
        .core()
        .agent_audit_clearable()
        .await
        .map_err(|error| crate::reasons::unreadable(crate::reasons::store(error)))?;
    Ok(clearable.map(Into::into))
}

/// Deletes the calls recorded up to `up_to`, the last one the person was told of, and leaves a
/// record of it: both, or neither.
#[command]
pub async fn clear_agent_audit(up_to: u32, state: State<'_, Option<Sessions>>) -> CmdResult<()> {
    sessions(&state)?
        .core()
        .clear_agent_audit(u64::from(up_to))
        .await
        .map_err(|error| crate::reasons::not_saved(crate::reasons::store(error)))?;
    Ok(())
}
