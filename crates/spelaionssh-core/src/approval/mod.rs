//! Approval in the app (ADR-034): on a server where the person turned `approve_in_app` on,
//! every `run_command`, `write_file` and `send_input` of an agent waits for the person to
//! approve it in a running SpelaionSSH. Reading, opening and closing a shell are not asked.
//!
//! - **The core of `spelaionssh mcp` decides and records.** It asks through the app's local
//!   endpoint ([`ask`]), audits the request and the answer before the result, and runs the call
//!   only when the person approved this very request while it was still open. The app
//!   ([`app`]) only shows the question and carries the answer back.
//! - **The channel carries only "may this call run" and approve or refuse.** Never a host key,
//!   a passphrase or any other question of `Interaction`: the MCP server's `Interaction` still
//!   refuses every one.
//! - **No app, no approval.** No key, no endpoint, an endpoint that does not prove the key, no
//!   answer within [`ApprovalLimits::answer_within`] (two minutes), the app closing, the call
//!   withdrawn, a second request on the same server, an answer not sealed on this connection or
//!   bound to another request: each refuses the call, and nothing runs.
//! - **Nothing is approved for a while or for a pattern.** Each call asks again.

mod app;
mod ask;
mod endpoint;
mod wire;

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use spelaionssh_config::ConnectionKey;
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome};

use crate::Core;
use crate::agents::{AgentError, AuditLog, connection_ref};

pub use app::{ApprovalEnded, ApprovalEndpoint, ApprovalNotice, ApprovalNotices, NotWaiting};
pub use ask::Withdrawal;
pub use endpoint::{EndpointAddress, EndpointError};

/// A request's id: 128 random bits, as 32 hex digits, made by `spelaionssh mcp` for each call.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ApprovalId(String);

impl ApprovalId {
    /// `text` as an id, when it has an id's form.
    pub fn parse(text: &str) -> Option<Self> {
        wire::is_id(text).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ApprovalId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Exactly what would run or be sent, as the person sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum ApprovalCall {
    /// A command line, run by the account's shell.
    RunCommand { command: String },
    /// A file's whole new content: its path and size.
    WriteFile { path: String, bytes: u64 },
    /// Text and keys typed into the agent's shell, with that shell's screen as it is: the
    /// approval holds for that screen only.
    SendInput {
        shell: String,
        text: String,
        keys: Vec<String>,
        /// The screen's lines, as `read_screen` returns them: data from the server.
        screen: Vec<String>,
    },
}

/// A call that waits for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub id: ApprovalId,
    pub connection: ConnectionKey,
    /// The server's name as the person sees it.
    pub server_name: String,
    /// The agent's client, as it named itself.
    pub client: String,
    pub call: ApprovalCall,
}

/// The person's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalAnswer {
    Approve,
    Refuse,
}

/// How long `spelaionssh mcp` waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalLimits {
    /// For the person's answer (two minutes, ADR-034); then the call is refused.
    pub answer_within: Duration,
    /// For the app to take the connection and prove the key.
    pub connect_within: Duration,
}

impl Default for ApprovalLimits {
    fn default() -> Self {
        Self {
            answer_within: Duration::from_secs(120),
            connect_within: Duration::from_secs(5),
        }
    }
}

/// Why a call that needed the person's approval did not get it. Nothing ran for any of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotApproved {
    /// No SpelaionSSH runs for this personal folder (no key, nothing at the endpoint).
    NoApp,
    /// The person refused it.
    Refused,
    /// The person did not answer in time.
    TimedOut,
    /// The agent's client withdrew the call before the person answered.
    Withdrawn,
    /// The app closed, or its connection broke, before the person answered.
    AppClosed,
    /// Another call on the same server is waiting for the person.
    Waiting,
    /// Whatever answered at the endpoint did not prove it holds the app's key: nothing of the
    /// call was sent to it.
    Unproven,
    /// An answer not sealed on this connection, or bound to another request.
    Untrusted,
    /// The call is too long to show the person.
    TooLong,
    /// The shell's screen changed before the person answered: the input was not sent.
    ScreenChanged,
}

