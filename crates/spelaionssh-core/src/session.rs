//! A session's identity and its lifecycle (ADR-004).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use spelaion_files::secret_programs;
use spelaionssh_config::ConnectionKey;

use crate::said::Said;

/// A session of this run of the core. Never reused, and it stays the same across a
/// reconnect asked by the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionId(pub u64);

/// One life of a session: from when it starts to connect until it stops. Another session's, or
/// the same one's after the person connects it again, is another. Never reused in this run of the
/// core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LifeId(pub u64);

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
    /// Running the program of the person's network profile before its route opens, or waiting for
    /// a run of it that serves (ADR-046). The program is as the profile's file writes it.
    ProfileProgram { profile: String, program: String },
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
    /// A `known_hosts` pins a post-quantum hybrid key for the server, and it did not present
    /// it (ADR-029). Refused like a changed key: the person removes the hybrid line from
    /// `stored` deliberately, which returns the host to its classical key.
    HybridHostKeyMissing { stored: StoredKey },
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
    /// The program of the person's network profile stopped the connection (ADR-046): its output is
    /// in the terminal, or with the error. The program is as the profile's file writes it, never
    /// its arguments.
    ProfileProgram {
        profile: String,
        program: String,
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
    /// Something failed at a hop that was reached (SSH-236): what, with its values.
    Hop { hop: FailedHop, problem: HopFailure },
    /// The route could not be opened or used, apart from what a hop said.
    Route { problem: RouteFailure },
    /// A hop could not be connected to, for a reason of this program's (nothing in common, its
    /// command); what the system said alone is [`FailureKind::Unreachable`].
    Connect {
        hop: FailedHop,
        problem: ConnectFailure,
    },
    /// A password of the route could not be read: whose, and why.
    Secrets { problem: SecretFailure },
    /// The core is closing: nothing more connects.
    CoreClosing,
    /// An update of the app is being installed, which would end the session: nothing connects
    /// until it is over ([`crate::Core::hold_new_work`]).
    UpdateInstalling,
    /// Anything else: what failed, in the system's or another program's words.
    Other { detail: String },
}

/// Why a key file a hop reads gave no key (SSH-236).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeyFailure {
    /// It could not be read, or reads as no key: the system's or the key reader's words.
    Unreadable { path: PathBuf, detail: String },
    /// A PEM key encrypted with a cipher that cannot be read.
    UnsupportedCipher { path: PathBuf, cipher: String },
    /// None of the `asked` passphrases opened it.
    WrongPassphrase { path: PathBuf, asked: u32 },
}

/// Why a host certificate an authority of a `known_hosts` signed is refused.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CertificateFailure {
    NotHostCertificate,
    NotValidYet,
    Expired,
    BadSignature,
    CriticalOptions,
    NoPrincipals,
    NotForHost {
        host: String,
        principals: Vec<String>,
    },
}

/// Why a `known_hosts` line that names the host cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostLineFailure {
    InvalidEntry,
    InvalidKey,
    InvalidHashedHost,
    UnknownMarker,
    Certificate { problem: CertificateFailure },
}

/// What a session channel asked its server for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChannelAsked {
    Terminal,
    Variable { name: String },
    AgentForwarding,
    X11Forwarding,
    Shell,
    Command,
    Subsystem { name: String },
}

/// What a connection was doing on a channel when the SSH library failed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChannelStepFailure {
    OpenSession,
    RemoteForward,
    Ask { request: ChannelAsked },
    Resize,
    Send,
    SendEnd,
}

/// What failed at a hop that was reached. `detail` is what the SSH library, a server or the
/// system said; every other value is a path, a line or a name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HopFailure {
    Said {
        detail: String,
    },
    Key {
        problem: KeyFailure,
    },
    CertificateUnreadable {
        path: PathBuf,
        detail: String,
    },
    CertificateNotForKey {
        certificate: PathBuf,
        key: PathBuf,
    },
    AgentSigning {
        detail: String,
    },
    KnownHostsUnreadable {
        file: PathBuf,
        detail: String,
    },
    /// Its line counts from 1.
    KnownHostsLine {
        file: PathBuf,
        line: usize,
        problem: HostLineFailure,
    },
    FingerprintNotStored {
        file: PathBuf,
        detail: String,
    },
    Channel {
        step: ChannelStepFailure,
        detail: String,
    },
    Refused {
        request: ChannelAsked,
    },
    ChannelClosed,
    ServerClosed {
        detail: String,
    },
    ConnectionEnded,
}

/// Why a route could not be opened or used, apart from what one of its hops said.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RouteFailure {
    NoHops,
    ConnectionNeedsHop,
    NoSession,
    NoX11Cookie,
    /// A hop went down, and why.
    Down {
        hop: FailedHop,
        problem: HopFailure,
    },
    Closed,
    ClosedWhileOpening,
    KnockThroughProxy,
    KnockBeforeCommand,
    CommandBehindProxy,
    CommandNotFirst,
}

