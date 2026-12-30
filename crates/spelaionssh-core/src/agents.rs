//! Agent access and the audit in the core (SSH-60, ADR-011, MCP-2, MCP-5). Every adapter that
//! serves agents (`spelaionssh mcp`) goes through here, so the rules hold whoever calls:
//!
//! - **Agents get nothing by default.** A server the person's `ssh/agents.toml` does not turn a
//!   capability on for is invisible: it is not listed, and a call naming it is refused with the
//!   same words as one naming a server that does not exist.
//! - **Each capability is checked alone**: running commands, reading files, writing files.
//! - **What holds for every agent is checked in one place** ([`every_agent`], ADR-039), which
//!   every gate passes first, on a server, in a container and in a pod: with every agent
//!   read-only, whatever runs, writes or types is refused before the person is asked anything.
//! - **A team folder's server is used as a person's would be**: trusted and unchanged, every
//!   variable given (the configuration's own gate).
//! - **Every call is audited before its result is returned**, a refused one too. If the entry
//!   cannot be written, the result is dropped and the agent gets an error: no call goes
//!   unrecorded.
//! - **No entry holds a secret**: what the agent asked, and the core's own words for how it
//!   ended. Never a password, never what a server printed.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use async_trait::async_trait;
use spelaionssh_config::{
    AgentAccess, AgentChange, AgentRule, AgentRules, AgentSwitch, Config, ConnectionKey,
    EnvironmentName, ResolveError, ResolvedConnection,
};
use spelaionssh_store::{AuditEntry, Store};

use crate::Core;

/// What an agent may be allowed to do on a server, each turned on alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    RunCommands,
    ReadFiles,
    WriteFiles,
    /// Shells of the agent's own (ADR-028).
    InteractiveShells,
}

impl Capability {
    pub(crate) fn granted(self, access: AgentAccess) -> bool {
        match self {
            Capability::RunCommands => access.run_commands,
            Capability::ReadFiles => access.read_files,
            Capability::WriteFiles => access.write_files,
            Capability::InteractiveShells => access.interactive_shells,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Capability::RunCommands => "running commands",
            Capability::ReadFiles => "reading files",
            Capability::WriteFiles => "writing files",
            Capability::InteractiveShells => "interactive shells",
        }
    }

    /// Whether what it allows may change something: all of it but reading files. A shell counts,
    /// its screen too: it is there to be typed into.
    fn changes(self) -> bool {
        match self {
            Capability::ReadFiles => false,
            Capability::RunCommands | Capability::WriteFiles | Capability::InteractiveShells => {
                true
            }
        }
    }
}

/// Whether the person approves calls of `action` where they ask to: those that run, write or
/// type. Reading, listing, opening a shell and closing one are not asked, and clearing the audit is
/// the person's, never a call.
fn approved_first(action: AuditAction) -> bool {
    match action {
        AuditAction::RunCommand | AuditAction::WriteFile | AuditAction::SendInput => true,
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
        | AuditAction::ClearAudit => false,
    }
}

/// What the person's file says of every agent, for one call that passed it: what each gate needs
/// to let the call through ([`EveryAgent::admit`]), so no gate can skip it.
pub(crate) struct EveryAgent {
    rules: AgentRules,
    action: AuditAction,
}

/// What holds for every agent, wherever it calls (ADR-039): the one place every call on a server,
/// in a container and in a pod passes, before anything it names is looked at. With every agent
/// read-only, a call that needs `capability` to run, write or type is refused here, so the
/// person is asked nothing and the agent is told nothing of what it named. `None`: a listing.
pub(crate) fn every_agent(
    config: &Config,
    action: AuditAction,
    capability: Option<Capability>,
) -> Result<EveryAgent, AgentError> {
    let rules = config.agent_rules();
    if rules.read_only && capability.is_some_and(Capability::changes) {
        return Err(AgentError::ReadOnly);
    }
    Ok(EveryAgent { rules, action })
}

impl EveryAgent {
    /// The call goes on, on `on`. `approve_in_app`: the person approves each one there, whether
    /// or not they approve every agent's write.
    pub(crate) fn admit<C>(self, on: C, approve_in_app: bool) -> Admitted<C> {
        let asks =
            approved_first(self.action) && (approve_in_app || self.rules.approve_every_write);
        Admitted {
            on,
            approval: asks.then(|| Duration::from_secs(self.rules.approval_wait_seconds.into())),
        }
    }
}

/// A call its gate let through.
#[derive(Debug)]
pub(crate) struct Admitted<C> {
    /// What it runs on.
    pub(crate) on: C,
    /// The person must approve it first, and this is how long it waits for them: both from the
    /// files its gate read, so one call is asked about once.
    pub(crate) approval: Option<Duration>,
}

impl<C> Admitted<C> {
    /// The same, on what `with` makes of it, or refused.
    pub(crate) fn and_with<D>(
        self,
        with: impl FnOnce(C) -> Result<D, AgentError>,
    ) -> Result<Admitted<D>, AgentError> {
        Ok(Admitted {
            on: with(self.on)?,
            approval: self.approval,
        })
    }
}

/// One call of an agent on a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCall {
    /// The agent's client, as it named itself.
    pub client: String,
    pub connection: ConnectionKey,
    /// What the call needs.
    pub capability: Capability,
    /// What the audit calls it.
    pub action: AuditAction,
    /// What the agent asked: the command line, the path.
    pub request: String,
}

