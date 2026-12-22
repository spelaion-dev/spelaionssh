//! The audit (ADR-011, ADR-013, MCP-5): one entry per call of an agent, allowed or refused,
//! appended before its result is returned. Entries are never changed, and never deleted but all
//! at once by the person's clearing, whose record stays (ADR-038): the table refuses anything
//! else itself, whoever asks. Never a secret, never a session's output: what an entry holds is
//! what the agent asked and how it ended, as the core describes it.

use std::time::{Duration, SystemTime};

use crate::recent::ConnectionRef;

/// What an agent asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditAction {
    ListConnections,
    RunCommand,
    ListDirectory,
    ReadFile,
    WriteFile,
    /// The containers of a host (CONT-12).
    ListContainers,
    /// The pods of a cluster entry (CONT-12).
    ListPods,
    /// An agent proposed new connections (ADR-035).
    ProposeConnections,
    /// The person accepted or refused a proposal, in the app (ADR-035).
    AnswerProposal,
    /// An agent opened a shell of its own on a server (ADR-028).
    OpenShell,
    /// An agent typed into its shell (ADR-028): the size and keys, its text only when it came
    /// back on the screen.
    SendInput,
    /// An agent read its shell's screen (ADR-028).
    ReadScreen,
    /// An agent closed its shell (ADR-028).
    CloseShell,
    /// The person was asked in the app whether an agent's call may run, and how it ended
    /// (ADR-034): approved, refused, not answered in time, withdrawn, or not asked.
    ApproveInApp,
    /// An agent called a tool that does not exist (ADR-036). The name it used is never kept.
    UnknownTool,
    /// The person cleared the audit, in the app (ADR-038): the record that stays of the entries
    /// that went. Not a call; only [`Store::clear_audit`](crate::Store::clear_audit) writes it.
    ClearAudit,
}

impl AuditAction {
    /// Its name, as the file keeps it: the same in every language and version.
    pub fn as_text(self) -> &'static str {
        match self {
            AuditAction::ListConnections => "list_connections",
            AuditAction::RunCommand => "run_command",
            AuditAction::ListDirectory => "list_directory",
            AuditAction::ReadFile => "read_file",
            AuditAction::WriteFile => "write_file",
            AuditAction::ListContainers => "list_containers",
            AuditAction::ListPods => "list_pods",
            AuditAction::ProposeConnections => "propose_connections",
            AuditAction::AnswerProposal => "answer_proposal",
            AuditAction::OpenShell => "open_shell",
            AuditAction::SendInput => "send_input",
            AuditAction::ReadScreen => "read_screen",
            AuditAction::CloseShell => "close_shell",
            AuditAction::ApproveInApp => "approve_in_app",
            AuditAction::UnknownTool => "unknown_tool",
            AuditAction::ClearAudit => "clear_audit",
        }
    }

    pub(crate) fn from_text(text: &str) -> Option<Self> {
        [
            AuditAction::ListConnections,
            AuditAction::RunCommand,
            AuditAction::ListDirectory,
            AuditAction::ReadFile,
            AuditAction::WriteFile,
            AuditAction::ListContainers,
            AuditAction::ListPods,
            AuditAction::ProposeConnections,
            AuditAction::AnswerProposal,
            AuditAction::OpenShell,
            AuditAction::SendInput,
            AuditAction::ReadScreen,
            AuditAction::CloseShell,
            AuditAction::ApproveInApp,
            AuditAction::UnknownTool,
            AuditAction::ClearAudit,
        ]
        .into_iter()
        .find(|action| action.as_text() == text)
    }
}

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditOutcome {
    /// It ran, and gave its result.
    Done,
    /// It was allowed, and failed (the server could not be reached, a file was not there).
    Failed,
    /// It was refused before anything ran: not visible to agents, a capability not turned
    /// on, a folder not trusted.
    Refused,
}

impl AuditOutcome {
    /// Its name, as the file keeps it: the same in every language and version.
    pub fn as_text(self) -> &'static str {
        match self {
            AuditOutcome::Done => "done",
            AuditOutcome::Failed => "failed",
            AuditOutcome::Refused => "refused",
        }
    }

    pub(crate) fn from_text(text: &str) -> Option<Self> {
        [
            AuditOutcome::Done,
            AuditOutcome::Failed,
            AuditOutcome::Refused,
        ]
        .into_iter()
        .find(|outcome| outcome.as_text() == text)
    }
}

