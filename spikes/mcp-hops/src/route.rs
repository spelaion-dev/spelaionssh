//! The route: every hop is an SSH connection of its own, carried by a `direct-tcpip` channel
//! of the hop before it (as in `spikes/ssh-hops`). Unlike that spike, every hop's host key is
//! checked against the app's known-hosts file, and an unknown one goes to `Interaction`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use russh::client::{self, Handle};
use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::{HashAlg, PublicKey};
use tokio::net::TcpStream;

use crate::config::{AgentKind, Connection};
use crate::interaction::{Answer, HostKeyQuestion, Interaction};

#[cfg(windows)]
const OPENSSH_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";

/// Why a route could not be opened. Every message names the hop counted from 1 and, when a
/// person has to do something, what to do. None holds a secret.
#[derive(Debug, thiserror::Error)]
pub enum RouteError {
    #[error(
        "Refused: {} presented a host key that has not been accepted: {} {}. \
         spelaionssh mcp never asks for confirmation. Open this connection once in the \
         SpelaionSSH app, check the fingerprint and accept the key there, then call again.",
        .0.whereabouts(), .0.algorithm, .0.fingerprint
    )]
    UnknownHostKey(HostKeyQuestion),

    #[error(
        "Blocked: {} presented a host key different from the one accepted in {} at line {}: \
         now {} {}. This can be an attack. Nothing accepts a changed key: if the server's key \
         really changed, remove that line deliberately, then accept the new key in the app.",
        .question.whereabouts(), .file.display(), .line, .question.algorithm, .question.fingerprint
    )]
    HostKeyChanged {
        question: HostKeyQuestion,
        file: PathBuf,
        line: usize,
    },

    #[error("Refused: {whereabouts} presented a certificate; this spike only checks plain keys.")]
    Certificate { whereabouts: String },

    #[error("Could not read the known-hosts file {}: {message}", .file.display())]
    KnownHosts { file: PathBuf, message: String },

    #[error("Could not reach hop 1 ({address}) of connection \"{connection}\": {message}")]
    Tcp {
        connection: String,
        address: String,
        message: String,
    },

    #[error(
        "Hop {hop} ({address}) of connection \"{connection}\" refused to open a channel to hop {next} ({next_address}): {message}"
    )]
    Forward {
        connection: String,
        hop: usize,
        address: String,
        next: usize,
        next_address: String,
        message: String,
    },

    #[error(
        "Refused: connection \"{connection}\" authenticates with {agent}, which is not \
         running or cannot be reached ({message}). spelaionssh mcp never asks for a \
         passphrase or a password: start the agent and load the key into it, then call again."
    )]
    AgentUnavailable {
        connection: String,
        agent: &'static str,
        message: String,
    },

    #[error(
        "Refused: connection \"{connection}\" authenticates with the key {}, which {agent} \
         does not hold (it holds {held} keys, none of them this one). spelaionssh mcp never reads a private key \
         or asks for its passphrase: load the key into the agent, then call again.",
        .identity.display()
    )]
    AgentMissingKey {
        connection: String,
        agent: &'static str,
        identity: PathBuf,
        held: usize,
    },

    #[error("Could not read the public key {}: {message}", .identity.display())]
    Identity { identity: PathBuf, message: String },

    #[error("Hop {hop} ({address}) of connection \"{connection}\" did not accept the key.")]
    AuthRefused {
        connection: String,
        hop: usize,
        address: String,
    },

    #[error("SSH failed at hop {hop} ({address}) of connection \"{connection}\": {message}")]
    Ssh {
        connection: String,
        hop: usize,
        address: String,
        message: String,
    },

    /// Only what russh gives a handler when the error is its own.
    #[error("SSH: {0}")]
    Russh(#[from] russh::Error),
}

/// One hop's handler: checks the host key, then lets russh go on.
pub struct Checker<I: Interaction> {
    question: HostKeyQuestion,
    known_hosts: PathBuf,
    interaction: Arc<I>,
}

impl<I: Interaction> client::Handler for Checker<I> {
    type Error = RouteError;

    async fn check_server_key(
        &mut self,
        offered: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = match offered {
            russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } => key,
            russh::keys::PublicKeyOrCertificate::Certificate(_) => {
                return Err(RouteError::Certificate {
                    whereabouts: self.question.whereabouts(),
                });
            }
        };
        let mut question = self.question.clone();
        question.algorithm = key.algorithm().to_string();
        question.fingerprint = key.fingerprint(HashAlg::Sha256).to_string();