/// The kind of algorithm a handshake found nothing in common for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlgorithmFailure {
    KeyExchange,
    HostKeyType,
    Cipher,
    Mac,
    Compression,
}

/// Where the server's `legacy_algorithms` switch stands for a hop that offers legacy
/// algorithms (ADR-019).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacySwitchFailure {
    /// The server, with the switch off: turning it on would let it connect.
    Off,
    /// A jump server, which the switch never reaches.
    JumpServer,
}

/// Why the first hop's external command did not reach it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HopCommandFailure {
    QuoteNotClosed,
    Empty,
    HostIsOption { host: String },
    NotLaunched { program: String, detail: String },
    NotTied { program: String, detail: String },
}

/// Why a hop could not be connected to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectFailure {
    /// What the system, the SSH library or the server said.
    Said {
        detail: String,
    },
    /// Nothing in common: what the server offered and this app offered, and the legacy
    /// algorithms the server offers when the switch would help (`switch`).
    NoCommonAlgorithm {
        algorithm: AlgorithmFailure,
        server: Vec<String>,
        ours: Vec<String>,
        legacy: Vec<String>,
        switch: Option<LegacySwitchFailure>,
    },
    Command {
        problem: HopCommandFailure,
    },
    /// The handshake through the hop's command failed, and the command said `said`.
    CommandSaid {
        problem: Box<ConnectFailure>,
        said: String,
    },
}

/// Whose password could not be read: a hop's, counted from 1, or the proxy's.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SecretWhose {
    Hop { number: u32, host: String },
    Proxy { host: String },
}

impl std::fmt::Display for SecretWhose {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hop { number, host } => write!(f, "hop {number} ({host})"),
            Self::Proxy { host } => write!(f, "proxy {host}"),
        }
    }
}

/// The program that gives a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretProgram {
    /// `op read`, for an `op://` reference.
    OnePassword,
    /// A `cmd:` reference's command.
    Command,
}

impl std::fmt::Display for SecretProgram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::OnePassword => "1Password command",
            Self::Command => "command",
        })
    }
}

/// How a program that gives a password failed, in values that hold nothing it printed: never
/// its standard output (the password) nor its command line.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProgramHow {
    /// The system did not run it: its words.
    NotRun { program: String, detail: String },
    /// It exited with `status`, as the system words it.
    Exited { program: String, status: String },
    /// It was still running after `seconds`, and was stopped.
    TimedOut { program: String, seconds: u64 },
    /// It was still running after `seconds`, and it or something it started may still be:
    /// never said to be stopped (`sudo` runs a program as another user, not ours to stop).
    PartlyStopped { program: String, seconds: u64 },
    /// It printed something that is not text.
    NotText { program: String },
    /// It printed no password.
    NoPassword,
}

impl std::fmt::Display for ProgramHow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRun { program, detail } => write!(f, "{program} could not be run: {detail}"),
            Self::Exited { program, status } => write!(f, "{program} exited with {status}"),
            Self::TimedOut { program, seconds } => {
                write!(
                    f,
                    "{program} did not finish within {seconds} seconds and was stopped"
                )
            }
            Self::PartlyStopped { program, seconds } => {
                write!(
                    f,
                    "{program} did not finish within {seconds} seconds, and it or something it \
                     started may still be running"
                )
            }
            Self::NotText { program } => write!(f, "{program} printed something that is not text"),
            Self::NoPassword => f.write_str("it printed no password"),
        }
    }
}

impl From<&secret_programs::ProgramHow> for ProgramHow {
    fn from(how: &secret_programs::ProgramHow) -> Self {
        use secret_programs::ProgramHow as Shared;
        match how {
            Shared::NotRun { program, detail } => Self::NotRun {
                program: program.clone(),
                detail: detail.clone(),
            },
            Shared::Exited { program, status } => Self::Exited {
                program: program.clone(),
                status: status.clone(),
            },
            Shared::TimedOut { program, limit } => Self::TimedOut {
                program: program.clone(),
                seconds: limit.as_secs(),
            },
            Shared::PartlyStopped { program, limit } => Self::PartlyStopped {
                program: program.clone(),
                seconds: limit.as_secs(),
            },
            Shared::NotText { program } => Self::NotText {
                program: program.clone(),
            },
            Shared::NoSecret => Self::NoPassword,
        }
    }
}

/// Why the system keychain did not give a password.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeychainFailure {
    Unavailable,
    /// It answered with an error: the entry, and its words.
    Failed {
        entry: String,
        detail: String,
    },
    NotKept {
        entry: String,
    },
}