impl NotApproved {
    /// What the agent reads, after "the person's approval in SpelaionSSH is needed for … on
    /// {server}".
    fn said(self, limits: ApprovalLimits) -> String {
        match self {
            NotApproved::NoApp => "no SpelaionSSH is running to ask: open SpelaionSSH to approve \
                                   agents' commands on this server, then call again"
                .to_owned(),
            NotApproved::Refused => "the person refused it in SpelaionSSH".to_owned(),
            NotApproved::TimedOut => format!(
                "the person did not answer within {}: call again when they can answer",
                spoken(limits.answer_within)
            ),
            NotApproved::Withdrawn => {
                "the call was withdrawn before the person answered".to_owned()
            }
            NotApproved::AppClosed => "SpelaionSSH closed before the person answered: open it and \
                                       call again"
                .to_owned(),
            NotApproved::Waiting => "another call on this server is waiting for the person's \
                                     answer: call again once it is answered"
                .to_owned(),
            NotApproved::Unproven => {
                "the program at SpelaionSSH's approval endpoint did not prove \
                                      it is SpelaionSSH, so nothing was sent to it: the person \
                                      checks which program holds it"
                    .to_owned()
            }
            NotApproved::Untrusted => "the answer could not be trusted as the person's".to_owned(),
            NotApproved::TooLong => {
                "it is too long to show the person: send it in smaller parts".to_owned()
            }
            NotApproved::ScreenChanged => "the shell's screen changed before the person answered, \
                                           so the input was not sent: read_screen, and send it \
                                           again to ask anew"
                .to_owned(),
        }
    }

    /// What the audit keeps of the answer, and who gave it.
    fn audited(self, limits: ApprovalLimits) -> String {
        match self {
            NotApproved::NoApp => "not approved: no SpelaionSSH was running to ask".to_owned(),
            NotApproved::Refused => "refused by the person in SpelaionSSH".to_owned(),
            NotApproved::TimedOut => format!(
                "not approved: the person did not answer within {}",
                spoken(limits.answer_within)
            ),
            NotApproved::Withdrawn => {
                "withdrawn by the agent's client before the person answered".to_owned()
            }
            NotApproved::AppClosed => {
                "not approved: SpelaionSSH closed before the person answered".to_owned()
            }
            NotApproved::Waiting => {
                "not asked: another call on this server was waiting for the person".to_owned()
            }
            NotApproved::Unproven => {
                "not asked: the approval endpoint did not prove it holds the key".to_owned()
            }
            NotApproved::Untrusted => {
                "not approved: an answer not sealed for this request".to_owned()
            }
            NotApproved::TooLong => "not asked: too long to show the person".to_owned(),
            NotApproved::ScreenChanged => {
                "approved by the person in SpelaionSSH, then not sent: the shell's screen had \
                 changed"
                    .to_owned()
            }
        }
    }
}

fn spoken(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 60 && seconds.is_multiple_of(60) {
        match seconds / 60 {
            1 => "1 minute".to_owned(),
            minutes => format!("{minutes} minutes"),
        }
    } else if seconds >= 1 {
        format!("{seconds} seconds")
    } else {
        format!("{} milliseconds", duration.as_millis())
    }
}

/// The servers with a call waiting for the person in this core, and how long a call waits.
#[derive(Debug, Default)]
pub(crate) struct Approvals {
    waiting: Mutex<BTreeSet<ConnectionKey>>,
    limits: Mutex<Option<ApprovalLimits>>,
}

impl Approvals {
    fn limits(&self) -> ApprovalLimits {
        self.limits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .unwrap_or_default()
    }

    /// Holds `connection` while its call waits, or `None` when another call holds it.
    fn hold(&self, connection: &ConnectionKey) -> Option<Held<'_>> {
        let mut waiting = self
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        waiting.insert(connection.clone()).then(|| Held {
            approvals: self,
            connection: connection.clone(),
        })
    }
}

struct Held<'a> {
    approvals: &'a Approvals,
    connection: ConnectionKey,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.approvals
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.connection);
    }
}

