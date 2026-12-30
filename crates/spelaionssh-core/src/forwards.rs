//! Port forwards (FWD-1, FWD-2, FWD-3, SSH-67): local, remote and dynamic (SOCKS5) forwards as
//! jobs of the core, each with one lifecycle ([`ForwardState`]), on its server's connection:
//! the one its sessions use, or one held open for it with no terminal (`Routes::hold`). A
//! forward's `direct-tcpip` channels take no session slot (ADR-021).
//!
//! - **Local and dynamic forwards listen on `127.0.0.1` only**: nobody else on the network can
//!   use them.
//! - **A remote forward** asks the server to listen on its own `127.0.0.1` (`localhost`); each
//!   connection there comes back and is connected to the forward's target from this machine.
//! - **Nothing reopens on its own**: a forward whose connection ends is `Failed`, with why, and
//!   stays so until the person starts it again.
//! - **A Kubernetes forward** (CONT-9, SSH-103) is `kubectl port-forward`'s, run by
//!   [`crate::kube::Kubectl::port_forward`]: listed here with the others, and `Failed` with
//!   `kubectl`'s message when it exits.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use spelaion_transport::{Connection, Target};
use spelaionssh_config::ConnectionKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::routes::Held;
use crate::said::Said;
use crate::session::LifeId;
use crate::under_way::UpdateInstalling;

/// A forward, as the core names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ForwardId(pub u64);

/// What a forward does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Forward {
    /// Listens on `127.0.0.1:port` (0: a free port) and connects each connection to
    /// `to_host:to_port` from the server.
    Local {
        port: u16,
        to_host: String,
        to_port: u16,
    },
    /// The server listens on its `127.0.0.1:port` (0: a port it chooses) and each connection
    /// there is connected to `to_host:to_port` from this machine.
    Remote {
        port: u32,
        to_host: String,
        to_port: u16,
    },
    /// A SOCKS5 proxy on `127.0.0.1:port` (0: a free port): each connection asks where to go,
    /// and goes there from the server.
    Dynamic { port: u16 },
    /// `kubectl port-forward` on `127.0.0.1:port` (0: a free port) to `to_port` of a pod or a
    /// service of `namespace`, in `context` (CONT-9, SSH-103).
    Kubernetes {
        port: u16,
        context: String,
        namespace: String,
        target: KubeTarget,
        to_port: u16,
    },
}

impl Forward {
    /// The forward a checked entry of a server's files gives: a local or remote one where it
    /// goes, a dynamic one nothing more. `None` for an entry the files did not check.
    pub fn of_entry(entry: &spelaionssh_config::ForwardEntry) -> Option<Self> {
        use spelaionssh_config::ForwardKind;
        match (entry.kind, entry.to_host.clone(), entry.to_port) {
            (ForwardKind::Local, Some(to_host), Some(to_port)) => Some(Self::Local {
                port: entry.port,
                to_host,
                to_port,
            }),
            (ForwardKind::Remote, Some(to_host), Some(to_port)) => Some(Self::Remote {
                port: u32::from(entry.port),
                to_host,
                to_port,
            }),
            (ForwardKind::Dynamic, _, _) => Some(Self::Dynamic { port: entry.port }),
            (ForwardKind::Local | ForwardKind::Remote, _, _) => None,
        }
    }
}

/// What a Kubernetes forward reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KubeTarget {
    Pod(String),
    Service(String),
}

/// Whose forward it is: a server's, on its connection, or a cluster's, through `kubectl`.
/// Why a forward was refused before it started ([`crate::Core::open_forward`]).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenForwardError {
    /// A Kubernetes forward runs `kubectl`: it is not opened on a server.
    #[error("a Kubernetes forward runs kubectl; it is not opened on a server")]
    Kubernetes,
    /// The server does not resolve now.
    #[error(transparent)]
    Resolve(spelaionssh_config::ResolveError),
    /// A password of the route could not be read: why, for the person (it never holds one).
    #[error("{}", .0.for_person())]
    Secrets(crate::secrets::SecretError),
    /// Reading the route's passwords stopped before it ended.
    #[error("reading the route's passwords stopped")]
    SecretsStopped,
    /// A Telnet device has no forwards.
    #[error("a Telnet device has no forwards")]
    Telnet,
    #[error(transparent)]
    UpdateInstalling(#[from] UpdateInstalling),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardOwner {
    Connection(ConnectionKey),
    /// A cluster, by the kubeconfig context its forward names.
    Cluster {
        context: String,
    },
}