/// Why an agent's call gave no result. Each says what to do, in the person's terms; none
/// holds a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgentError {
    /// The server does not exist, or agents may not see it: the same words for both, so an
    /// agent cannot tell which servers exist.
    #[error(
        "there is no connection {id} that agents may use: the person turns agent access on for a \
         connection in SpelaionSSH"
    )]
    NotVisible { id: String },
    /// The host does not exist, or agents may not use its containers (CONT-12): the same
    /// words for both.
    #[error(
        "there is no connection {id} whose containers agents may use: the person turns agent \
         access on for a connection's containers in SpelaionSSH"
    )]
    ContainersNotVisible { id: String },
    /// The cluster entry does not exist, or agents may not use its pods (CONT-12): the same
    /// words for both.
    #[error(
        "there is no cluster {id} whose pods agents may use: the person turns agent access on \
         for a cluster in SpelaionSSH"
    )]
    ClusterNotVisible { id: String },
    /// The cluster entry does not resolve (a folder not trusted or changed, a value not
    /// given): what to do in the app.
    #[error("{0}: do it in SpelaionSSH first")]
    ClusterNotResolved(spelaionssh_config::ClusterError),
    /// The pod is not one of those the cluster entry means: agents reach only those.
    #[error(
        "{pod} is not one of the pods of the cluster {id} now: list_pods gives the ones agents \
         may use"
    )]
    NotOneOfThePods { id: String, pod: String },
    /// The person made every agent read-only (ADR-039). A fixed text, naming nothing the call
    /// named.
    #[error(
        "the person made every agent read-only in SpelaionSSH: until they turn it off, nothing \
         that runs a command, writes a file or uses a shell is allowed, on any server, container \
         or pod. Nothing ran; reading files and listing work where they are turned on"
    )]
    ReadOnly,
    /// The app is installing an update, whose installer closes this server (SSH-428).
    #[error(
        "an update of SpelaionSSH is being installed, which ends all that agents run through it, \
         so no call starts now. Nothing ran; call again in a few minutes, and if this server is gone by then, the person starts the AI client again"
    )]
    UpdateInstalling,
    /// Agents see the server, and not this capability.
    #[error(
        "{capability} is not turned on for agents on {id}: the person turns it on in SpelaionSSH"
    )]
    NotGranted {
        id: String,
        capability: &'static str,
    },
    /// The connection does not resolve (a folder not trusted or changed, a value not given):
    /// what to do in the app.
    #[error("{0}: do it in SpelaionSSH first")]
    NotResolved(ResolveError),
    /// The server runs one of the person's tools before it connects (ADR-018), which only a
    /// connection the person opens does.
    #[error(
        "{id} runs the person's tool `{tool}` before it connects, which only a connection the \
         person opens in SpelaionSSH does: agents cannot use it"
    )]
    RunsBeforeConnecting { id: String, tool: String },
    /// The server goes through a network profile that runs a program before its route opens
    /// (ADR-046), which only a connection the person opens does. Which program is not said.
    #[error(
        "{id} goes through a network profile that runs a program before its route opens, which only \
         a connection the person opens in SpelaionSSH does: agents cannot use it"
    )]
    ProfileRunsProgram { id: String },
    /// The person has not turned on agents proposing connections (ADR-035).
    #[error(
        "agents may not propose connections: the person turns on \"Agents may propose new \
         connections\" in SpelaionSSH → MCP agents → Security"
    )]
    ProposingOff,
    /// A call proposes more connections than one call may: refused whole.
    #[error(
        "a call proposes at most {max} connections, and this one has {count}: send them in calls \
         of {max} or fewer",
        max = spelaionssh_config::MAX_PROPOSED_PER_CALL
    )]
    TooManyProposed { count: usize },
    /// The connections waiting for the person's review, with these, would be too many.
    #[error(
        "at most {max} proposed connections may wait for the person's review, and these would \
         be more: proposals wait for review in SpelaionSSH; propose more once the person has \
         reviewed them",
        max = spelaionssh_config::MAX_WAITING
    )]
    TooManyWaiting,
    /// One more shell on this server would pass the limit (ADR-028).
    #[error(
        "agents may have at most {most} shells open on {id}, and have {most}: close_shell one \
         first"
    )]
    TooManyShellsHere { id: String, most: usize },
    /// One more shell would pass the limit of all (ADR-028).
    #[error(
        "agents may have at most {most} shells open in all, and have {most}: close_shell one first"
    )]
    TooManyShells { most: usize },
    /// No shell of that id is open, nor ended lately.
    #[error("there is no shell {shell}: open_shell opens one")]
    NoSuchShell { shell: String },
    /// The shell has ended (ADR-028): nothing typed into it is ever sent again.
    #[error(
        "{shell} has ended: {why}. Nothing typed into it is sent again anywhere; open_shell opens \
         a new one"
    )]
    ShellEnded { shell: String, why: String },
    /// The input is not one an agent may send (ADR-028): nothing of it was sent.
    #[error("{0}; nothing was sent")]
    InputRefused(String),
    /// The server asks the person to approve each call in the app, and this one was not
    /// approved (ADR-034): `why` says how it ended and what to do.
    #[error("calls on {id} wait for the person's approval in SpelaionSSH, and {why}. Nothing ran")]
    NotApproved { id: String, why: String },
    /// The person approved the call, and when they answered it was no longer the one they were
    /// asked about (ADR-039): nothing ran. A fixed text, which the audit keeps too: calling
    /// again says what is wrong now, or asks anew.
    #[error(
        "the person approved this call, and it was not run: while they were being asked, what \
         agents may use there, its settings or the trust of its team folder changed. Nothing \
         ran; call again to ask anew"
    )]
    ChangedSinceAsked,
    /// Allowed, and it failed: the core's own words.
    #[error("{message}")]
    Failed { message: String },
    /// The audit entry could not be written: nothing is returned without it.
    #[error("the call was not recorded in the audit, so its result is not returned: {message}")]
    NotAudited { message: String },
}

/// A server agents may use, itself or in its containers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleServer {
    pub key: ConnectionKey,
    /// What they may do on the server itself.
    pub access: AgentAccess,
    /// What they may do in its containers.
    pub containers: AgentAccess,
}

/// Everything agents may see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentVisible {
    /// What holds for every agent now (ADR-039). Each access below is what it leaves of the
    /// person's own: with every agent read-only, reading files alone.
    pub rules: AgentRules,
    pub servers: Vec<VisibleServer>,
    /// The cluster entries whose pods they may use, with what each allows.
    pub clusters: Vec<(spelaionssh_config::ClusterKey, AgentAccess)>,
}

/// What agents may do now where the person allows `access`, under what holds for every agent.
fn under(rules: AgentRules, access: AgentAccess) -> AgentAccess {
    AgentAccess {
        run_commands: access.run_commands && !rules.read_only,
        read_files: access.read_files,
        write_files: access.write_files && !rules.read_only,
        interactive_shells: access.interactive_shells && !rules.read_only,
        approve_in_app: access.approve_in_app || rules.approve_every_write,
    }
}

/// What a call's result says of itself in the audit: a size, an exit status. Never its
/// content.
pub trait Audited {
    fn audit_message(&self) -> String;
}

/// Where audit entries are appended: the store, or a test's.
#[async_trait]
pub trait AuditLog: Send + Sync {
    /// Appends `entry`, committed before it returns.
    async fn append(&self, entry: AuditEntry) -> Result<(), String>;
}

#[async_trait]
impl AuditLog for Store {
    async fn append(&self, entry: AuditEntry) -> Result<(), String> {
        self.append_audit(entry)
            .await
            .map(drop)
            .map_err(|error| error.to_string())
    }
}

/// What an audit entry says of the call besides how it ended.
pub(crate) struct Record {
    /// When the call came.
    pub(crate) started: Instant,
    pub(crate) client: String,
    pub(crate) connection: Option<ConnectionRef>,
    pub(crate) cluster: Option<ConnectionRef>,
    pub(crate) inside: Option<String>,
    pub(crate) action: AuditAction,
    pub(crate) request: String,
}

/// Why an allowed call failed: what the agent reads (`said`, which may quote what a program
/// on the server said) and what the audit keeps (`audited`, the core's own words only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) said: String,
    pub(crate) audited: String,
}

impl Failure {
    pub(crate) fn new(said: impl Into<String>, audited: impl Into<String>) -> Self {
        Self {
            said: said.into(),
            audited: audited.into(),
        }
    }
}

impl From<String> for Failure {
    /// The same words for both: the core's own.
    fn from(message: String) -> Self {
        Self {
            said: message.clone(),
            audited: message,
        }
    }
}

pub(crate) fn connection_ref(key: &ConnectionKey) -> ConnectionRef {
    ConnectionRef {
        folder: key.folder.as_ref().map(|root| root.as_path().to_path_buf()),
        id: key.id.to_string(),
    }
}