/// One call to ask about, with what its audit entry says of it.
pub(crate) struct Asking {
    pub(crate) client: String,
    pub(crate) connection: ConnectionKey,
    pub(crate) server_name: String,
    pub(crate) action: AuditAction,
    /// The call's request, as its own audit entry says it.
    pub(crate) request: String,
    pub(crate) call: ApprovalCall,
}

impl Core {
    /// How long a call waits for the person's approval (tests set short ones).
    pub fn set_approval_limits(&self, limits: ApprovalLimits) {
        *self
            .approvals()
            .limits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(limits);
    }

    /// Asks the person, through the running app, whether `asking` may run, and audits the
    /// request and its answer before returning. `Ok` only for the person's approval of this
    /// call, while it is still open; every other end is [`AgentError::NotApproved`]. One call
    /// at a time per server: a second one is refused at once.
    pub(crate) async fn agent_approval(
        &self,
        audit: &dyn AuditLog,
        asking: Asking,
        withdrawal: &mut Withdrawal,
    ) -> Result<(), AgentError> {
        let started = Instant::now();
        let limits = self.approvals().limits();
        let personal = self.with_config(|config| config.personal_folder().to_path_buf());
        let answer = match self.approvals().hold(&asking.connection) {
            None => Err(NotApproved::Waiting),
            Some(held) => {
                let request =
                    wire::new_id()
                        .map_err(|_| NotApproved::NoApp)
                        .map(|id| wire::WireRequest {
                            id,
                            connection: asking.connection.id.to_string(),
                            folder: asking
                                .connection
                                .folder
                                .as_ref()
                                .map(|root| root.as_path().display().to_string()),
                            server_name: asking.server_name.clone(),
                            client: asking.client.clone(),
                            call: asking.call.clone(),
                        });
                let answer = match request {
                    Ok(request) => ask::ask(&personal, request, limits, withdrawal).await,
                    Err(why) => Err(why),
                };
                drop(held);
                answer
            }
        };
        self.audit_approval(audit, started, &asking, answer.map_err(|why| (why, limits)))
            .await?;
        answer.map_err(|why| AgentError::NotApproved {
            id: asking.connection.id.to_string(),
            why: why.said(limits),
        })
    }

    /// Records the approval's answer: approved, or why not, with the call it was for, and how
    /// long it was asked for, since `started`.
    pub(crate) async fn audit_approval(
        &self,
        audit: &dyn AuditLog,
        started: Instant,
        asking: &Asking,
        answer: Result<(), (NotApproved, ApprovalLimits)>,
    ) -> Result<(), AgentError> {
        let (outcome, message) = match answer {
            Ok(()) => (
                AuditOutcome::Done,
                "approved by the person in SpelaionSSH".to_owned(),
            ),
            Err((why, limits)) => (AuditOutcome::Refused, why.audited(limits)),
        };
        audit
            .append(AuditEntry {
                connection: Some(connection_ref(&asking.connection)),
                request: format!("{}: {}", tool_of(asking.action), asking.request),
                message,
                ..self.audit_entry(started, &asking.client, AuditAction::ApproveInApp, outcome)
            })
            .await
            .map_err(|message| AgentError::NotAudited { message })
    }

    /// Refuses a call whose approval no longer holds (its shell's screen changed): audited as
    /// the approval's end.
    pub(crate) fn not_approved(&self, connection: &ConnectionKey, why: NotApproved) -> AgentError {
        AgentError::NotApproved {
            id: connection.id.to_string(),
            why: why.said(self.approvals().limits()),
        }
    }
}

fn tool_of(action: AuditAction) -> &'static str {
    match action {
        AuditAction::RunCommand => "run_command",
        AuditAction::WriteFile => "write_file",
        AuditAction::SendInput => "send_input",
        AuditAction::ListConnections
        | AuditAction::ListDirectory
        | AuditAction::ReadFile
        | AuditAction::ListContainers
        | AuditAction::ListPods
        | AuditAction::ProposeConnections
        | AuditAction::AnswerProposal
        | AuditAction::OpenShell
        | AuditAction::ReadScreen
        | AuditAction::CloseShell
        | AuditAction::ApproveInApp
        | AuditAction::UnknownTool
        | AuditAction::ClearAudit => "a call",
    }
}

#[cfg(test)]
mod tests;
