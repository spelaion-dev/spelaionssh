//! A session's identity and its lifecycle (ADR-004).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use spelaionssh_config::ConnectionKey;

/// A session of this run of the core. Never reused, and it stays the same across a
/// reconnect asked by the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionId(pub u64);

/// A view attached to a session: one terminal on screen, in some window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ViewId(pub u64);

/// An input group (ADR-009). A session is in at most one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GroupId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TerminalSize {
    pub cols: u16,
    pub rows: u16,
}

/// What is at the other end. Containers, pods and local programs are added here by the items
/// of ADR-015.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    Ssh,
    Telnet,
    /// A program on the person's machine behind a pseudo-terminal (SSH-92): a local shell,
    /// `kubectl`, Docker on this machine.
    Local,
    /// A shell in a container of an SSH server's host (SSH-94, ADR-015), or in a pod's
    /// container through the host's `kubectl` (SSH-104).
    ContainerShell,
    /// A container's logs, or a pod's, followed.
    ContainerLogs,
}

/// The part of connecting a session is on, shown to the person as text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectStage {
    /// Running the person's tool that runs to its end before the session connects (ADR-018).
    BeforeConnect { tool: String },
    /// Reaching the route's proxy.
    Proxy,
    /// Connecting to and authenticating on a hop: `index` is 0-based, `total` counts every
    /// hop of the route, the server included.
    Hop { index: usize, total: usize },
    /// The route is up: opening the shell, or negotiating Telnet.
    Opening,
}

/// Why a session that was connected is not any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DisconnectReason {
    /// The other end finished it: the shell exited, or the server closed the session.
    Ended { exit_status: Option<u32> },
    /// It was lost: the network, an unanswered keep-alive, a hop that went down.
    Lost { message: String },
    /// The container of a container session is no longer running (SSH-94), or the pod of a
    /// pod session (SSH-104): its engine, or the host's `kubectl`, says so once the session's
    /// program ended. `exit_status` is that program's.
    ContainerEnded { exit_status: Option<u32> },
}

/// What kind of failure stopped a session from connecting, for the hints the window gives.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FailureKind {
    /// A server's key is not the one stored. Never offered for acceptance: the person removes
    /// the old key from `stored` deliberately (AUTH-4).
    HostKeyChanged { stored: StoredKey },
    /// A server's key, or the authority that signed its certificate, is marked `@revoked` in a
    /// `known_hosts`. Refused like a changed key: never offered for acceptance.
    HostKeyRevoked { stored: StoredKey },
    /// An unknown server's key was not confirmed.
    HostKeyRejected { hop: FailedHop },
    /// The hop did not take any way of logging in that was tried.
    Authentication {
        hop: FailedHop,
        user: String,
        tried: Vec<LoginTried>,
    },
    /// A hop, or a Telnet device, could not be reached; `detail` is what the system said.
    Unreachable { place: FailedPlace, detail: String },
    /// A hop did not answer in time.
    Timeout { hop: FailedHop, seconds: u32 },
    /// The proxy failed, in one of its ways; `detail` is what it or the system said.
    Proxy {
        proxy: String,
        problem: ProxyProblem,
        detail: String,
    },
    /// The server would not open one more session on any of the route's connections (most
    /// often its `MaxSessions`), and no second connection was opened: the person said no, or
    /// there was nobody to ask (ADR-021). With how many sessions it had open when it refused.
    SessionRefused { hop: FailedHop, open: u32 },
    /// The person cancelled a prompt, or closed the session while it connected.
    Cancelled,
    /// The person's tool that runs before connecting stopped the connection (ADR-018): its
    /// output is in the terminal.
    BeforeConnect {
        tool: String,
        problem: BeforeConnectProblem,
    },
    /// A container saved as a connection could not be opened on its host (SSH-96).
    SavedContainer { problem: SavedContainerProblem },
    /// The hop before `hop` is up, but could not open the channel that reaches it; `detail`
    /// is what it or the server said.
    NotForwarded { hop: FailedHop, detail: String },
    /// The connection's `terminal.encoding` names no encoding this program knows.
    UnknownEncoding { encoding: String },
    /// Reading the route's passwords stopped before it ended.
    SecretsStopped,
    /// This machine gave no pseudo-terminal for a local shell; `detail` is the system's words.
    NoTerminal { detail: String },
    /// A local shell's program did not start; `detail` is the system's words.
    ProgramDidNotStart { program: String, detail: String },
    /// Anything else: what failed, in the transport's or the system's words.
    Other { detail: String },
}

/// Why a container saved as a connection (SSH-96, CONT-6) was not opened. `engine` is the
/// program asked, `docker` or `podman`; `containers` the names of those its host has.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedContainerProblem {
    /// Its listing did not run to its end.
    NoAnswer { engine: String },
    /// The host has not the engine `[container]` names.
    NoEngine { engine: String },
    /// The host has neither docker nor podman.
    NoEngines,
    /// The engine failed or refused; `detail` is its own words.
    EngineSaid { engine: String, detail: String },
    /// No container matches.
    NotFound {
        engine: String,
        by: SavedContainerBy,
        containers: Vec<String>,
    },
    /// More than one container matches: `containers` are those.
    Several {
        by: SavedContainerBy,
        containers: Vec<String>,
    },
}