/// What the audit calls one run of the MCP server: when it started, its process, and which core
/// of that process it is. It only tells runs apart, so it need not be hard to guess.
pub(crate) fn new_agent_session() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let started = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|since| since.as_millis())
        .unwrap_or(0);
    format!(
        "{started:x}-{:x}-{:x}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

impl Core {
    /// The entry of a call that came at `started` and ends now, about nothing yet: its session,
    /// and how long it took. Every entry of an agent's call starts from this one, made when the
    /// call has ended, right before it is appended: nothing is added to an entry afterwards.
    pub(crate) fn audit_entry(
        &self,
        started: Instant,
        client: &str,
        action: AuditAction,
        outcome: AuditOutcome,
    ) -> AuditEntry {
        AuditEntry {
            at: SystemTime::now(),
            client: client.to_owned(),
            session: Some(self.agent_session().to_owned()),
            duration: Some(started.elapsed()),
            connection: None,
            cluster: None,
            inside: None,
            proposal: None,
            action,
            request: String::new(),
            outcome,
            message: String::new(),
        }
    }

    /// Appends the entry of a call refused before it was about anything: labels of our own only
    /// (`&'static str`), so nothing of the request can reach it.
    async fn append_refused(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        action: AuditAction,
        request: &'static str,
        reason: &'static str,
    ) -> Result<(), AgentError> {
        let started = Instant::now();
        audit
            .append(AuditEntry {
                request: request.to_owned(),
                message: reason.to_owned(),
                ..self.audit_entry(started, client, action, AuditOutcome::Refused)
            })
            .await
            .map_err(|message| AgentError::NotAudited { message })
    }

    /// A listing of `client` that came at `started` is under way ([`Core::agent_starts`]), or is
    /// refused, with its entry.
    async fn agent_lists(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        started: Instant,
    ) -> Result<Option<crate::agents_work::AtWork>, AgentError> {
        let refusal = match self.agent_starts().await {
            Ok(at_work) => return Ok(at_work),
            Err(refusal) => refusal,
        };
        audit
            .append(AuditEntry {
                message: refusal.to_string(),
                ..self.audit_entry(
                    started,
                    client,
                    AuditAction::ListConnections,
                    AuditOutcome::Refused,
                )
            })
            .await
            .map_err(|message| AgentError::NotAudited { message })?;
        Err(refusal)
    }

    /// The connections agents may see, with what each allows, audited as a call of `client`.
    /// The rest are not listed.
    pub async fn agent_connections(
        &self,
        audit: &dyn AuditLog,
        client: &str,
    ) -> Result<Vec<(ConnectionKey, AgentAccess)>, AgentError> {
        let started = Instant::now();
        let _at_work = self.agent_lists(audit, client, started).await?;
        let visible = self.agent_access_list();
        let entry = AuditEntry {
            message: format!("{} connections", visible.len()),
            ..self.audit_entry(
                started,
                client,
                AuditAction::ListConnections,
                AuditOutcome::Done,
            )
        };
        audit
            .append(entry)
            .await
            .map_err(|message| AgentError::NotAudited { message })?;
        Ok(visible)
    }

    /// Everything agents may see (CONT-12), audited as one listing of `client`: each server
    /// agents may use itself or in its containers, with what each allows, and each cluster
    /// entry whose pods they may use. The rest are not listed. With every agent read-only the same
    /// ones are listed, with what is left of each.
    pub async fn agent_visible(
        &self,
        audit: &dyn AuditLog,
        client: &str,
    ) -> Result<AgentVisible, AgentError> {
        let started = Instant::now();
        let _at_work = self.agent_lists(audit, client, started).await?;
        let visible = self.with_config(|config| {
            let containers = config.agent_container_hosts();
            let mut servers: Vec<VisibleServer> = config
                .agent_connections()
                .into_iter()
                .map(|(key, access)| VisibleServer {
                    containers: config.agent_container_access(&key),
                    key,
                    access,
                })
                .collect();
            for (key, access) in containers {
                if !servers.iter().any(|server| server.key == key) {
                    servers.push(VisibleServer {
                        key,
                        access: AgentAccess::default(),
                        containers: access,
                    });
                }
            }
            servers.sort_by(|a, b| a.key.cmp(&b.key));
            let rules = config.agent_rules();
            for server in &mut servers {
                server.access = under(rules, server.access);
                server.containers = under(rules, server.containers);
            }
            AgentVisible {
                rules,
                servers,
                clusters: config
                    .agent_cluster_list()
                    .into_iter()
                    .map(|(key, access)| (key, under(rules, access)))
                    .collect(),
            }
        });
        let entry = AuditEntry {
            message: format!(
                "{} connections, {} clusters",
                visible.servers.len(),
                visible.clusters.len()
            ),
            ..self.audit_entry(
                started,
                client,
                AuditAction::ListConnections,
                AuditOutcome::Done,
            )
        };
        audit
            .append(entry)
            .await
            .map_err(|message| AgentError::NotAudited { message })?;
        Ok(visible)
    }

    /// Records a tool call rejected during argument decoding. Only trusted static labels
    /// cross this boundary: malformed arguments and file content stay out of the audit.
    pub async fn agent_invalid_arguments(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        action: AuditAction,
        tool: &'static str,
        reason: &'static str,
    ) -> Result<(), AgentError> {
        self.append_refused(audit, client, action, tool, reason)
            .await
    }

    /// Records a call of a tool that does not exist (ADR-036). It takes no name: the one the
    /// agent used is its own text, and never enters the audit.
    pub async fn agent_unknown_tool(
        &self,
        audit: &dyn AuditLog,
        client: &str,
    ) -> Result<(), AgentError> {
        self.append_refused(
            audit,
            client,
            AuditAction::UnknownTool,
            "",
            "a tool that does not exist",
        )
        .await
    }

    /// Runs one call of an agent: checks that agents see the server and that the call's
    /// capability is on, resolves the connection through the configuration's gate, runs `run`
    /// with it, and appends the audit entry, of a refusal too, before returning. `run`'s error
    /// is the core's or the adapter's own words, never a secret. It cannot ask the person: a call
    /// they must approve first is refused here ([`Core::agent_call_approved`] asks).
    pub async fn agent_call<T, Fut>(
        &self,
        audit: &dyn AuditLog,
        call: AgentCall,
        run: impl FnOnce(ResolvedConnection) -> Fut,
    ) -> Result<T, AgentError>
    where
        T: Audited,
        Fut: Future<Output = Result<T, String>>,
    {
        let started = Instant::now();
        let checked = self
            .agent_check(&call)
            .and_then(|admitted| match admitted.approval {
                None => Ok(admitted.on),
                Some(_) => Err(AgentError::NotApproved {
                    id: call.connection.id.to_string(),
                    why: "this call has no way to ask them".to_owned(),
                }),
            });
        let record = Record {
            started,
            client: call.client,
            connection: Some(connection_ref(&call.connection)),
            cluster: None,
            inside: None,
            action: call.action,
            request: call.request,
        };
        self.agent_audited(audit, record, checked, |connection| async move {
            run(connection).await.map_err(Failure::from)
        })
        .await
    }

    /// [`Core::agent_call`] for a call the person may have to approve first (ADR-034, ADR-039):
    /// where they turned that on, once the call passes the gate, they are asked in the running
    /// app with `asked` ([`Core::agent_approved`]). The approval's answer is audited before the
    /// call's own entry, and both before the result.
    pub(crate) async fn agent_call_approved<T, Fut>(
        &self,
        audit: &dyn AuditLog,
        call: AgentCall,
        asked: crate::approval::ApprovalCall,
        mut withdrawal: crate::approval::Withdrawal,
        run: impl FnOnce(ResolvedConnection) -> Fut,
    ) -> Result<T, AgentError>
    where
        T: Audited,
        Fut: Future<Output = Result<T, String>>,
    {
        // Before the person is asked: the call takes as long as they do.
        let started = Instant::now();
        let checked = match self.agent_check(&call) {
            Ok(admitted) => {
                let asking = |resolved: &ResolvedConnection| crate::approval::Asking {
                    client: call.client.clone(),
                    target: crate::approval::ApprovalTarget::Server {
                        connection: call.connection.clone(),
                        name: resolved.name.clone(),
                    },
                    action: call.action,
                    request: call.request.clone(),
                    call: asked,
                };
                self.agent_approved(
                    audit,
                    admitted,
                    asking,
                    &mut withdrawal,
                    |now| gate(now, &call),
                    same_server,
                )
                .await
            }
            Err(refused) => Err(refused),
        };
        let record = Record {
            started,
            client: call.client,
            connection: Some(connection_ref(&call.connection)),
            cluster: None,
            inside: None,
            action: call.action,
            request: call.request,
        };
        self.agent_audited(audit, record, checked, |connection| async move {
            run(connection).await.map_err(Failure::from)
        })
        .await
    }

    /// Runs one checked call and audits it before returning (MCP-5): `checked` is the gate's
    /// answer; `run` runs only when it let the call through, and no update is being installed that
    /// would cut it ([`Core::agent_starts`]). The entry says how it ended in the core's words
    /// ([`Failure::audited`]), never what a server printed.
    pub(crate) async fn agent_audited<C, T, Fut>(
        &self,
        audit: &dyn AuditLog,
        record: Record,
        checked: Result<C, AgentError>,
        run: impl FnOnce(C) -> Fut,
    ) -> Result<T, AgentError>
    where
        T: Audited,
        Fut: Future<Output = Result<T, Failure>>,
    {
        // Under way until its entry is written.
        let (checked, _at_work) = match checked {
            Ok(checked) => match self.agent_starts().await {
                Ok(at_work) => (Ok(checked), at_work),
                Err(refusal) => (Err(refusal), None),
            },
            Err(refusal) => (Err(refusal), None),
        };
        let outcome = match checked {
            Err(refusal) => Err((AuditOutcome::Refused, refusal.to_string(), refusal)),
            Ok(checked) => match run(checked).await {
                Ok(result) => Ok(result),
                Err(failure) => Err((
                    AuditOutcome::Failed,
                    failure.audited,
                    AgentError::Failed {
                        message: failure.said,
                    },
                )),
            },
        };
        let (audit_outcome, message) = match &outcome {
            Ok(result) => (AuditOutcome::Done, result.audit_message()),
            Err((kind, audited, _)) => (*kind, audited.clone()),
        };
        let entry = AuditEntry {
            connection: record.connection,
            cluster: record.cluster,
            inside: record.inside,
            request: record.request,
            message,
            ..self.audit_entry(record.started, &record.client, record.action, audit_outcome)
        };
        audit
            .append(entry)
            .await
            .map_err(|message| AgentError::NotAudited { message })?;
        outcome.map_err(|(_, _, error)| error)
    }

    /// What an admitted call runs on, once the person approved it if they must: they are asked
    /// with `asking`, and the call goes on only when they said yes to this very request and it
    /// passes its gate again ([`Core::agent_check_again`]). A call they need not approve goes on
    /// as it is. On a server, in a container and in a pod alike.
    pub(crate) async fn agent_approved<C>(
        &self,
        audit: &dyn AuditLog,
        admitted: Admitted<C>,
        asking: impl FnOnce(&C) -> crate::approval::Asking,
        withdrawal: &mut crate::approval::Withdrawal,
        gate: impl FnOnce(&Config) -> Result<Admitted<C>, AgentError>,
        same: impl FnOnce(&C, &C) -> bool,
    ) -> Result<C, AgentError> {
        let Some(wait) = admitted.approval else {
            return Ok(admitted.on);
        };
        let asking = asking(&admitted.on);
        self.agent_approval(audit, asking, wait, withdrawal).await?;
        self.agent_check_again(&admitted.on, gate, same)
    }

    /// Whether the call may run, on which connection and whether the person approves it first,
    /// by the files as last loaded.
    pub(crate) fn agent_check(
        &self,
        call: &AgentCall,
    ) -> Result<Admitted<ResolvedConnection>, AgentError> {
        self.with_config(|config| gate(config, call))
    }

    /// After the person's yes, everything is checked again (ADR-039): `gate`, which let the call
    /// through before they were asked, over the files as they are at this moment, which another
    /// process may have changed. The call goes on, with what the gate gives now, only when that
    /// is the `same` as what they were `asked` about. Whatever else, it is
    /// [`AgentError::ChangedSinceAsked`], and nothing runs; every agent made read-only meanwhile
    /// says so ([`AgentError::ReadOnly`]). It never asks again.
    ///
    /// Every approved call passes here right before it runs, whatever its gate is about: between
    /// the two it only makes itself known to the app ([`Core::agent_starts`]).
    pub(crate) fn agent_check_again<C>(
        &self,
        asked: &C,
        gate: impl FnOnce(&Config) -> Result<Admitted<C>, AgentError>,
        same: impl FnOnce(&C, &C) -> bool,
    ) -> Result<C, AgentError> {
        let personal = self.with_config(|config| config.personal_folder().to_path_buf());
        // Why the gate refuses now is not said: the audit keeps a fixed text, and the agent's
        // next call reads it from the same gate. Read-only is a fixed text of its own.
        let now = gate(&Config::load_now(&personal))
            .map_err(|refused| {
                if matches!(refused, AgentError::ReadOnly) {
                    refused
                } else {
                    AgentError::ChangedSinceAsked
                }
            })?
            .on;
        if same(asked, &now) {
            Ok(now)
        } else {
            Err(AgentError::ChangedSinceAsked)
        }
    }
}

/// Whether `config` lets the call run, the connection it runs on, and whether the person
/// approves it first.
pub(crate) fn gate(
    config: &Config,
    call: &AgentCall,
) -> Result<Admitted<ResolvedConnection>, AgentError> {
    let every = every_agent(config, call.action, Some(call.capability))?;
    let id = call.connection.id.to_string();
    let access = config.agent_access(&call.connection);
    if !access.any() {
        return Err(AgentError::NotVisible { id });
    }
    if !call.capability.granted(access) {
        return Err(AgentError::NotGranted {
            id,
            capability: call.capability.name(),
        });
    }
    let connection = resolved(config, &call.connection)?;
    Ok(every.admit(connection, access.approve_in_app))
}

/// `key` resolved for an agent: refused when something runs before it connects, whether or not its
/// route is up. A tool of the person's (ADR-018) and the program of their network profile (ADR-046)
/// run only for a connection they asked for.
pub(crate) fn resolved(
    config: &Config,
    key: &ConnectionKey,
) -> Result<ResolvedConnection, AgentError> {
    let id = || key.id.to_string();
    let connection = match config.resolve(key) {
        Ok(connection) => connection,
        // One the person has to change names the program: not for an agent.
        Err(error) if error.is_about_a_profiles_program() => {
            return Err(AgentError::ProfileRunsProgram { id: id() });
        }
        Err(error) => return Err(AgentError::NotResolved(error)),
    };
    if let Some(before) = &connection.before_connect {
        return Err(AgentError::RunsBeforeConnecting {
            id: id(),
            tool: before.name.clone(),
        });
    }
    if connection.route.before.is_some() {
        return Err(AgentError::ProfileRunsProgram { id: id() });
    }
    Ok(connection)
}

/// Whether `now` is the server the person was `asked` about: everything it resolves to, so a
/// field added later counts too. Only what agents may do on it is left out: the gate has checked
/// what the call needs, and approval turned on or off meanwhile changes nothing for a call
/// already approved.
pub(crate) fn same_server(asked: &ResolvedConnection, now: &ResolvedConnection) -> bool {
    let asked = ResolvedConnection {
        agent_access: now.agent_access,
        ..asked.clone()
    };
    asked == *now
}

/// Whether `now` is where a shell `opened_on` a server is: the same address, by the same way, as
/// the same login. What else its files say may change under an open shell, which may have a
/// program running in it, where [`same_server`] lets nothing change under a call that waits.
///
/// Every field is named, so one added later does not compile until it is decided whether it
/// counts. In doubt it does.
pub(crate) fn same_place(opened_on: &ResolvedConnection, now: &ResolvedConnection) -> bool {
    let ResolvedConnection {
        key,
        endpoint,
        route,
        knock,
        legacy_algorithms,
        container,
        // How it looks and what the person's own sessions do there.
        name: _,
        environment: _,
        terminal: _,
        session: _,
        forwards: _,
        files: _,
        tools: _,
        network: _,
        log: _,
        // The gate looks at these at each call.
        agent_access: _,
        before_connect: _,
        // Every open team folder's, for a server of the person's: opening another would close it.
        team_known_hosts: _,
    } = opened_on;
    *key == now.key
        && *endpoint == now.endpoint
        && *route == now.route
        && *knock == now.knock
        && *legacy_algorithms == now.legacy_algorithms
        && *container == now.container
}

/// How much a command may say and how long it may run before its result is returned anyway
/// (MCP-7): bounded, so an agent's call always ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandLimits {
    /// Bytes kept of each of standard output and standard error; the rest is dropped and the
    /// result says so.
    pub output_bytes: usize,
    /// After this, the channel is closed and the result says the command timed out.
    pub timeout: Duration,
}