/// A forward's lifecycle: one enum, its transitions in [`Forwards`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardState {
    /// Connecting, or asking for its listener.
    Opening,
    /// Listening: on this machine's `127.0.0.1:port` (local, dynamic) or on the server's
    /// (remote).
    Listening { port: u32 },
    /// It could not listen, or its connection ended. Nothing reopens it.
    Failed { message: Said },
    /// Stopped by the person.
    Stopped,
}

impl ForwardState {
    /// Opening or listening: not finished.
    pub fn is_live(&self) -> bool {
        match self {
            Self::Opening | Self::Listening { .. } => true,
            Self::Failed { .. } | Self::Stopped => false,
        }
    }
}

/// A forward, as a window lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardSummary {
    pub id: ForwardId,
    pub owner: ForwardOwner,
    pub forward: Forward,
    pub state: ForwardState,
}

/// A forward's state changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardEvent {
    pub id: ForwardId,
    pub state: ForwardState,
}

/// What started a forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartedBy {
    /// The person, or a tool of theirs.
    Itself,
    /// A session of its server, which it ends with (SSH-174), in this life of it.
    Session(LifeId),
}

struct Entry {
    owner: ForwardOwner,
    forward: Forward,
    state: ForwardState,
    by: StartedBy,
    task: Option<JoinHandle<()>>,
    /// A task that serves it from elsewhere (a tool's forward), stopped with it.
    abort: Option<tokio::task::AbortHandle>,
}

#[derive(Default)]
struct State {
    next: u64,
    entries: HashMap<ForwardId, Entry>,
    listeners: Vec<mpsc::UnboundedSender<ForwardEvent>>,
    /// None more starts by itself ([`Forwards::hold`]).
    held: bool,
}

/// The core's forwards, for every window. Cloning it shares them.
#[derive(Clone, Default)]
pub struct Forwards {
    state: Arc<Mutex<State>>,
}