/// Why a password of the route was not read, whose it is, and never a value. `output` is the
/// start of what a password program wrote to its error output, shown to the person alone.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SecretFailure {
    Keychain {
        whose: SecretWhose,
        problem: KeychainFailure,
    },
    Env {
        whose: SecretWhose,
        variable: String,
    },
    Program {
        whose: SecretWhose,
        program: SecretProgram,
        how: ProgramHow,
        output: Option<Said>,
    },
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

/// How what runs before connecting stopped the connection: the person's tool (ADR-018), or the
/// program of their network profile (ADR-046).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BeforeConnectProblem {
    /// It is not one of the person's own tools (one the app brings never runs this way).
    NotDefined,
    /// It ended with this exit status.
    Exited { code: i32 },
    /// It was ended by a signal.
    Ended,
    /// It did not end within its time limit, and was stopped with what it started. What it set apart
    /// from itself on purpose is not, and nothing here knows whether there is any.
    TimedOut { seconds: u32 },
    /// It did not end within its time limit, and not all of it could be stopped: it may still be
    /// running (as another user, through `sudo`).
    NotStopped { seconds: u32 },
    /// It was not run: the system did not let it be held together with what it starts, to stop
    /// them all at the time limit. `detail` is the system's words.
    NotHeld { detail: String },
    /// It could not start; `detail` is the system's words.
    NotStarted { detail: String },
    /// Its program is not on this machine (SSH-236).
    ProgramMissing {
        missing: crate::tools::ProgramMissing,
    },
    /// The system did not start its program: the program, and the system's words.
    DidNotStart { program: String, detail: String },
    /// Its arguments could not be made from the server's values.
    Arguments {
        problem: crate::tools::ArgumentProblem,
    },
    /// It runs before `connection` connects, which only something the person starts does: an
    /// agent's call or the app's own work does not run it.
    OnlyWhenStarted { connection: String },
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
    pub message: Said,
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
    /// The post-quantum host keys its servers proved and that can be added or pinned now, as
    /// [`crate::CoreEvent::HostKeyOffers`] announced them last.
    pub host_key_offers: Vec<HostKeyOffer>,
    /// Its server's CPU, memory and disk, as [`crate::CoreEvent::ServerFigures`] announced them
    /// last.
    pub server_figures: Option<crate::ServerFigures>,
}

/// A known host's server proved, on this session's connection, that it holds a post-quantum
/// host key nothing pins yet (ADR-029): what the session offers the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostKeyOffer {
    /// The hop, counted from 1; the last one is the server. A hop has one offer at most.
    pub hop: u32,
    /// The host as its route names it.
    pub host: String,
    pub port: u16,
    /// `SHA256:…`.
    pub fingerprint: String,
    pub place: HostKeyOfferPlace,
}

/// What the person can do with a [`HostKeyOffer`]: it follows from the file that decides for the
/// host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostKeyOfferPlace {
    /// The app's own `known_hosts` decides: [`crate::Core::add_host_key`] adds it.
    AppFile,
    /// A team folder's `file` decides, and the app never writes one: `line` is for the team to
    /// review and pin there.
    TeamFile { file: PathBuf, line: String },
}

impl From<&spelaion_transport::ProvenHostKey> for HostKeyOffer {
    fn from(key: &spelaion_transport::ProvenHostKey) -> Self {
        use spelaion_transport::HostKeyPlace;
        Self {
            hop: hop_number(key),
            host: key.host().to_owned(),
            port: key.port(),
            fingerprint: key.fingerprint(),
            place: match key.place() {
                HostKeyPlace::AppFile => HostKeyOfferPlace::AppFile,
                HostKeyPlace::TeamFile { file } => HostKeyOfferPlace::TeamFile {
                    file: file.clone(),
                    line: key.line(),
                },
            },
        }
    }
}

/// A proven key's hop, counted from 1 as an offer names it.
pub(crate) fn hop_number(key: &spelaion_transport::ProvenHostKey) -> u32 {
    u32::try_from(key.hop() + 1).unwrap_or(u32::MAX)
}

/// What one hop of a session's route agreed for its key exchange, which host key its server
/// proved itself with, and how the person logged in there, each post-quantum or not (AUTH-10,
/// ADR-029). Each hop is an SSH connection of its own, so each has its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HopKeyExchange {
    /// The hop, counted from 1; the last one is the server.
    pub hop: u32,
    /// The exchange, by the name SSH gives it (`mlkem768x25519-sha256`).
    pub name: String,
    /// Whether it is post-quantum: a recording of the session cannot be opened later by
    /// breaking classical cryptography alone. It says nothing of the host's key or the
    /// person's, which are `host_key` and `login`. The padlock's colour is this alone.
    pub post_quantum: bool,
    pub host_key: HostKeyPart,
    pub login: LoginPart,
}