impl Default for CommandLimits {
    fn default() -> Self {
        Self {
            output_bytes: 256 * 1024,
            timeout: Duration::from_secs(60),
        }
    }
}

/// How a command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandExit {
    Status(u32),
    Signal(String),
    /// Closed before it said: it timed out, or the server did not say.
    Unknown,
}

/// What a command an agent ran gave: data from a server, never instructions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit: CommandExit,
    /// More than the limit came; only the first bytes are here.
    pub truncated: bool,
    pub timed_out: bool,
}

impl Audited for CommandOutput {
    fn audit_message(&self) -> String {
        let exit = match &self.exit {
            CommandExit::Status(code) => format!("exit {code}"),
            CommandExit::Signal(signal) => format!("ended by signal {signal}"),
            CommandExit::Unknown => "no exit status".to_owned(),
        };
        let mut message = format!(
            "{exit}, {} bytes of output, {} of error output",
            self.stdout.len(),
            self.stderr.len()
        );
        if self.truncated {
            message.push_str(", cut at the limit");
        }
        if self.timed_out {
            message.push_str(", timed out");
        }
        message
    }
}

impl Core {
    /// Runs `command` on `connection`'s server for an agent (MCP-3): its own channel, no PTY,
    /// no input, within `limits`; checked and audited by [`Core::agent_call`]. Nothing typed by
    /// a person or another view reaches it, and nothing of it reaches an input group. Where the
    /// person approves each command (ADR-034, ADR-039) it runs only once they approved it in the
    /// app; `withdrawal` ends when the agent's client gives up on the call.
    pub async fn agent_run_command(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        connection: ConnectionKey,
        command: &str,
        limits: CommandLimits,
        withdrawal: crate::approval::Withdrawal,
    ) -> Result<CommandOutput, AgentError> {
        let call = AgentCall {
            client: client.to_owned(),
            connection,
            capability: Capability::RunCommands,
            action: AuditAction::RunCommand,
            request: command.to_owned(),
        };
        let asked = crate::approval::ApprovalCall::RunCommand {
            command: command.to_owned(),
        };
        let command = command.to_owned();
        self.agent_call_approved(audit, call, asked, withdrawal, |resolved| async move {
            self.agent_ran(&resolved, &command, Vec::new(), limits)
                .await
        })
        .await
    }

