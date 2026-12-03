//! Agent access and the audit in the core (SSH-60, ADR-011, MCP-2, MCP-5). Every adapter that
//! serves agents (`spelaionssh mcp`) goes through here, so the rules hold whoever calls:
//!
//! - **Agents get nothing by default.** A server the person's `ssh/agents.toml` does not turn a
//!   capability on for is invisible: it is not listed, and a call naming it is refused with the
//!   same words as one naming a server that does not exist.
//! - **Each capability is checked alone**: running commands, reading files, writing files.
//! - **A team folder's server is used as a person's would be**: trusted and unchanged, every
//!   variable given (the configuration's own gate).
//! - **Every call is audited before its result is returned**, a refused one too. If the entry
//!   cannot be written, the result is dropped and the agent gets an error: no call goes
//!   unrecorded.
//! - **No entry holds a secret**: what the agent asked, and the core's own words for how it
//!   ended. Never a password, never what a server printed.

use std::future::Future;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use spelaionssh_config::{AgentAccess, ConnectionKey, ResolveError, ResolvedConnection};
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome, ConnectionRef, Store};

use crate::Core;

/// What an agent may be allowed to do on a server, each turned on alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    RunCommands,
    ReadFiles,
    WriteFiles,
}

impl Capability {
    fn granted(self, access: AgentAccess) -> bool {
        match self {
            Capability::RunCommands => access.run_commands,
            Capability::ReadFiles => access.read_files,
            Capability::WriteFiles => access.write_files,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Capability::RunCommands => "running commands",
            Capability::ReadFiles => "reading files",
            Capability::WriteFiles => "writing files",
        }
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
    /// Allowed, and it failed: the core's own words.
    #[error("{message}")]
    Failed { message: String },
    /// The audit entry could not be written: nothing is returned without it.
    #[error("the call was not recorded in the audit, so its result is not returned: {message}")]
    NotAudited { message: String },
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

fn connection_ref(key: &ConnectionKey) -> ConnectionRef {
    ConnectionRef {
        folder: key.folder.as_ref().map(|root| root.as_path().to_path_buf()),
        id: key.id.to_string(),
    }
}

impl Core {
    /// The connections agents may see, with what each allows, audited as a call of `client`.
    /// The rest are not listed.
    pub async fn agent_connections(
        &self,
        audit: &dyn AuditLog,
        client: &str,
    ) -> Result<Vec<(ConnectionKey, AgentAccess)>, AgentError> {
        let visible = self.agent_access_list();
        let entry = AuditEntry {
            at: SystemTime::now(),
            client: client.to_owned(),
            connection: None,
            action: AuditAction::ListConnections,
            request: String::new(),
            outcome: AuditOutcome::Done,
            message: format!("{} connections", visible.len()),
        };
        audit
            .append(entry)
            .await
            .map_err(|message| AgentError::NotAudited { message })?;
        Ok(visible)
    }

    /// Runs one call of an agent: checks that agents see the server and that the call's
    /// capability is on, resolves the connection through the configuration's gate, runs `run`
    /// with it, and appends the audit entry, of a refusal too, before returning. `run`'s error
    /// is the core's or the adapter's own words, never a secret.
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
        let checked = self.agent_check(&call);
        let outcome = match checked {
            Err(refusal) => Err((AuditOutcome::Refused, refusal)),
            Ok(connection) => match run(connection).await {
                Ok(result) => Ok(result),
                Err(message) => Err((AuditOutcome::Failed, AgentError::Failed { message })),
            },
        };
        let (audit_outcome, message) = match &outcome {
            Ok(result) => (AuditOutcome::Done, result.audit_message()),
            Err((kind, error)) => (*kind, error.to_string()),
        };
        let entry = AuditEntry {
            at: SystemTime::now(),
            client: call.client.clone(),
            connection: Some(connection_ref(&call.connection)),
            action: call.action,
            request: call.request.clone(),
            outcome: audit_outcome,
            message,
        };
        audit
            .append(entry)
            .await
            .map_err(|message| AgentError::NotAudited { message })?;
        outcome.map_err(|(_, error)| error)
    }

    /// Whether the call may run, and the connection it runs on.
    fn agent_check(&self, call: &AgentCall) -> Result<ResolvedConnection, AgentError> {
        let id = call.connection.id.to_string();
        let access = self.with_config(|config| config.agent_access(&call.connection));
        if !access.any() {
            return Err(AgentError::NotVisible { id });
        }
        if !call.capability.granted(access) {
            return Err(AgentError::NotGranted {
                id,
                capability: call.capability.name(),
            });
        }
        let connection = self
            .with_config(|config| config.resolve(&call.connection))
            .map_err(AgentError::NotResolved)?;
        // The resolved connection carries the same access, read from the same file; checked
        // again, so nothing between the two reads can widen it.
        if !call.capability.granted(connection.agent_access) {
            return Err(AgentError::NotGranted {
                id,
                capability: call.capability.name(),
            });
        }
        Ok(connection)
    }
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
    /// a person or another view reaches it, and nothing of it reaches an input group.
    pub async fn agent_run_command(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        connection: ConnectionKey,
        command: &str,
        limits: CommandLimits,
    ) -> Result<CommandOutput, AgentError> {
        let call = AgentCall {
            client: client.to_owned(),
            connection,
            capability: Capability::RunCommands,
            action: AuditAction::RunCommand,
            request: command.to_owned(),
        };
        let command = command.to_owned();
        self.agent_call(audit, call, |resolved| async move {
            let (mut channel, lease) = self.agent_channel(&resolved).await?;
            channel
                .exec(&command)
                .await
                .map_err(|error| format!("the command could not start: {error}"))?;
            // No input: the command reads end of file at once.
            let _ = channel.eof().await;
            let mut output = CommandOutput {
                stdout: Vec::new(),
                stderr: Vec::new(),
                exit: CommandExit::Unknown,
                truncated: false,
                timed_out: false,
            };
            let keep = |into: &mut Vec<u8>, bytes: Vec<u8>, truncated: &mut bool| {
                let room = limits.output_bytes.saturating_sub(into.len());
                if bytes.len() > room {
                    *truncated = true;
                }
                into.extend_from_slice(&bytes[..bytes.len().min(room)]);
            };
            let deadline = tokio::time::Instant::now() + limits.timeout;
            loop {
                match tokio::time::timeout_at(deadline, channel.next()).await {
                    Err(_) => {
                        output.timed_out = true;
                        break;
                    }
                    Ok(None) => break,
                    Ok(Some(event)) => match event {
                        spelaion_transport::ChannelEvent::Data(bytes) => {
                            keep(&mut output.stdout, bytes, &mut output.truncated);
                        }
                        spelaion_transport::ChannelEvent::Stderr(bytes) => {
                            keep(&mut output.stderr, bytes, &mut output.truncated);
                        }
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
            drop(lease);
            Ok(output)
        })
        .await
    }
}
