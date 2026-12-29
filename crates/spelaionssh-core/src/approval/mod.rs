//! Approval in the app (ADR-034, ADR-039): on a server where the person turned `approve_in_app`
//! on, and everywhere when they turned `approve_every_write` on, in containers and pods too,
//! every call of an agent that runs, writes or types waits for the person to approve it in a
//! running SpelaionSSH. Reading, opening and closing a shell are not asked.
//!
//! - **The core of `spelaionssh mcp` decides and records.** It asks through the app's local
//!   endpoint ([`ask`]), audits the request and the answer before the result, and runs the call
//!   only when the person approved this very request while it was still open. The app
//!   ([`app`]) only shows the question and carries the answer back.
//! - **The channel carries only "may this call run" and approve or refuse.** Never a host key,
//!   a passphrase or any other question of `Interaction`: the MCP server's `Interaction` still
//!   refuses every one.
//! - **No app, no approval.** No key, no endpoint, an endpoint that does not prove the key, no
//!   answer within the person's `approval_wait_seconds`, the app closing, the call withdrawn, a
//!   second request on the same server or cluster entry, more than [`MOST_WAITING`] at once, an
//!   answer not sealed on this connection or bound to another request: each refuses the call,
//!   and nothing runs.
//! - **Nothing is approved for a while or for a pattern.** Each call asks again.

mod app;
mod ask;
mod endpoint;
mod wire;

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use spelaionssh_config::{AgentRule, AgentsWriteError, ClusterKey, ConnectionKey};
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome};

use crate::Core;
use crate::agents::{AgentError, AuditLog, ConnectionRef, connection_ref};
use crate::agents_inside::{cluster_ref, container_place, containers_of, pod_place, pods_of};
use crate::containers::ContainerEngine;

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

/// Where the call would run or write, as the person is told it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum ApprovalTarget {
    /// A server itself.
    Server {
        connection: ConnectionKey,
        /// The server's name as the person sees it.
        name: String,
    },
    /// A container of a server's Docker or Podman.
    Container {
        connection: ConnectionKey,
        /// The server's name as the person sees it.
        name: String,
        /// The engine the agent named; `None`: the server's first, Docker then Podman.
        engine: Option<ContainerEngine>,
        container: String,
    },
    /// A pod of a cluster entry.
    Pod {
        cluster: ClusterKey,
        /// The cluster entry's name as the person sees it.
        name: String,
        pod: String,
        /// Which of the pod's containers; `None`: its default one.
        container: Option<String>,
    },
}

/// What one call at a time waits on: a server, its containers with it, or a cluster entry.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum OneAtATime {
    Server(ConnectionKey),
    Cluster(ClusterKey),
}

impl ApprovalTarget {
    pub(crate) fn one_at_a_time(&self) -> OneAtATime {
        match self {
            ApprovalTarget::Server { connection, .. }
            | ApprovalTarget::Container { connection, .. } => {
                OneAtATime::Server(connection.clone())
            }
            ApprovalTarget::Pod { cluster, .. } => OneAtATime::Cluster(cluster.clone()),
        }
    }

    /// The name of the server or the cluster entry, as the person sees it.
    pub fn name(&self) -> &str {
        match self {
            ApprovalTarget::Server { name, .. }
            | ApprovalTarget::Container { name, .. }
            | ApprovalTarget::Pod { name, .. } => name,
        }
    }

    /// How a refusal names it.
    fn said(&self) -> String {
        match self {
            ApprovalTarget::Server { connection, .. } => connection.id.to_string(),
            ApprovalTarget::Container { connection, .. } => containers_of(connection),
            ApprovalTarget::Pod { cluster, .. } => pods_of(cluster),
        }
    }

    /// The connection, the cluster entry and the place inside, as the audit names them.
    fn audited(&self) -> (Option<ConnectionRef>, Option<ConnectionRef>, Option<String>) {
        match self {
            ApprovalTarget::Server { connection, .. } => {
                (Some(connection_ref(connection)), None, None)
            }
            ApprovalTarget::Container {
                connection,
                container,
                ..
            } => (
                Some(connection_ref(connection)),
                None,
                Some(container_place(container)),
            ),
            ApprovalTarget::Pod {
                cluster,
                pod,
                container,
                ..
            } => (
                None,
                Some(cluster_ref(cluster)),
                Some(pod_place(pod, container.as_deref())),
            ),
        }
    }
}