    /// Runs `command` to its end on an agent's channel of `connection`'s server (resolved and
    /// checked first), writing `input` to it and then the end of its input: what it said, within
    /// `limits`. Nothing typed by a person reaches it.
    pub(crate) async fn agent_ran(
        &self,
        connection: &ResolvedConnection,
        command: &str,
        input: Vec<u8>,
        limits: CommandLimits,
    ) -> Result<CommandOutput, String> {
        let (channel, lease) = self.agent_channel(connection).await?;
        let ran = run_on_channel(channel, command, false, &input, limits, None).await;
        drop(lease);
        match ran.map_err(|failed| failed.to_string())? {
            Ran::Ended(output) => Ok(output),
            // Nothing stops an agent's call but its time limit.
            Ran::Stopped => Err("the command was stopped".to_owned()),
        }
    }
}

/// Why a command on a channel of its own did not run: a step of its channel failed, as a
/// session's failure says it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ChannelFailed {
    #[error("the server gave no terminal: {0}")]
    Terminal(crate::Unreached),
    #[error("the command could not start: {0}")]
    Start(crate::Unreached),
    #[error("the command's input could not be sent: {0}")]
    Input(crate::Unreached),
}

/// How a command on a channel of its own ended: on its own (or at its time limit), or
/// stopped by the person.
#[derive(Debug)]
pub(crate) enum Ran {
    Ended(CommandOutput),
    Stopped,
}