impl HopKeyExchange {
    /// Whether the session is post-quantum throughout (AUTH-10): every hop's key exchange,
    /// host key and the person's key is. A login with no key of the person's (a password)
    /// counts neither for nor against. `false` with no hop. Even then it is never "safe against
    /// quantum computers".
    pub fn post_quantum_throughout(hops: &[HopKeyExchange]) -> bool {
        !hops.is_empty()
            && hops.iter().all(|hop| {
                hop.post_quantum
                    && hop.host_key.post_quantum()
                    && hop.login.post_quantum() != Some(false)
            })
    }
}

/// The host key a hop's server proved itself with (ADR-029, point 1), as the core decides it:
/// a hybrid key is post-quantum, a certificate only when its authority's key is hybrid too, and
/// nothing is while a classical authority is trusted for the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostKeyPart {
    /// A key pinned for the host, or accepted on first use.
    Key {
        /// Its type (`ssh-ed25519`, `ssh-mldsa44-ed25519`).
        algorithm: String,
        post_quantum: bool,
    },
    /// A host certificate an authority trusted for the host signed.
    Certificate {
        /// The type of the key it certifies.
        algorithm: String,
        /// The type of the authority's key.
        authority: String,
        post_quantum: bool,
    },
    /// What would be post-quantum, but an authority with a classical key is trusted for the
    /// host: it could vouch for any key, so it is not.
    ClassicalAuthorityTrusted {
        /// The type of the key the server proved it holds.
        algorithm: String,
    },
}

impl HostKeyPart {
    pub fn post_quantum(&self) -> bool {
        match self {
            Self::Key { post_quantum, .. } | Self::Certificate { post_quantum, .. } => {
                *post_quantum
            }
            Self::ClassicalAuthorityTrusted { .. } => false,
        }
    }
}

impl From<spelaion_transport::HostKeyProof> for HostKeyPart {
    fn from(proof: spelaion_transport::HostKeyProof) -> Self {
        use spelaion_transport::HostKeyProof;
        match proof {
            HostKeyProof::Key {
                algorithm,
                post_quantum,
            } => Self::Key {
                algorithm,
                post_quantum,
            },
            HostKeyProof::Certificate {
                algorithm,
                authority,
                post_quantum,
            } => Self::Certificate {
                algorithm,
                authority,
                post_quantum,
            },
            HostKeyProof::ClassicalAuthorityTrusted { algorithm } => {
                Self::ClassicalAuthorityTrusted { algorithm }
            }
        }
    }
}

/// How the person logged in at a hop (ADR-029, point 3): a hybrid key is post-quantum, a
/// certificate only when its authority's key is hybrid too. A login in several steps is said by
/// its weakest key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoginPart {
    /// A key, from a file or an agent.
    Key {
        algorithm: String,
        post_quantum: bool,
    },
    /// A user certificate.
    Certificate {
        /// The type of the key it certifies.
        algorithm: String,
        /// The type of the authority's key.
        authority: String,
        post_quantum: bool,
    },
    /// A password: no key of the person's.
    Password,
    /// Keyboard-interactive (a password, a one-time code): no key of the person's.
    KeyboardInteractive,
}

impl LoginPart {
    /// Whether the person's key is post-quantum; `None` with no key of theirs, which counts
    /// neither for nor against.
    pub fn post_quantum(&self) -> Option<bool> {
        match self {
            Self::Key { post_quantum, .. } | Self::Certificate { post_quantum, .. } => {
                Some(*post_quantum)
            }
            Self::Password | Self::KeyboardInteractive => None,
        }
    }
}

impl From<spelaion_transport::Login> for LoginPart {
    fn from(login: spelaion_transport::Login) -> Self {
        use spelaion_transport::Login;
        match login {
            Login::Key {
                algorithm,
                post_quantum,
            } => Self::Key {
                algorithm,
                post_quantum,
            },
            Login::Certificate {
                algorithm,
                authority,
                post_quantum,
            } => Self::Certificate {
                algorithm,
                authority,
                post_quantum,
            },
            Login::Password => Self::Password,
            Login::KeyboardInteractive => Self::KeyboardInteractive,
        }
    }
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

    /// A password's program that could not be stopped with all it started is not said to be.
    #[test]
    fn a_program_that_may_still_be_running_is_not_said_to_be_stopped() {
        let how = ProgramHow::from(&secret_programs::ProgramHow::PartlyStopped {
            program: "sh".into(),
            limit: std::time::Duration::from_secs(30),
        });
        let text = how.to_string();
        assert!(text.contains("within 30 seconds"), "{text}");
        assert!(text.contains("may still be running"), "{text}");
        assert!(!text.contains("was stopped"), "{text}");
    }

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