/// A call that waits for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub id: ApprovalId,
    pub target: ApprovalTarget,
    /// The agent's client, as it named itself.
    pub client: String,
    pub call: ApprovalCall,
    /// When it stops waiting.
    until: Instant,
}

impl ApprovalRequest {
    /// How long the person still has to answer.
    pub fn time_left(&self) -> Duration {
        self.until.saturating_duration_since(Instant::now())
    }
}

/// The most calls that wait for the person at once, across every `spelaionssh mcp`.
pub const MOST_WAITING: usize = 5;

/// The person's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalAnswer {
    Approve,
    Refuse,
}

/// How long `spelaionssh mcp` waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalLimits {
    /// For the person's answer (their `approval_wait_seconds`); then the call is refused.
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
    /// A program holds the endpoint and did not prove the app's key in time: SpelaionSSH, too
    /// busy to answer. Nothing of the call was sent to it.
    AppTooSlow,
    /// The person refused it.
    Refused,
    /// The person did not answer in time.
    TimedOut,
    /// The agent's client withdrew the call before the person answered.
    Withdrawn,
    /// The app closed, or its connection broke, before the person answered.
    AppClosed,
    /// Another call on the same server or cluster entry is waiting for the person.
    Waiting,
    /// [`MOST_WAITING`] calls are waiting for the person already.
    TooManyWaiting,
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
    /// This end of an approval on `target`, for a call with no limit to name.
    pub(crate) fn refusal(self, target: &ApprovalTarget) -> AgentError {
        self.refusal_within(target, ApprovalLimits::default())
    }

    fn refusal_within(self, target: &ApprovalTarget, limits: ApprovalLimits) -> AgentError {
        AgentError::NotApproved {
            id: target.said(),
            why: self.said(limits),
        }
    }

    /// What the agent reads, after "calls on … wait for the person's approval in SpelaionSSH,
    /// and".
    fn said(self, limits: ApprovalLimits) -> String {
        match self {
            NotApproved::NoApp => "no SpelaionSSH is running to ask: open SpelaionSSH to approve \
                                   agents' commands there, then call again"
                .to_owned(),
            NotApproved::AppTooSlow => {
                "SpelaionSSH did not answer in time, so the person was not asked: call again"
                    .to_owned()
            }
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
            NotApproved::Waiting => "another call there is waiting for the person's answer: call \
                                     again once it is answered"
                .to_owned(),
            NotApproved::TooManyWaiting => format!(
                "{MOST_WAITING} other calls are waiting for the person's answer already, the most \
                 there may be: call again once one is answered"
            ),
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
            NotApproved::AppTooSlow => "not asked: SpelaionSSH did not answer in time".to_owned(),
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
                "not asked: another call there was waiting for the person".to_owned()
            }
            NotApproved::TooManyWaiting => {
                format!("not asked: {MOST_WAITING} other calls were waiting for the person")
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

/// The servers and cluster entries with a call waiting for the person in this core, and how long
/// a call waits when a test says it.
#[derive(Debug, Default)]
pub(crate) struct Approvals {
    waiting: Mutex<BTreeSet<OneAtATime>>,
    limits: Mutex<Option<ApprovalLimits>>,
}

impl Approvals {
    /// The limits of a call that waits `wait` for its answer.
    fn limits(&self, wait: Duration) -> ApprovalLimits {
        self.limits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .unwrap_or(ApprovalLimits {
                answer_within: wait,
                ..ApprovalLimits::default()
            })
    }

    /// Holds `place` while its call waits, or `None` when another call holds it.
    fn hold(&self, place: OneAtATime) -> Option<Held<'_>> {
        let mut waiting = self
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Made only when held: dropping one made for nothing would let go of the other call's place,
        // and lock again what is locked here.
        waiting.insert(place.clone()).then(|| Held {
            approvals: self,
            place,
        })
    }
}

struct Held<'a> {
    approvals: &'a Approvals,
    place: OneAtATime,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.approvals
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.place);
    }
}