/// How a saved container is found: by its name, or by a label `key=value`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedContainerBy {
    Name { name: String },
    Label { label: String },
}

impl std::fmt::Display for SavedContainerProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let missing = |by: &SavedContainerBy| match by {
            SavedContainerBy::Name { name } => format!("no container named {name}"),
            SavedContainerBy::Label { label } => format!("no container with the label {label}"),
        };
        let many = |by: &SavedContainerBy| match by {
            SavedContainerBy::Name { name } => format!("the name {name}"),
            SavedContainerBy::Label { label } => format!("the label {label}"),
        };
        match self {
            Self::NoAnswer { engine } => write!(f, "{engine} did not answer on this server's host"),
            Self::NoEngine { engine } => write!(f, "this server's host has no {engine}"),
            Self::NoEngines => write!(f, "this server's host has neither docker nor podman"),
            Self::EngineSaid { engine, detail } => write!(f, "{engine} said: {detail}"),
            Self::NotFound {
                engine,
                by,
                containers,
            } if containers.is_empty() => {
                write!(f, "{engine} has {}: it has no containers", missing(by))
            }
            Self::NotFound {
                engine,
                by,
                containers,
            } => write!(
                f,
                "{engine} has {}; its containers: {}",
                missing(by),
                containers.join(", ")
            ),
            Self::Several { by, containers } => write!(
                f,
                "{} containers have {}: {}. Name the one to open in `[container] name`",
                containers.len(),
                many(by),
                containers.join(", ")
            ),
        }
    }
}

/// How the person's tool that runs before connecting stopped the connection (ADR-018).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BeforeConnectProblem {
    /// It is not one of the person's own tools (one the app brings never runs this way).
    NotDefined,
    /// It ended with this exit status.
    Exited { code: i32 },
    /// It was ended by a signal.
    Ended,
    /// It did not end within its time limit, and was stopped.
    TimedOut { seconds: u32 },
    /// It could not start; `detail` is the system's words.
    NotStarted { detail: String },
    /// The person said yes to a team folder, and the answer could not be kept.
    AnswerNotKept { detail: String },
    /// The person's answers to team folders do not load.
    AnswersUnreadable { detail: String },
}

/// The part of a route that failed: its hop, counted from 1, and its host.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FailedHop {
    pub number: u32,
    pub host: String,
}

impl FailedHop {
    /// The hop at `index` (0-based, as the transport counts) of `host`.
    pub fn at(index: usize, host: &str) -> Self {
        Self {
            number: u32::try_from(index).unwrap_or(u32::MAX - 1) + 1,
            host: host.to_owned(),
        }
    }
}

/// Where a connection could not be made: a hop, or a Telnet device behind the route.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FailedPlace {
    Hop { hop: FailedHop },
    Device { host: String, port: u16 },
}

/// A way of logging in that was tried and not taken, as the interface names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoginTried {
    Password,
    KeyboardInteractive,
    Agent,
    /// A key file, or no key file at all when `path` is `None`.
    Key {
        path: Option<String>,
    },
}

/// How a proxy failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyProblem {
    /// The proxy itself could not be reached.
    Unreachable,
    /// It refused the user name or the password, or wants some we do not have.
    Rejected,
    /// It could not reach the host behind it.
    Target,
    /// It did not answer in time.
    Timeout,
    /// It answered something that is not a SOCKS or HTTP proxy's answer.
    Protocol,
}

/// Where a `known_hosts` holds the key a server's key was refused for: its file and line
/// (counted from 1), and the server as that hop names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StoredKey {
    pub host: String,
    pub file: PathBuf,
    pub line: usize,
}

/// Why a session never connected. `message` names the hop and holds no secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub stage: ConnectStage,
    pub kind: FailureKind,
    pub message: String,
}

/// A session as [`crate::Core::sessions`] lists it: what [`crate::CoreEvent::SessionOpened`]
/// announced, with the state it is in now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub session: SessionId,
    pub kind: SessionKind,
    /// `None` for one opened without a saved connection (quick connect).
    pub connection: Option<ConnectionKey>,
    pub name: String,
    pub state: SessionState,
    /// Which connection of its route the session's channel is on (1 the first, ADR-021);
    /// `None` until it has a channel.
    pub connection_number: Option<u32>,
    /// The legacy algorithms it is connected with, as
    /// [`crate::CoreEvent::LegacyAlgorithms`] announced them; empty when it uses none.
    pub legacy_algorithms: Vec<String>,
    /// What its options did, as [`crate::CoreEvent::SessionNotices`] announced it; empty when
    /// they said nothing (SSH-71).
    pub notices: Vec<crate::SessionNotice>,
    /// The key exchange each hop of its route agreed, as [`crate::CoreEvent::KeyExchanges`]
    /// announced them; empty until its connection is up, and for a session with no SSH
    /// connection (Telnet, a local shell).
    pub key_exchanges: Vec<HopKeyExchange>,
}