/// Runs `command` on `channel` to its end (MCP-3, WORK-11): what an agent's command and the
/// person's command runner both use. With `terminal` it gets one first. `input` is written, then
/// the end of its input, so a command that reads finds end of file; it is ended at
/// `limits.timeout`, and keeps `limits.output_bytes` of each output. When `stop` turns true the
/// channel is closed and the command counts as stopped. The channel is closed at the end.
///
/// The limit and `stop` cover the server's answers to those requests too: one that keeps the
/// connection up and never answers would hold the command for good (SSH-333). What ends then is
/// a command that timed out or was stopped, not one that did not start: the request was sent, so
/// it may have run.
pub(crate) async fn run_on_channel(
    mut channel: spelaion_transport::SessionChannel,
    command: &str,
    terminal: bool,
    input: &[u8],
    limits: CommandLimits,
    mut stop: Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<Ran, ChannelFailed> {
    let mut output = CommandOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit: CommandExit::Unknown,
        truncated: false,
        timed_out: false,
    };
    let deadline = tokio::time::Instant::now() + limits.timeout;
    let started = tokio::select! {
        biased;
        () = stop_asked(&mut stop) => {
            channel.close().await;
            return Ok(Ran::Stopped);
        }
        started = tokio::time::timeout_at(
            deadline,
            start_on_channel(&mut channel, command, terminal, input),
        ) => started,
    };
    match started {
        Ok(started) => started?,
        Err(_) => {
            output.timed_out = true;
            channel.close().await;
            return Ok(Ran::Ended(output));
        }
    }
    loop {
        let event = tokio::select! {
            biased;
            () = stop_asked(&mut stop) => {
                channel.close().await;
                return Ok(Ran::Stopped);
            }
            event = tokio::time::timeout_at(deadline, channel.next()) => event,
        };
        match event {
            Err(_) => {
                output.timed_out = true;
                break;
            }
            Ok(None) => break,
            Ok(Some(event)) => match event {
                spelaion_transport::ChannelEvent::Data(bytes) => keep_bounded(
                    &mut output.stdout,
                    &bytes,
                    limits.output_bytes,
                    &mut output.truncated,
                ),
                spelaion_transport::ChannelEvent::Stderr(bytes) => keep_bounded(
                    &mut output.stderr,
                    &bytes,
                    limits.output_bytes,
                    &mut output.truncated,
                ),
                spelaion_transport::ChannelEvent::ExitStatus(code) => {
                    output.exit = CommandExit::Status(code);
                }
                spelaion_transport::ChannelEvent::ExitSignal { signal, .. } => {
                    output.exit = CommandExit::Signal(signal);
                }
                spelaion_transport::ChannelEvent::Eof => {}
            },
        }
    }
    channel.close().await;
    Ok(Ran::Ended(output))
}

/// Asks for the terminal, starts `command` and writes its whole input: each waits for the server.
async fn start_on_channel(
    channel: &mut spelaion_transport::SessionChannel,
    command: &str,
    terminal: bool,
    input: &[u8],
) -> Result<(), ChannelFailed> {
    if terminal {
        channel
            .request_pty("xterm-256color", 120, 40)
            .await
            .map_err(|error| ChannelFailed::Terminal(crate::Unreached::transport(&error)))?;
    }
    channel
        .exec(command)
        .await
        .map_err(|error| ChannelFailed::Start(crate::Unreached::transport(&error)))?;
    if !input.is_empty() {
        channel
            .write(input)
            .await
            .map_err(|error| ChannelFailed::Input(crate::Unreached::transport(&error)))?;
    }
    // Then the end of its input: it reads end of file.
    let _ = channel.eof().await;
    Ok(())
}

/// Ends once `stop` is true: at once if it is already, never if nothing can stop the command.
async fn stop_asked(stop: &mut Option<tokio::sync::watch::Receiver<bool>>) {
    if let Some(stop) = stop
        && stop.wait_for(|stop| *stop).await.is_ok()
    {
        return;
    }
    std::future::pending::<()>().await;
}

/// Appends `bytes` to `into`, keeping at most `limit` bytes in all; `truncated` is set when
/// some are dropped.
pub(crate) fn keep_bounded(into: &mut Vec<u8>, bytes: &[u8], limit: usize, truncated: &mut bool) {
    let room = limit.saturating_sub(into.len());
    if bytes.len() > room {
        *truncated = true;
    }
    into.extend_from_slice(&bytes[..bytes.len().min(room)]);
}

/// What an agent reads when a file call failed: the error, and where only the person can
/// settle it (an unknown key, a secret nobody keeps, a changed key), what they do in the app.
pub(crate) fn files_say(error: crate::files::FilesError) -> String {
    use crate::files::FilesError;
    match error {
        FilesError::NeedsPerson { action, .. } => format!("{error}: {}", action.words()),
        FilesError::NotSsh
        | FilesError::Unavailable(_)
        | FilesError::Unresolved(_)
        | FilesError::NoFreeSession(_)
        | FilesError::NoSftp(_)
        | FilesError::UpdateInstalling(_)
        | FilesError::NoSuchFile { .. }
        | FilesError::PermissionDenied { .. }
        | FilesError::Failed { .. }
        | FilesError::UploadNotProtected { .. }
        | FilesError::UnsafeName { .. }
        | FilesError::NotARegularFile { .. }
        | FilesError::TimedOut { .. }
        | FilesError::MayHaveRun { .. }
        | FilesError::Local { .. }
        | FilesError::UnknownNameEncoding(_)
        | FilesError::NotInNameEncoding { .. }
        | FilesError::ConnectionLost { .. }
        | FilesError::ChannelClosed { .. }
        | FilesError::StartLost { .. }
        | FilesError::StartClosed { .. }
        | FilesError::NoShellInContainer { .. }
        | FilesError::ContainerLacks { .. }
        | FilesError::StartupFileNotLogin { .. } => error.to_string(),
    }
}

/// How much a file tool may move (MCP-3, MCP-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileLimits {
    /// A file larger than this is not read: the call says its size.
    pub read_bytes: u64,
    /// Content larger than this is not written.
    pub write_bytes: usize,
    /// Entries of a folder listed; the rest are left out and the result says so.
    pub entries: usize,
}

impl Default for FileLimits {
    fn default() -> Self {
        Self {
            read_bytes: 1024 * 1024,
            write_bytes: 1024 * 1024,
            entries: 1000,
        }
    }
}

/// One entry of a folder, as an agent reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedEntry {
    /// As text; a name that is not UTF-8 has its odd bytes replaced.
    pub name: String,
    pub kind: crate::files::EntryKind,
    pub size: Option<u64>,
    /// Seconds since the Unix epoch.
    pub modified: Option<u32>,
}

/// A folder's entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryListing {
    pub entries: Vec<ListedEntry>,
    /// More entries than the limit: only the first are here.
    pub truncated: bool,
}

impl Audited for DirectoryListing {
    fn audit_message(&self) -> String {
        let cut = if self.truncated {
            ", cut at the limit"
        } else {
            ""
        };
        format!("{} entries{cut}", self.entries.len())
    }
}

/// A file's content: text when it is UTF-8, else its bytes, said as such.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileContent {
    Text(String),
    Binary(Vec<u8>),
}

impl Audited for FileContent {
    fn audit_message(&self) -> String {
        match self {
            FileContent::Text(text) => format!("{} bytes of text", text.len()),
            FileContent::Binary(bytes) => format!("{} bytes, not text", bytes.len()),
        }
    }
}

/// How many bytes were written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Written(pub u64);

impl Audited for Written {
    fn audit_message(&self) -> String {
        format!("{} bytes written", self.0)
    }
}