/// One call to ask about, with what its audit entry says of it.
pub(crate) struct Asking {
    pub(crate) client: String,
    pub(crate) target: ApprovalTarget,
    pub(crate) action: AuditAction,
    /// The call's request, as its own audit entry says it.
    pub(crate) request: String,
    pub(crate) call: ApprovalCall,
}

impl Core {
    /// How long every call waits for the person's approval, whatever their file says (tests set
    /// short ones).
    pub fn set_approval_limits(&self, limits: ApprovalLimits) {
        *self
            .approvals()
            .limits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(limits);
    }

    /// Asks the person, through the running app, whether `asking` may run, waiting `wait` for
    /// them, and audits the request and its answer before returning. `Ok` only for the person's
    /// approval of this call, while it is still open; every other end is
    /// [`AgentError::NotApproved`]. One call at a time per server and per cluster entry: a second
    /// one is refused at once. While an update of the app is installed they are not asked: the call
    /// could not run afterwards ([`Core::agent_starts`]).
    pub(crate) async fn agent_approval(
        &self,
        audit: &dyn AuditLog,
        asking: Asking,
        wait: Duration,
        withdrawal: &mut Withdrawal,
    ) -> Result<(), AgentError> {
        // Only a look: the call is not under way until it runs, and asks again then.
        drop(self.agent_starts().await?);
        let started = Instant::now();
        let limits = self.approvals().limits(wait);
        let personal = self.with_config(|config| config.personal_folder().to_path_buf());
        let answer = match self.approvals().hold(asking.target.one_at_a_time()) {
            None => Err(NotApproved::Waiting),
            Some(held) => {
                let request =
                    wire::new_id()
                        .map_err(|_| NotApproved::NoApp)
                        .map(|id| wire::WireRequest {
                            id,
                            target: asking.target.clone(),
                            client: asking.client.clone(),
                            call: asking.call.clone(),
                            wait_ms: u64::try_from(limits.answer_within.as_millis())
                                .unwrap_or(u64::MAX),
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
        answer.map_err(|why| why.refusal_within(&asking.target, limits))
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
        let (connection, cluster, inside) = asking.target.audited();
        audit
            .append(AuditEntry {
                connection,
                cluster,
                inside,
                request: format!(
                    "{}: {}",
                    tool_of(asking.action, &asking.target),
                    asking.request
                ),
                message,
                ..self.audit_entry(started, &asking.client, AuditAction::ApproveInApp, outcome)
            })
            .await
            .map_err(|message| AgentError::NotAudited { message })
    }

    /// Refuses the call `id` and makes every agent read-only, the person's one press for both
    /// (ADR-039): the refusal goes first, so whatever happens to the file that call does not run,
    /// and one that stopped waiting meanwhile still leaves every agent read-only. The caller
    /// reloads the configuration afterwards.
    pub fn refuse_and_make_read_only(
        &self,
        endpoint: &ApprovalEndpoint,
        id: &ApprovalId,
    ) -> Result<(), AgentsWriteError> {
        let _ = endpoint.answer(id, ApprovalAnswer::Refuse);
        self.make_agents_read_only()
    }

    /// Makes every agent read-only (ADR-039). The caller reloads the configuration afterwards.
    pub fn make_agents_read_only(&self) -> Result<(), AgentsWriteError> {
        let personal = self.with_config(|config| config.personal_folder().to_path_buf());
        spelaionssh_config::set_agent_rule(&personal, AgentRule::ReadOnly(true))
    }
}

/// The tool an agent called to do `action` on `target`.
fn tool_of(action: AuditAction, target: &ApprovalTarget) -> &'static str {
    match action {
        AuditAction::RunCommand => match target {
            ApprovalTarget::Server { .. } => "run_command",
            ApprovalTarget::Container { .. } => "run_in_container",
            ApprovalTarget::Pod { .. } => "run_in_pod",
        },
        AuditAction::WriteFile => match target {
            ApprovalTarget::Server { .. } => "write_file",
            ApprovalTarget::Container { .. } => "write_container_file",
            ApprovalTarget::Pod { .. } => "write_pod_file",
        },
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