        let file = &self.known_hosts;
        match russh::keys::check_known_hosts_path(&question.host, question.port, key, file) {
            Ok(true) => Ok(true),
            Ok(false) => match self.interaction.unknown_host_key(&question).await {
                Answer::Accept => {
                    russh::keys::known_hosts::learn_known_hosts_path(
                        &question.host,
                        question.port,
                        key,
                        file,
                    )
                    .map_err(|e| RouteError::KnownHosts {
                        file: file.clone(),
                        message: e.to_string(),
                    })?;
                    Ok(true)
                }
                Answer::Refuse => Err(RouteError::UnknownHostKey(question)),
            },
            Err(russh::keys::Error::KeyChanged { line }) => Err(RouteError::HostKeyChanged {
                question,
                file: file.clone(),
                line,
            }),
            Err(other) => Err(RouteError::KnownHosts {
                file: file.clone(),
                message: other.to_string(),
            }),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct HopTiming {
    pub hop: String,
    pub transport_ms: f64,
    pub handshake_ms: f64,
    pub auth_ms: f64,
}

pub struct Route<I: Interaction> {
    /// One handle per hop, the target last. Earlier hops must stay alive: they carry the rest.
    pub hops: Vec<Handle<Checker<I>>>,
    pub timings: Vec<HopTiming>,
    pub total: Duration,
}

impl<I: Interaction> Route<I> {
    pub fn target(&self) -> &Handle<Checker<I>> {
        self.hops.last().expect("a route has at least one hop")
    }

    pub fn is_closed(&self) -> bool {
        self.hops.iter().any(|h| h.is_closed())
    }

    pub async fn close(&self) {
        for hop in self.hops.iter().rev() {
            let _ = hop
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
        }
    }
}

type Agent = AgentClient<Box<dyn AgentStream + Send + Unpin + 'static>>;

async fn open_agent(connection: &Connection) -> Result<Agent, RouteError> {
    let unavailable = |message: String| RouteError::AgentUnavailable {
        connection: connection.name.clone(),
        agent: connection.agent.label(),
        message,
    };
    match connection.agent {
        #[cfg(windows)]
        AgentKind::Pageant => AgentClient::connect_pageant()
            .await
            .map(|a| a.dynamic())
            .map_err(|e| unavailable(e.to_string())),
        #[cfg(windows)]
        AgentKind::Openssh => AgentClient::connect_named_pipe(OPENSSH_PIPE)
            .await
            .map(|a| a.dynamic())
            .map_err(|e| unavailable(e.to_string())),
        #[cfg(not(windows))]
        _ => Err(unavailable("only Windows agents in this spike".into())),
    }
}

pub async fn connect<I: Interaction>(
    connection: &Connection,
    known_hosts: &std::path::Path,
    interaction: Arc<I>,
) -> Result<Route<I>, RouteError> {
    let started = Instant::now();
    let identity: PublicKey =
        russh::keys::load_public_key(&connection.identity).map_err(|e| RouteError::Identity {
            identity: connection.identity.clone(),
            message: e.to_string(),
        })?;

    // The agent is checked before any network: it is the cheaper refusal.
    let mut agent = open_agent(connection).await?;
    let held = agent
        .request_identities()
        .await
        .map_err(|e| RouteError::AgentUnavailable {
            connection: connection.name.clone(),
            agent: connection.agent.label(),
            message: e.to_string(),
        })?;
    if !held
        .iter()
        .any(|k| k.public_key().key_data() == identity.key_data())
    {
        return Err(RouteError::AgentMissingKey {
            connection: connection.name.clone(),
            agent: connection.agent.label(),
            identity: connection.identity.clone(),
            held: held.len(),
        });
    }

    let config = Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    });
    let count = connection.hops.len();
    let mut hops: Vec<Handle<Checker<I>>> = Vec::new();
    let mut timings = Vec::new();

    for (index, hop) in connection.hops.iter().enumerate() {
        let address = hop.to_string();
        let checker = Checker {
            question: HostKeyQuestion {
                connection: connection.name.clone(),
                hop: index,
                hops: count,
                host: hop.host.clone(),
                port: hop.port,
                algorithm: String::new(),
                fingerprint: String::new(),
            },
            known_hosts: known_hosts.to_path_buf(),
            interaction: interaction.clone(),
        };
        let ssh_error = |e: RouteError| match e {
            RouteError::Russh(inner) => RouteError::Ssh {
                connection: connection.name.clone(),
                hop: index + 1,
                address: address.clone(),
                message: inner.to_string(),
            },
            other => other,
        };

        let t0 = Instant::now();
        let (mut handle, transport) = match hops.last() {
            None => {
                let socket = TcpStream::connect((hop.host.as_str(), hop.port))
                    .await
                    .map_err(|e| RouteError::Tcp {
                        connection: connection.name.clone(),
                        address: address.clone(),
                        message: e.to_string(),
                    })?;
                socket.set_nodelay(true).ok();
                let transport = t0.elapsed();
                let handle = client::connect_stream(config.clone(), socket, checker)
                    .await
                    .map_err(ssh_error)?;
                (handle, transport)
            }
            Some(previous) => {
                let channel = previous
                    .channel_open_direct_tcpip(
                        hop.host.clone(),
                        u32::from(hop.port),
                        "127.0.0.1",
                        0,
                    )
                    .await
                    .map_err(|e| RouteError::Forward {
                        connection: connection.name.clone(),
                        hop: index,
                        address: connection.hops[index - 1].to_string(),
                        next: index + 1,
                        next_address: address.clone(),
                        message: e.to_string(),
                    })?;
                let transport = t0.elapsed();
                let handle = client::connect_stream(config.clone(), channel.into_stream(), checker)
                    .await
                    .map_err(ssh_error)?;
                (handle, transport)
            }
        };
        let handshake = t0.elapsed() - transport;

        let t1 = Instant::now();
        let hash = if identity.algorithm().is_rsa() {
            handle
                .best_supported_rsa_hash()
                .await
                .map_err(|e| ssh_error(e.into()))?
                .flatten()
        } else {
            None
        };
        let result = handle
            .authenticate_publickey_with(&connection.user, identity.clone(), hash, &mut agent)
            .await
            .map_err(|e| RouteError::Ssh {
                connection: connection.name.clone(),
                hop: index + 1,
                address: address.clone(),
                message: format!("signing with {}: {e}", connection.agent.label()),
            })?;
        if !result.success() {
            return Err(RouteError::AuthRefused {
                connection: connection.name.clone(),
                hop: index + 1,
                address,
            });
        }
        timings.push(HopTiming {
            hop: address,
            transport_ms: ms(transport),
            handshake_ms: ms(handshake),
            auth_ms: ms(t1.elapsed()),
        });
        hops.push(handle);
    }
    Ok(Route {
        hops,
        timings,
        total: started.elapsed(),
    })
}

pub fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 1000.0 * 10.0).round() / 10.0
}