/// A short-lived, exclusive staging file for the path-based upload API. Keep the
/// directory guard alive until the transfer has finished reopening the file.
fn upload_scratch() -> std::io::Result<(tempfile::TempDir, tempfile::NamedTempFile)> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("spelaionssh-agent-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let directory = builder.tempdir()?;
    let file = tempfile::NamedTempFile::new_in(directory.path())?;
    Ok((directory, file))
}

const FILE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

async fn within_file_timeout<T>(
    operation: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout(FILE_TIMEOUT, operation)
        .await
        .map_err(|_| "the file operation exceeded its time limit".to_owned())?
}

impl Core {
    /// Lists a folder of `connection`'s server for an agent (reading files).
    pub async fn agent_list_directory(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        connection: ConnectionKey,
        path: &str,
        limits: FileLimits,
    ) -> Result<DirectoryListing, AgentError> {
        let call = AgentCall {
            client: client.to_owned(),
            connection,
            capability: Capability::ReadFiles,
            action: AuditAction::ListDirectory,
            request: path.to_owned(),
        };
        let path = crate::files::RemotePath::new(path.as_bytes().to_vec());
        self.agent_call(audit, call, |resolved| {
            within_file_timeout(async move {
                let files = self.agent_files(&resolved).await?;
                let (all, truncated) = files
                    .list_for_agent(&path, limits.entries)
                    .await
                    .map_err(files_say)?;
                let entries = all
                    .into_iter()
                    .map(|entry| ListedEntry {
                        name: String::from_utf8_lossy(&entry.name).into_owned(),
                        kind: entry.metadata.kind,
                        size: entry.metadata.size,
                        modified: entry.metadata.modified,
                    })
                    .collect();
                Ok(DirectoryListing { entries, truncated })
            })
        })
        .await
    }

    /// Reads a file of `connection`'s server for an agent (reading files): whole, up to the
    /// limit; a larger one is refused with its size.
    pub async fn agent_read_file(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        connection: ConnectionKey,
        path: &str,
        limits: FileLimits,
    ) -> Result<FileContent, AgentError> {
        let call = AgentCall {
            client: client.to_owned(),
            connection,
            capability: Capability::ReadFiles,
            action: AuditAction::ReadFile,
            request: path.to_owned(),
        };
        let path = crate::files::RemotePath::new(path.as_bytes().to_vec());
        self.agent_call(audit, call, |resolved| {
            within_file_timeout(async move {
                let files = self.agent_files(&resolved).await?;
                let bytes = files
                    .read_for_agent(&path, limits.read_bytes)
                    .await
                    .map_err(files_say)?;
                Ok(match String::from_utf8(bytes) {
                    Ok(text) => FileContent::Text(text),
                    Err(error) => FileContent::Binary(error.into_bytes()),
                })
            })
        })
        .await
    }

    /// Writes `content` to a file of `connection`'s server for an agent (writing files): under a
    /// temporary name beside it, renamed over it once complete. Where the
    /// person approves each write (ADR-034, ADR-039) it is written only once they approved its
    /// path and size in the app.
    #[allow(clippy::too_many_arguments)]
    pub async fn agent_write_file(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        connection: ConnectionKey,
        path: &str,
        content: Vec<u8>,
        limits: FileLimits,
        withdrawal: crate::approval::Withdrawal,
    ) -> Result<Written, AgentError> {
        let call = AgentCall {
            client: client.to_owned(),
            connection,
            capability: Capability::WriteFiles,
            action: AuditAction::WriteFile,
            request: format!("{path} ({} bytes)", content.len()),
        };
        let asked = crate::approval::ApprovalCall::WriteFile {
            path: path.to_owned(),
            bytes: content.len() as u64,
        };
        let shown = path.to_owned();
        let path = crate::files::RemotePath::new(path.as_bytes().to_vec());
        self.agent_call_approved(audit, call, asked, withdrawal, |resolved| async move {
            if content.len() > limits.write_bytes {
                return Err(format!(
                    "{} bytes is more than the {} an agent may write at once",
                    content.len(),
                    limits.write_bytes
                ));
            }
            let files = self.agent_files(&resolved).await?;
            let (_directory, mut scratch) = upload_scratch()
                .map_err(|error| format!("{shown} could not be prepared here: {error}"))?;
            std::io::Write::write_all(scratch.as_file_mut(), &content)
                .map_err(|error| format!("{shown} could not be prepared here: {error}"))?;
            let written = files
                .upload(scratch.path(), &path)
                .await
                .map_err(files_say)?;
            Ok(Written(written))
        })
        .await
    }
}

pub use crate::agents_inside::PodListing;
pub use spelaionssh_config::{AgentCluster, AgentServer, AgentTarget, AgentsWriteError};
pub use spelaionssh_store::{
    AuditAction, AuditClearable, AuditCleared, AuditOutcome, AuditPage, AuditQuery, AuditRecord,
    AuditSession, ConnectionRef, StoreError,
};

/// Whether the person confirmed, twice, turning agents on for a guarded server (MCP-8). The
/// page asks; the core refuses a guarded server without it, whichever adapter calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardedConfirmation {
    /// Not asked, or not answered twice.
    NotGiven,
    /// The person confirmed twice, knowing the server's environment type.
    GivenTwice,
}

/// Why agent access was not changed.
#[derive(Debug, thiserror::Error)]
pub enum AgentAccessError {
    #[error("there is no server {0} here")]
    UnknownServer(String),
    #[error("there is no cluster {0} here")]
    UnknownCluster(String),
    /// A guarded server (or one whose environment type cannot be told now) turns a capability
    /// on: the person must confirm twice.
    #[error(
        "{server} is a server of a guarded environment type{}: turning agents on for it needs a \
         second, explicit confirmation",
        environment.as_ref().map(|name| format!(" ({name})")).unwrap_or_default()
    )]
    NeedsSecondConfirmation {
        server: String,
        environment: Option<EnvironmentName>,
    },
    /// Interactive shells asked for a server's containers or a cluster's pods (ADR-028).
    #[error(
        "agents get shells of their own on a server itself only, never in the containers or pods \
         of {target}"
    )]
    ShellsOnAServerOnly { target: String },
    /// Approval in the app asked for a server's containers or a cluster's pods (ADR-034).
    #[error(
        "the app approves agents' commands on a server itself only, never in the containers or \
         pods of {target}"
    )]
    ApprovalOnAServerOnly { target: String },
    #[error(transparent)]
    Write(#[from] AgentsWriteError),
}

/// What the agents page shows: every server and what agents may do on it and in its
/// containers, every cluster entry and what they may do in its pods, and why the person's file
/// does not load, when it does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentServers {
    pub servers: Vec<AgentServer>,
    /// Every cluster entry (CONT-12).
    pub clusters: Vec<AgentCluster>,
    /// What holds for every agent (ADR-039).
    pub rules: AgentRules,
    /// `ssh/agents.toml` does not load: no agent gets anything, and it is not written.
    pub problem: Option<String>,
}

fn shown(key: &ConnectionKey) -> String {
    match &key.folder {
        Some(folder) => format!("{} of {}", key.id, folder.as_path().display()),
        None => key.id.to_string(),
    }
}