/// One call of an agent, as it is appended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub at: SystemTime,
    /// The agent's client, as it named itself (`codex-cli 0.146`).
    pub client: String,
    /// Which run of the MCP server the call came to: an id of the core's own, the same for
    /// every call of one process. `None` for what the person did in the app, and for an entry
    /// written before it was kept.
    pub session: Option<String>,
    /// How long the call took, from when it came until this entry was written, right before its
    /// result: kept to the millisecond. `None` as `session` is.
    pub duration: Option<Duration>,
    /// The connection it was about, or the host of the container it ran in; none for a call
    /// about none (listing connections) or about a cluster entry.
    pub connection: Option<ConnectionRef>,
    /// The cluster entry it was about (its folder, and its id under `clusters/`); at most one
    /// of `connection` and `cluster`.
    pub cluster: Option<ConnectionRef>,
    /// The container or pod it ran in, in the core's words (`container web-1`); none for a
    /// call on a server itself, or a listing.
    pub inside: Option<String>,
    /// The proposal of connections it was about (ADR-035): the agent's call that made it, or
    /// the person's answer to it. Set by the store when it records the proposal.
    pub proposal: Option<crate::ProposalId>,
    pub action: AuditAction,
    /// What it asked: the command line, the path. As the agent sent it.
    pub request: String,
    pub outcome: AuditOutcome,
    /// Why it was refused or failed, or what it gave (an exit status, a size): the core's own
    /// words, never a secret and never what a server printed.
    pub message: String,
}

/// An entry as read back, with its place in the order they were appended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecord {
    /// Counted from 1, in the order entries were appended by every process.
    pub sequence: u64,
    pub entry: AuditEntry,
    /// What went, for the record of a clearing ([`AuditAction::ClearAudit`]); none for any other.
    pub cleared: Option<AuditCleared>,
}

/// Entries that a clearing deletes, or deleted (ADR-038). Never the record of a clearing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditCleared {
    /// At least one.
    pub count: u64,
    /// When the oldest and the newest of them ended.
    pub oldest: SystemTime,
    pub newest: SystemTime,
}

/// What a clearing asked for now would delete, to say it to the person before they answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditClearable {
    pub what: AuditCleared,
    /// The sequence of the last entry counted: what [`Store::clear_audit`](crate::Store::clear_audit)
    /// takes, so an entry appended after this count stays.
    pub up_to: u64,
}

/// A page of the audit, and how many entries its filters keep in all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditPage {
    /// The latest first.
    pub records: Vec<AuditRecord>,
    /// Every entry the filters keep, the ones of other pages too: neither `older_than` nor
    /// `limit` counts. Read at the same moment as `records`.
    pub total: u64,
}

/// One run of the MCP server, from the entries of its calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditSession {
    pub session: String,
    /// The agent's client, as it named itself.
    pub client: String,
    /// When its first call came.
    pub started: SystemTime,
    /// When its last call ended.
    pub last_call: SystemTime,
    /// Its calls: every entry but the person's answers in the app ([`AuditAction::ApproveInApp`]),
    /// which are not calls of the agent.
    pub calls: u64,
    pub refused: u64,
    pub failed: u64,
}

/// Which audit entries to read: the latest `limit` of those that match every filter given,
/// and that were appended before `older_than`, when it is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditQuery {
    /// Only the calls about this connection, or in its containers.
    pub connection: Option<ConnectionRef>,
    /// Only the calls about this cluster entry.
    pub cluster: Option<ConnectionRef>,
    /// Only the calls of this tool.
    pub action: Option<AuditAction>,
    /// Only the calls that ended so.
    pub outcome: Option<AuditOutcome>,
    /// Only the calls of this run of the MCP server ([`AuditEntry::session`]).
    pub session: Option<String>,
    /// Only the calls whose request, message, server or cluster entry contains this text,
    /// ignoring ASCII case. `%` and `_` are only themselves.
    pub search: Option<String>,
    /// Only the calls appended before the one with this sequence: the next page after a page
    /// that ended with it. Stable while another process keeps appending, since a sequence is
    /// never given again.
    pub older_than: Option<u64>,
    /// Leaves out the records of the person's clearings ([`AuditAction::ClearAudit`]), which are
    /// not calls.
    pub calls_only: bool,
    pub limit: usize,
}

impl AuditQuery {
    /// The `limit` latest entries, of every connection, tool and outcome.
    pub fn latest(limit: usize) -> Self {
        Self {
            connection: None,
            cluster: None,
            action: None,
            outcome: None,
            session: None,
            search: None,
            older_than: None,
            calls_only: false,
            limit,
        }
    }
}