/// What one hop of a session's route agreed for its key exchange (AUTH-10). Each hop is an SSH
/// connection of its own, so each has its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HopKeyExchange {
    /// The hop, counted from 1; the last one is the server.
    pub hop: u32,
    /// The exchange, by the name SSH gives it (`mlkem768x25519-sha256`).
    pub name: String,
    /// Whether it is post-quantum: a recording of the session cannot be opened later by
    /// breaking classical cryptography alone. It says nothing of the host's key or the
    /// person's, which are classical: never show it as "safe against quantum computers".
    pub post_quantum: bool,
}

/// The life of a session. One enum, owned by the core; the transitions are
/// [`SessionState::may_become`] and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SessionState {
    Connecting {
        stage: ConnectStage,
    },
    Connected,
    /// It was connected and is not. It reconnects only when the person asks.
    Disconnected {
        reason: DisconnectReason,
    },
    /// It never connected. It tries again only when the person asks.
    Failed {
        failure: Failure,
    },
    /// Ended by the person. Final: the session is removed.
    Closed,
}

impl SessionState {
    /// Whether a session in this state may move to `next`.
    ///
    /// - Connecting: to a later stage, to connected, to failed, or closed by the person.
    /// - Connected: to disconnected, or closed.
    /// - Disconnected and failed: to connecting again (the person asked), or closed.
    /// - Closed: nowhere.
    pub fn may_become(&self, next: &SessionState) -> bool {
        match self {
            SessionState::Connecting { .. } => match next {
                SessionState::Connecting { .. }
                | SessionState::Connected
                | SessionState::Failed { .. }
                | SessionState::Closed => true,
                SessionState::Disconnected { .. } => false,
            },
            SessionState::Connected => match next {
                SessionState::Disconnected { .. } | SessionState::Closed => true,
                SessionState::Connecting { .. }
                | SessionState::Connected
                | SessionState::Failed { .. } => false,
            },
            SessionState::Disconnected { .. } | SessionState::Failed { .. } => match next {
                SessionState::Connecting { .. } | SessionState::Closed => true,
                SessionState::Connected
                | SessionState::Disconnected { .. }
                | SessionState::Failed { .. } => false,
            },
            SessionState::Closed => false,
        }
    }

    /// Whether the session holds, or is opening, a connection.
    pub fn is_live(&self) -> bool {
        match self {
            SessionState::Connecting { .. } | SessionState::Connected => true,
            SessionState::Disconnected { .. }
            | SessionState::Failed { .. }
            | SessionState::Closed => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connecting() -> SessionState {
        SessionState::Connecting {
            stage: ConnectStage::Hop { index: 0, total: 2 },
        }
    }

    fn disconnected() -> SessionState {
        SessionState::Disconnected {
            reason: DisconnectReason::Lost {
                message: "no answer to 3 keep-alives".into(),
            },
        }
    }

    fn failed() -> SessionState {
        SessionState::Failed {
            failure: Failure {
                stage: ConnectStage::Hop { index: 1, total: 2 },
                kind: FailureKind::Authentication {
                    hop: FailedHop::at(1, "web-1"),
                    user: "ops".into(),
                    tried: vec![LoginTried::Password],
                },
                message: "hop 2 (ops@web-1): authentication rejected".into(),
            },
        }
    }

    fn all() -> [SessionState; 5] {
        [
            connecting(),
            SessionState::Connected,
            disconnected(),
            failed(),
            SessionState::Closed,
        ]
    }

    #[test]
    fn the_transitions_are_these_and_no_others() {
        // Rows: from. Columns: to connecting, connected, disconnected, failed, closed.
        let allowed = [
            [true, true, false, true, true],
            [false, false, true, false, true],
            [true, false, false, false, true],
            [true, false, false, false, true],
            [false, false, false, false, false],
        ];
        for (from, row) in all().iter().zip(allowed) {
            for (to, expected) in all().iter().zip(row) {
                assert_eq!(from.may_become(to), expected, "{from:?} -> {to:?}");
            }
        }
    }

    #[test]
    fn nothing_reconnects_on_its_own_from_connected() {
        // A lost connection goes through disconnected, where only the person moves it on.
        assert!(!SessionState::Connected.may_become(&connecting()));
        assert!(disconnected().may_become(&connecting()));
    }

    #[test]
    fn only_connecting_and_connected_are_live() {
        let live: Vec<bool> = all().iter().map(SessionState::is_live).collect();
        assert_eq!(live, [true, true, false, false, false]);
    }
}