/// The first guarded place where setting `rule` lets agents change something they could not, or
/// not without the person's yes: its name, and its environment type's.
fn first_loosened(config: &Config, rule: AgentRule) -> Option<(String, Option<EnvironmentName>)> {
    let changes = |access: AgentAccess| {
        access.run_commands || access.write_files || access.interactive_shells
    };
    let loosened = |access: AgentAccess| match rule {
        AgentRule::ReadOnly(false) => changes(access),
        // Where each call is approved anyway, nothing changes.
        AgentRule::ApproveEveryWrite(false) => changes(access) && !access.approve_in_app,
        AgentRule::ReadOnly(true)
        | AgentRule::ApproveEveryWrite(true)
        | AgentRule::ApprovalWaitSeconds(_)
        | AgentRule::ApprovalNotice(_) => false,
    };
    let server = config
        .agent_servers()
        .into_iter()
        .find(|server| server.guarded && (loosened(server.access) || loosened(server.containers)))
        .map(|server| (shown(&server.key), server.environment));
    server.or_else(|| {
        config
            .agent_clusters()
            .into_iter()
            .find(|cluster| cluster.guarded && loosened(cluster.access))
            .map(|cluster| (cluster.key.to_string(), cluster.environment))
    })
}

impl Core {
    /// Every server, with what agents may do on it, as the configuration last loaded says.
    pub fn agent_servers(&self) -> AgentServers {
        self.with_config(|config| AgentServers {
            servers: config.agent_servers(),
            clusters: config.agent_clusters(),
            rules: config.agent_rules(),
            problem: config.agents_problem().map(ToString::to_string),
        })
    }

    /// Turns one thing on or off for agents on `target` (a server, its containers, or a cluster
    /// entry's pods) in the person's `ssh/agents.toml` (MCP-2, CONT-12), and leaves the rest as
    /// the file says it now, whatever the caller last read (SSH-368). On a guarded server, its
    /// containers or a guarded cluster entry, turning a capability on, or the person's approval
    /// off, is refused unless `confirmation` is [`GuardedConfirmation::GivenTwice`] (MCP-8,
    /// ADR-034), which confirms this change alone. The caller reloads the configuration
    /// afterwards.
    pub fn change_agent_access(
        &self,
        target: &AgentTarget,
        change: AgentChange,
        confirmation: GuardedConfirmation,
    ) -> Result<(), AgentAccessError> {
        let personal = self.with_config(|config| config.personal_folder().to_path_buf());
        let (shown_as, guarded, environment) = match target {
            AgentTarget::Server(key) | AgentTarget::Containers(key) => {
                let server = self
                    .with_config(|config| {
                        config
                            .agent_servers()
                            .into_iter()
                            .find(|server| &server.key == key)
                    })
                    .ok_or_else(|| AgentAccessError::UnknownServer(shown(key)))?;
                (shown(key), server.guarded, server.environment)
            }
            AgentTarget::Cluster(key) => {
                let cluster = self
                    .with_config(|config| {
                        config
                            .agent_clusters()
                            .into_iter()
                            .find(|cluster| &cluster.key == key)
                    })
                    .ok_or_else(|| AgentAccessError::UnknownCluster(key.to_string()))?;
                (key.to_string(), cluster.guarded, cluster.environment)
            }
        };
        // An agent's shell and approval in the app are a server's alone (ADR-028, ADR-034):
        // never its containers' or a cluster's.
        match target {
            AgentTarget::Server(_) => {}
            AgentTarget::Containers(_) | AgentTarget::Cluster(_) if change.on => {
                match change.switch {
                    AgentSwitch::InteractiveShells => {
                        return Err(AgentAccessError::ShellsOnAServerOnly { target: shown_as });
                    }
                    AgentSwitch::ApproveInApp => {
                        return Err(AgentAccessError::ApprovalOnAServerOnly { target: shown_as });
                    }
                    AgentSwitch::RunCommands | AgentSwitch::ReadFiles | AgentSwitch::WriteFiles => {
                    }
                }
            }
            AgentTarget::Containers(_) | AgentTarget::Cluster(_) => {}
        }
        spelaionssh_config::change_agent_access(&personal, target, change, |before| {
            match confirmation {
                GuardedConfirmation::GivenTwice => Ok(()),
                GuardedConfirmation::NotGiven if guarded && change.loosens(before) => {
                    Err(AgentAccessError::NeedsSecondConfirmation {
                        server: shown_as,
                        environment,
                    })
                }
                GuardedConfirmation::NotGiven => Ok(()),
            }
        })
    }

    /// Sets what holds for every agent (ADR-039), in the person's `ssh/agents.toml`. Turning
    /// read-only off, or asking before every write, is refused unless `confirmation` is
    /// [`GuardedConfirmation::GivenTwice`] when a guarded server, its containers or a guarded
    /// cluster is one where agents could then run, write or type again, or do it unasked
    /// (MCP-8). Turning one on never asks. The caller reloads the configuration afterwards.
    pub fn set_agent_rule(
        &self,
        rule: AgentRule,
        confirmation: GuardedConfirmation,
    ) -> Result<(), AgentAccessError> {
        let (personal, loosened) = self.with_config(|config| {
            (
                config.personal_folder().to_path_buf(),
                first_loosened(config, rule),
            )
        });
        match (confirmation, loosened) {
            (GuardedConfirmation::NotGiven, Some((server, environment))) => {
                return Err(AgentAccessError::NeedsSecondConfirmation {
                    server,
                    environment,
                });
            }
            (GuardedConfirmation::NotGiven, None) | (GuardedConfirmation::GivenTwice, _) => {}
        }
        spelaionssh_config::set_agent_rule(&personal, rule)?;
        Ok(())
    }

    /// The audit's latest entries `query` keeps, the latest first, from the person's local
    /// store, and how many its filters keep in all: what agents asked, and how each call ended
    /// (MCP-5).
    pub async fn agent_audit(&self, query: AuditQuery) -> Result<AuditPage, StoreError> {
        self.audit_store().await?.audit_page(query).await
    }

    /// The `limit` latest runs of the MCP server, the one that called last first.
    pub async fn agent_audit_sessions(
        &self,
        limit: usize,
    ) -> Result<Vec<AuditSession>, StoreError> {
        self.audit_store().await?.audit_sessions(limit).await
    }

    /// The person's local store, whose audit the page reads.
    pub(crate) async fn audit_store(&self) -> Result<Store, StoreError> {
        let file = self.with_config(|config| {
            config
                .personal_folder()
                .join("ssh")
                .join(spelaionssh_store::FILE_NAME)
        });
        Store::open(file).await
    }
}

#[cfg(test)]
mod scratch_tests {
    use super::*;
    #[test]
    fn upload_scratch_is_private_exclusive_and_removed_after_use() {
        let (first, file) = upload_scratch().unwrap();
        let (second, other) = upload_scratch().unwrap();
        assert_ne!(first.path(), second.path());
        assert_ne!(file.path(), other.path());
        assert_eq!(file.path().parent(), Some(first.path()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                first.path().metadata().unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                file.path().metadata().unwrap().permissions().mode() & 0o077,
                0
            );
        }
        let path = first.path().to_owned();
        drop(file);
        drop(first);
        assert!(!path.exists());
        assert!(other.path().is_file());
    }
}