impl Forwards {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Every change of every forward, from now on.
    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<ForwardEvent> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.lock().listeners.push(sender);
        receiver
    }

    /// Every forward, oldest first.
    pub fn list(&self) -> Vec<ForwardSummary> {
        let state = self.lock();
        let mut list: Vec<ForwardSummary> = state
            .entries
            .iter()
            .map(|(id, entry)| ForwardSummary {
                id: *id,
                owner: entry.owner.clone(),
                forward: entry.forward.clone(),
                state: entry.state.clone(),
            })
            .collect();
        list.sort_by_key(|summary| summary.id);
        list
    }

    pub fn state(&self, id: ForwardId) -> Option<ForwardState> {
        self.lock()
            .entries
            .get(&id)
            .map(|entry| entry.state.clone())
    }

    /// The forwards opening or listening. A session's own too, with its session's life: one goes
    /// on when its session disconnects, until the tab is closed.
    pub(crate) fn live(&self) -> Vec<(ForwardId, Option<LifeId>)> {
        let state = self.lock();
        state
            .entries
            .iter()
            .filter(|(_, entry)| entry.state.is_live())
            .map(|(id, entry)| match entry.by {
                StartedBy::Itself => (*id, None),
                StartedBy::Session(life) => (*id, Some(life)),
            })
            .collect()
    }

    /// From now until `held` is `false` again, none starts but a session's own. Those there go on.
    pub(crate) fn hold(&self, held: bool) {
        self.lock().held = held;
    }

    /// A new forward, `Opening`, before its connection is asked for. Refused while an update of
    /// the app is installed, which would cut it (SSH-424); a session's own is not, as its session
    /// was live before.
    pub(crate) fn opening(
        &self,
        owner: ForwardOwner,
        forward: Forward,
        by: StartedBy,
    ) -> Result<ForwardId, UpdateInstalling> {
        let mut state = self.lock();
        if state.held && by == StartedBy::Itself {
            return Err(UpdateInstalling);
        }
        state.next += 1;
        let id = ForwardId(state.next);
        state.entries.insert(
            id,
            Entry {
                owner,
                forward,
                state: ForwardState::Opening,
                by,
                task: None,
                abort: None,
            },
        );
        announce(&mut state, id, ForwardState::Opening);
        Ok(id)
    }

    /// Moves `id` to `next`, unless the person stopped it meanwhile.
    pub(crate) fn set(&self, id: ForwardId, next: ForwardState) {
        let mut state = self.lock();
        let Some(entry) = state.entries.get_mut(&id) else {
            return;
        };
        if entry.state == ForwardState::Stopped {
            return;
        }
        entry.state = next.clone();
        announce(&mut state, id, next);
    }

    /// Runs `forward` on `held`: listens, and serves each connection until stopped or until
    /// the connection ends.
    pub(crate) fn start(&self, id: ForwardId, forward: Forward, held: Held) {
        let forwards = self.clone();
        let task = tokio::spawn(async move {
            let Held { connection, lease } = held;
            let ended = connection.clone();
            let result = tokio::select! {
                result = serve(&forwards, id, &forward, &connection) => result,
                state = ended.ended() => Err(format!("the connection ended: {state:?}")),
            };
            if let Err(message) = result {
                let message = message.into();
                forwards.set(id, ForwardState::Failed { message });
            }
            drop(lease);
        });
        let mut state = self.lock();
        match state.entries.get_mut(&id) {
            Some(entry) if entry.state != ForwardState::Stopped => entry.task = Some(task),
            // Stopped while it was being opened.
            Some(_) | None => task.abort(),
        }
    }

    /// Gives `id` the task that serves it, so that stopping it stops the task (a tool's
    /// forward, SSH-127). Stopped meanwhile: the task is stopped at once.
    pub(crate) fn attach(&self, id: ForwardId, task: tokio::task::AbortHandle) {
        let mut state = self.lock();
        match state.entries.get_mut(&id) {
            Some(entry) if entry.state != ForwardState::Stopped => entry.abort = Some(task),
            Some(_) | None => task.abort(),
        }
    }

    /// Stops a forward: its listener closes, its connections end, and its hold of the server's
    /// connection is let go. A finished one is left as it is.
    pub fn stop(&self, id: ForwardId) {
        let mut state = self.lock();
        let Some(entry) = state.entries.get_mut(&id) else {
            return;
        };
        if let Some(task) = entry.task.take() {
            task.abort();
        }
        if let Some(abort) = entry.abort.take() {
            abort.abort();
        }
        match entry.state {
            ForwardState::Opening | ForwardState::Listening { .. } => {
                entry.state = ForwardState::Stopped;
                announce(&mut state, id, ForwardState::Stopped);
            }
            ForwardState::Failed { .. } | ForwardState::Stopped => {}
        }
    }

    /// Forgets the forwards that are stopped or failed. Returns how many.
    pub fn clear_finished(&self) -> usize {
        let mut state = self.lock();
        let before = state.entries.len();
        state.entries.retain(|_, entry| {
            !matches!(
                entry.state,
                ForwardState::Failed { .. } | ForwardState::Stopped
            )
        });
        before - state.entries.len()
    }
}

fn announce(state: &mut State, id: ForwardId, next: ForwardState) {
    state.listeners.retain(|listener| {
        listener
            .send(ForwardEvent {
                id,
                state: next.clone(),
            })
            .is_ok()
    });
}

/// Listens and serves until something fails; never returns otherwise.
async fn serve(
    forwards: &Forwards,
    id: ForwardId,
    forward: &Forward,
    connection: &Connection,
) -> Result<(), String> {
    match forward {
        Forward::Kubernetes { .. } => {
            Err("a Kubernetes forward is kubectl's, not a server connection's".into())
        }
        Forward::Local {
            port,
            to_host,
            to_port,
        } => {
            let listener = listen(*port).await?;
            forwards.set(
                id,
                ForwardState::Listening {
                    port: u32::from(listener.local_addr().map_err(|e| e.to_string())?.port()),
                },
            );
            let target = Target {
                host: to_host.clone(),
                port: *to_port,
            };
            loop {
                let (client, _) = listener.accept().await.map_err(|e| e.to_string())?;
                let (connection, target) = (connection.clone(), target.clone());
                tokio::spawn(async move {
                    if let Ok(mut remote) = connection.open_direct_tcpip(&target).await {
                        let mut client = client;
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut remote).await;
                    }
                });
            }
        }
        Forward::Dynamic { port } => {
            let listener = listen(*port).await?;
            forwards.set(
                id,
                ForwardState::Listening {
                    port: u32::from(listener.local_addr().map_err(|e| e.to_string())?.port()),
                },
            );
            loop {
                let (client, _) = listener.accept().await.map_err(|e| e.to_string())?;
                let connection = connection.clone();
                tokio::spawn(async move {
                    let _ = socks5(client, &connection).await;
                });
            }
        }
        Forward::Remote {
            port,
            to_host,
            to_port,
        } => {
            let mut remote = connection
                .forward_remote("localhost", *port)
                .await
                .map_err(|error| error.to_string())?;
            forwards.set(
                id,
                ForwardState::Listening {
                    port: remote.port(),
                },
            );
            loop {
                let Some(mut stream) = remote.accept().await else {
                    return Err("the server stopped forwarding".into());
                };
                let (host, port) = (to_host.clone(), *to_port);
                tokio::spawn(async move {
                    if let Ok(mut local) = TcpStream::connect((host.as_str(), port)).await {
                        let _ = tokio::io::copy_bidirectional(&mut stream, &mut local).await;
                    }
                });
            }
        }
    }
}

/// A listener on `127.0.0.1:port`: never on another address.
async fn listen(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port))
        .await
        .map_err(|error| format!("could not listen on 127.0.0.1:{port}: {error}"))
}

/// One SOCKS5 client (RFC 1928): no authentication, `CONNECT` to an IPv4, IPv6 or a name,
/// which the server resolves. Anything else is refused.
async fn socks5(mut client: TcpStream, connection: &Connection) -> std::io::Result<()> {
    let refuse = || std::io::Error::other("not a SOCKS5 CONNECT");
    let mut head = [0u8; 2];
    client.read_exact(&mut head).await?;
    if head[0] != 5 {
        return Err(refuse());
    }
    let mut methods = vec![0u8; usize::from(head[1])];
    client.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        client.write_all(&[5, 0xff]).await?;
        return Err(refuse());
    }
    client.write_all(&[5, 0]).await?;
    let mut request = [0u8; 4];
    client.read_exact(&mut request).await?;
    if request[0] != 5 || request[1] != 1 {
        // Only CONNECT: "command not supported".
        client.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Err(refuse());
    }
    let host = match request[3] {
        1 => {
            let mut address = [0u8; 4];
            client.read_exact(&mut address).await?;
            Ipv4Addr::from(address).to_string()
        }
        4 => {
            let mut address = [0u8; 16];
            client.read_exact(&mut address).await?;
            Ipv6Addr::from(address).to_string()
        }
        3 => {
            let mut length = [0u8; 1];
            client.read_exact(&mut length).await?;
            let mut name = vec![0u8; usize::from(length[0])];
            client.read_exact(&mut name).await?;
            String::from_utf8(name).map_err(|_| refuse())?
        }
        _ => {
            client.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            return Err(refuse());
        }
    };
    let mut port = [0u8; 2];
    client.read_exact(&mut port).await?;
    let target = Target {
        host,
        port: u16::from_be_bytes(port),
    };
    match connection.open_direct_tcpip(&target).await {
        Ok(mut remote) => {
            client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            tokio::io::copy_bidirectional(&mut client, &mut remote).await?;
            Ok(())
        }
        Err(_) => {
            // "Host unreachable".
            client.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
            Err(refuse())
        }
    }
}
