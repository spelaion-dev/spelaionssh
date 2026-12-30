//! Sessions and their terminal views (SSH-20, ADR-004, ADR-005, ADR-020): the core opens and
//! owns every session; a terminal on the page is a view, attached through a [`ViewSink`] over
//! two Tauri channels, one of raw bytes for the output and one of typed states. The page
//! acknowledges what it has drawn, reports which view the person is in, resizes, and forwards
//! every byte a terminal sends, marked with its view: it decides nothing, and neither does
//! this module.
//!
//! A session's questions (an unknown server's key, a password, a passphrase) are dialogs in
//! the window that opened it (`prompts`, SSH-22).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::personal_folder;
use spelaionssh_core::{
    BeforeConnectProblem, ConnectStage, Core, CoreEvent, DisconnectReason, FailedHop, FailedPlace,
    Failure, FailureKind, GroupError, GroupId, InputOrigin, Joining, KnownHosts, LoginTried,
    OutputBatch, Prompts, ProxyProblem, ResolveError, SavedContainerBy, SavedContainerProblem,
    SessionId, SessionKind, SessionNotice, SessionState, SessionSummary, StartDirectoryProblem,
    StoredKey, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_desktop_macros::command;
use tauri::ipc::{Channel, InvokeBody, InvokeResponseBody};
use tauri::{Manager, State, WebviewWindow};
use tauri_specta::Event;

use crate::connections::ConnectionKeyItem;
use crate::error::{CmdResult, CommandError};
use crate::server_figures::ServerFiguresItem;
use crate::windows::Windows;

/// How long the app, as it ends, waits for the shells open in containers to end: all at once,
/// and only when there are some (SSH-349).
const END_SHELLS_WITHIN: std::time::Duration = std::time::Duration::from_millis(1500);

/// What the app ends itself as it quits, blocking its thread: the files open for editing, whose
/// copies go, and the shells open in containers, which would go on there (SSH-349).
pub(crate) fn end_with_the_app(core: &Core) {
    core.edits().close_all();
    tauri::async_runtime::block_on(core.end_container_shells(END_SHELLS_WITHIN));
}

/// The app's core, made once at start over the personal folder, and the questions its sessions
/// wait on.
pub struct Sessions {
    pub(crate) core: Core,
    pub(crate) prompts: Prompts,
}

impl Sessions {
    /// A core over the personal folder's files and `known_hosts` (the user's own, read; the
    /// app's, in the personal folder). `None` without a personal folder.
    pub fn start() -> Option<Self> {
        let personal = personal_folder()?;
        let core = Core::new(load_config(&personal), KnownHosts::for_user(&personal));
        // A key's passphrase may be remembered in the system keychain (SSH-163).
        let prompts = Prompts::with_keychain(Arc::new(spelaionssh_core::secrets::SystemKeychain));
        // From the start, unlocked keys are locked after the settings' time without use.
        prompts
            .unlocked_keys()
            .set_idle_limit(crate::settings::current().connection.unused_key_limit());
        Some(Self { core, prompts })
    }

    /// The core, with the files read again first, so what was just saved is what it uses.
    pub(crate) fn reloaded_core(&self) -> CmdResult<Core> {
        let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
        self.core.reload(load_config(&personal));
        Ok(self.core.clone())
    }

    /// The keys page's keys (SSH-135), with the files read again first, as opening a session
    /// does.
    pub(crate) fn keys_now(&self) -> CmdResult<Vec<spelaionssh_core::keys::KeyEntry>> {
        let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
        self.core.reload(load_config(&personal));
        Ok(self.core.keys(&self.prompts))
    }

    /// The core, for the commands of other modules.
    pub(crate) fn core(&self) -> Core {
        self.core.clone()
    }

    /// Tells every window of every change the core announces, in order.
    pub fn announce_to(&self, app: tauri::AppHandle) {
        let mut events = self.core.subscribe();
        tauri::async_runtime::spawn(async move {
            while let Some(event) = events.recv().await {
                let _ = SessionEvent::from(event).emit(&app);
            }
        });
    }
}

pub(crate) fn core(state: &State<'_, Option<Sessions>>) -> CmdResult<Core> {
    state
        .as_ref()
        .map(|sessions| sessions.core.clone())
        .ok_or(CommandError::NoPersonalFolder)
}

/// A session's id on the page. Exact up to 2^53, far past any run of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct SessionIdItem(#[specta(type = u32)] pub u64);

/// A view's id on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct ViewIdItem(#[specta(type = u32)] pub u64);

/// An offset in a session's output stream, counted from 0. Exact up to 2^53 bytes (8 PiB).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct OffsetItem(#[specta(type = u32)] pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SessionKindItem {
    Ssh,
    Telnet,
    /// A program on this machine behind a pseudo-terminal (SSH-92).
    Local,
    /// A shell in a container of an SSH server's host (SSH-94).
    ContainerShell,
    /// A container's logs, followed.
    ContainerLogs,
}

impl From<SessionKind> for SessionKindItem {
    fn from(kind: SessionKind) -> Self {
        match kind {
            SessionKind::Ssh => Self::Ssh,
            SessionKind::Telnet => Self::Telnet,
            SessionKind::Local => Self::Local,
            SessionKind::ContainerShell => Self::ContainerShell,
            SessionKind::ContainerLogs => Self::ContainerLogs,
        }
    }
}

/// The part of connecting a session is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConnectStageItem {
    /// Running the person's tool `tool` before connecting (ADR-018).
    BeforeConnect {
        tool: String,
    },
    /// Running `program`, of the person's network profile `profile`, before its route opens
    /// (ADR-046).
    ProfileProgram {
        profile: String,
        program: String,
    },
    Proxy,
    /// `index` from 0, `total` counting the server.
    Hop {
        index: u32,
        total: u32,
    },
    Opening,
}

fn small(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl From<ConnectStage> for ConnectStageItem {
    fn from(stage: ConnectStage) -> Self {
        match stage {
            ConnectStage::BeforeConnect { tool } => Self::BeforeConnect { tool },
            ConnectStage::ProfileProgram { profile, program } => {
                Self::ProfileProgram { profile, program }
            }
            ConnectStage::Proxy => Self::Proxy,
            ConnectStage::Hop { index, total } => Self::Hop {
                index: small(index),
                total: small(total),
            },
            ConnectStage::Opening => Self::Opening,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DisconnectReasonItem {
    Ended {
        exit_status: Option<u32>,
    },
    Lost {
        message: String,
    },
    /// A container session's container is no longer running (SSH-94).
    ContainerEnded {
        exit_status: Option<u32>,
    },
}

impl From<DisconnectReason> for DisconnectReasonItem {
    fn from(reason: DisconnectReason) -> Self {
        match reason {
            DisconnectReason::Ended { exit_status } => Self::Ended { exit_status },
            DisconnectReason::Lost { message } => Self::Lost { message },
            DisconnectReason::ContainerEnded { exit_status } => {
                Self::ContainerEnded { exit_status }
            }
        }
    }
}

/// Where a `known_hosts` holds the key a server's key was refused for (AUTH-4): the file and
/// its line, counted from 1, for the person to remove deliberately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct StoredKeyItem {
    pub host: String,
    pub file: String,
    pub line: u32,
}

impl From<StoredKey> for StoredKeyItem {
    fn from(stored: StoredKey) -> Self {
        Self {
            host: stored.host,
            file: stored.file.display().to_string(),
            line: small(stored.line),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FailureKindItem {
    /// Never offered for acceptance: no dialog has a button that accepts it.
    HostKeyChanged {
        stored: StoredKeyItem,
    },
    HostKeyRevoked {
        stored: StoredKeyItem,
    },
    /// Never offered for acceptance either: the pinned post-quantum key was not presented.
    HybridHostKeyMissing {
        stored: StoredKeyItem,
    },
    HostKeyRejected {
        hop: FailedHopItem,
    },
    Authentication {
        hop: FailedHopItem,
        user: String,
        tried: Vec<LoginTriedItem>,
    },
    Unreachable {
        place: FailedPlaceItem,
        /// What the system said, as it said it.
        detail: String,
    },
    Timeout {
        hop: FailedHopItem,
        seconds: u32,
    },
    Proxy {
        proxy: String,
        problem: ProxyProblemItem,
        /// What the proxy or the system said, as it said it.
        detail: String,
    },
    SessionRefused {
        hop: FailedHopItem,
        open: u32,
    },
    Cancelled,
    /// The person's tool that runs before connecting stopped the connection: its output is in
    /// the terminal.
    BeforeConnect {
        tool: String,
        problem: BeforeConnectProblemItem,
    },
    /// The program that the person's network profile runs before its route opens stopped the
    /// connection (ADR-046).
    ProfileProgram {
        profile: String,
        program: String,
        problem: BeforeConnectProblemItem,
    },
    /// A container saved as a connection was not opened on its host (SSH-96).
    SavedContainer {
        problem: SavedContainerProblemItem,
    },
    /// The hop before `hop` could not open the channel that reaches it.
    NotForwarded {
        hop: FailedHopItem,
        /// What the hop or the server said, as it said it.
        detail: String,
    },
    UnknownEncoding {
        encoding: String,
    },
    SecretsStopped,
    NoTerminal {
        /// What the system said, as it said it.
        detail: String,
    },
    ProgramDidNotStart {
        program: String,
        /// What the system said, as it said it.
        detail: String,
    },
    /// Something failed at a hop that was reached.
    Hop {
        hop: FailedHopItem,
        problem: crate::failures::HopFailureItem,
    },
    /// The route could not be opened or used.
    Route {
        problem: crate::failures::RouteFailureItem,
    },
    /// A hop could not be connected to, for a reason of this program's.
    Connect {
        hop: FailedHopItem,
        problem: crate::failures::ConnectFailureItem,
    },
    /// A password of the route could not be read.
    Secrets {
        problem: crate::failures::SecretFailureItem,
    },
    /// The core is closing.
    CoreClosing,
    /// An update of the app is being installed (SSH-423).
    UpdateInstalling,
    Other {
        /// What failed, in the system's or another program's words.
        detail: String,
    },
}

/// How what runs before connecting stopped the connection: the person's tool, or the program of
/// their network profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BeforeConnectProblemItem {
    /// Not one of the person's own tools.
    NotDefined,
    Exited {
        code: i32,
    },
    /// Ended by a signal.
    Ended,
    TimedOut {
        seconds: u32,
    },
    /// It ran out of time, and it or something it started may still be running.
    NotStopped {
        seconds: u32,
    },
    /// The system would not hold it together with what it starts, so it did not run: its words.
    NotHeld {
        detail: String,
    },
    NotStarted {
        detail: String,
    },
    /// Its program is not on this machine.
    ProgramMissing {
        missing: crate::failures::ProgramMissingItem,
    },
    /// The system did not start its program: its words.
    DidNotStart {
        program: String,
        detail: String,
    },
    /// Its arguments could not be made from the server's values.
    Arguments {
        problem: crate::failures::ArgumentProblemItem,
    },
    /// It runs only for something the person starts: the connection to open first.
    OnlyWhenStarted {
        connection: String,
    },
    /// Allowed for a team folder, and the answer could not be kept.
    AnswerNotKept {
        detail: String,
    },
    /// The person's answers to team folders do not load.
    AnswersUnreadable {
        detail: String,
    },
}

/// Why a container saved as a connection was not opened. `engine` is `docker` or `podman`;
/// `containers` the names of those its host has, or of those that matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SavedContainerProblemItem {
    NoAnswer {
        engine: String,
    },
    NoEngine {
        engine: String,
    },
    NoEngines,
    EngineSaid {
        engine: String,
        /// What the engine said, as it said it.
        detail: String,
    },
    NotFound {
        engine: String,
        by: SavedContainerByItem,
        containers: Vec<String>,
    },
    Several {
        by: SavedContainerByItem,
        containers: Vec<String>,
    },
}

/// How a saved container is found: by its name, or by a label `key=value`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SavedContainerByItem {
    Name { name: String },
    Label { label: String },
}

impl From<SavedContainerBy> for SavedContainerByItem {
    fn from(by: SavedContainerBy) -> Self {
        match by {
            SavedContainerBy::Name { name } => Self::Name { name },
            SavedContainerBy::Label { label } => Self::Label { label },
        }
    }
}

impl From<SavedContainerProblem> for SavedContainerProblemItem {
    fn from(problem: SavedContainerProblem) -> Self {
        match problem {
            SavedContainerProblem::NoAnswer { engine } => Self::NoAnswer { engine },
            SavedContainerProblem::NoEngine { engine } => Self::NoEngine { engine },
            SavedContainerProblem::NoEngines => Self::NoEngines,
            SavedContainerProblem::EngineSaid { engine, detail } => {
                Self::EngineSaid { engine, detail }
            }
            SavedContainerProblem::NotFound {
                engine,
                by,
                containers,
            } => Self::NotFound {
                engine,
                by: by.into(),
                containers,
            },
            SavedContainerProblem::Several { by, containers } => Self::Several {
                by: by.into(),
                containers,
            },
        }
    }
}

impl From<BeforeConnectProblem> for BeforeConnectProblemItem {
    fn from(problem: BeforeConnectProblem) -> Self {
        match problem {
            BeforeConnectProblem::NotDefined => Self::NotDefined,
            BeforeConnectProblem::Exited { code } => Self::Exited { code },
            BeforeConnectProblem::Ended => Self::Ended,
            BeforeConnectProblem::TimedOut { seconds } => Self::TimedOut { seconds },
            BeforeConnectProblem::NotStopped { seconds } => Self::NotStopped { seconds },
            BeforeConnectProblem::NotHeld { detail } => Self::NotHeld { detail },
            BeforeConnectProblem::NotStarted { detail } => Self::NotStarted { detail },
            BeforeConnectProblem::ProgramMissing { missing } => Self::ProgramMissing {
                missing: missing.into(),
            },
            BeforeConnectProblem::DidNotStart { program, detail } => {
                Self::DidNotStart { program, detail }
            }
            BeforeConnectProblem::Arguments { problem } => Self::Arguments {
                problem: problem.into(),
            },
            BeforeConnectProblem::OnlyWhenStarted { connection } => {
                Self::OnlyWhenStarted { connection }
            }
            BeforeConnectProblem::AnswerNotKept { detail } => Self::AnswerNotKept { detail },
            BeforeConnectProblem::AnswersUnreadable { detail } => {
                Self::AnswersUnreadable { detail }
            }
        }
    }
}

/// A hop of a route, counted from 1, and its host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FailedHopItem {
    pub number: u32,
    pub host: String,
}

impl From<FailedHop> for FailedHopItem {
    fn from(hop: FailedHop) -> Self {
        Self {
            number: hop.number,
            host: hop.host,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FailedPlaceItem {
    Hop { hop: FailedHopItem },
    Device { host: String, port: u16 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LoginTriedItem {
    Password,
    KeyboardInteractive,
    Agent,
    /// A key file, or none at all when `path` is `null`.
    Key {
        path: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProxyProblemItem {
    Unreachable,
    Rejected,
    Target,
    Timeout,
    Protocol,
}

impl From<FailureKind> for FailureKindItem {
    fn from(kind: FailureKind) -> Self {
        match kind {
            FailureKind::HostKeyChanged { stored } => Self::HostKeyChanged {
                stored: stored.into(),
            },
            FailureKind::HostKeyRevoked { stored } => Self::HostKeyRevoked {
                stored: stored.into(),
            },
            FailureKind::HybridHostKeyMissing { stored } => Self::HybridHostKeyMissing {
                stored: stored.into(),
            },
            FailureKind::HostKeyRejected { hop } => Self::HostKeyRejected { hop: hop.into() },
            FailureKind::Authentication { hop, user, tried } => Self::Authentication {
                hop: hop.into(),
                user,
                tried: tried
                    .into_iter()
                    .map(|tried| match tried {
                        LoginTried::Password => LoginTriedItem::Password,
                        LoginTried::KeyboardInteractive => LoginTriedItem::KeyboardInteractive,
                        LoginTried::Agent => LoginTriedItem::Agent,
                        LoginTried::Key { path } => LoginTriedItem::Key { path },
                    })
                    .collect(),
            },
            FailureKind::Unreachable { place, detail } => Self::Unreachable {
                place: match place {
                    FailedPlace::Hop { hop } => FailedPlaceItem::Hop { hop: hop.into() },
                    FailedPlace::Device { host, port } => FailedPlaceItem::Device { host, port },
                },
                detail,
            },
            FailureKind::Timeout { hop, seconds } => Self::Timeout {
                hop: hop.into(),
                seconds,
            },
            FailureKind::Proxy {
                proxy,
                problem,
                detail,
            } => Self::Proxy {
                proxy,
                problem: match problem {
                    ProxyProblem::Unreachable => ProxyProblemItem::Unreachable,
                    ProxyProblem::Rejected => ProxyProblemItem::Rejected,
                    ProxyProblem::Target => ProxyProblemItem::Target,
                    ProxyProblem::Timeout => ProxyProblemItem::Timeout,
                    ProxyProblem::Protocol => ProxyProblemItem::Protocol,
                },
                detail,
            },
            FailureKind::SessionRefused { hop, open } => Self::SessionRefused {
                hop: hop.into(),
                open,
            },
            FailureKind::Cancelled => Self::Cancelled,
            FailureKind::BeforeConnect { tool, problem } => Self::BeforeConnect {
                tool,
                problem: problem.into(),
            },
            FailureKind::ProfileProgram {
                profile,
                program,
                problem,
            } => Self::ProfileProgram {
                profile,
                program,
                problem: problem.into(),
            },
            FailureKind::SavedContainer { problem } => Self::SavedContainer {
                problem: problem.into(),
            },
            FailureKind::NotForwarded { hop, detail } => Self::NotForwarded {
                hop: hop.into(),
                detail,
            },
            FailureKind::UnknownEncoding { encoding } => Self::UnknownEncoding { encoding },
            FailureKind::SecretsStopped => Self::SecretsStopped,
            FailureKind::NoTerminal { detail } => Self::NoTerminal { detail },
            FailureKind::ProgramDidNotStart { program, detail } => {
                Self::ProgramDidNotStart { program, detail }
            }
            FailureKind::Hop { hop, problem } => Self::Hop {
                hop: hop.into(),
                problem: problem.into(),
            },
            FailureKind::Route { problem } => Self::Route {
                problem: problem.into(),
            },
            FailureKind::Connect { hop, problem } => Self::Connect {
                hop: hop.into(),
                problem: problem.into(),
            },
            FailureKind::Secrets { problem } => Self::Secrets {
                problem: problem.into(),
            },
            FailureKind::CoreClosing => Self::CoreClosing,
            FailureKind::UpdateInstalling => Self::UpdateInstalling,
            FailureKind::Other { detail } => Self::Other { detail },
        }
    }
}

/// Why a session never connected; `message` names the hop and holds no secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FailureItem {
    pub stage: ConnectStageItem,
    pub kind: FailureKindItem,
    #[specta(type = String)]
    pub message: spelaionssh_core::Said,
}

impl From<Failure> for FailureItem {
    fn from(failure: Failure) -> Self {
        Self {
            stage: failure.stage.into(),
            kind: failure.kind.into(),
            message: failure.message,
        }
    }
}

/// The life of a session, as the core owns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum SessionStateItem {
    Connecting { stage: ConnectStageItem },
    Connected,
    Disconnected { reason: DisconnectReasonItem },
    Failed { failure: FailureItem },
    Closed,
}

impl From<SessionState> for SessionStateItem {
    fn from(state: SessionState) -> Self {
        match state {
            SessionState::Connecting { stage } => Self::Connecting {
                stage: stage.into(),
            },
            SessionState::Connected => Self::Connected,
            SessionState::Disconnected { reason } => Self::Disconnected {
                reason: reason.into(),
            },
            SessionState::Failed { failure } => Self::Failed {
                failure: failure.into(),
            },
            SessionState::Closed => Self::Closed,
        }
    }
}

/// A session as the core lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionItem {
    pub session: SessionIdItem,
    pub kind: SessionKindItem,
    pub connection: Option<ConnectionKeyItem>,
    pub name: String,
    pub state: SessionStateItem,
    /// Which connection of its route the session is on (1 the first, ADR-021); `None` until
    /// it has a channel.
    pub connection_number: Option<u32>,
    /// The legacy algorithms it is connected with (ADR-019); empty when it uses none.
    pub legacy_algorithms: Vec<String>,
    /// What its options did (SSH-71); empty when they said nothing.
    pub notices: Vec<SessionNoticeItem>,
    /// The key exchange each hop of its route agreed, its host key and the person's login
    /// (AUTH-10); empty until its connection is up, and for a session with no SSH connection.
    pub key_exchanges: Vec<KeyExchangeItem>,
    /// Every part of every hop is post-quantum, as the core decides it (AUTH-10).
    pub post_quantum_throughout: bool,
    /// The post-quantum host keys its servers proved and nothing pins yet (ADR-029).
    pub host_key_offers: Vec<HostKeyOfferItem>,
    /// Its server's CPU, memory and disk (ADR-041); `null` when they are not shown for it.
    pub server_figures: Option<ServerFiguresItem>,
}

/// A post-quantum host key a known host's server proved (ADR-029), for the window to offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyOfferItem {
    /// The hop, counted from 1; the last one is the server. It names the offer.
    pub hop: u32,
    pub host: String,
    pub port: u16,
    /// `SHA256:…`.
    pub fingerprint: String,
    pub place: HostKeyPlaceItem,
}

/// What can be done with a proven host key, as the core decided it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HostKeyPlaceItem {
    /// The person may add it to the app's own `known_hosts`.
    AppFile,
    /// A team's `file` decides for the host: `line` is for the team to pin there.
    TeamFile { file: String, line: String },
}

impl From<spelaionssh_core::HostKeyOffer> for HostKeyOfferItem {
    fn from(offer: spelaionssh_core::HostKeyOffer) -> Self {
        use spelaionssh_core::HostKeyOfferPlace;
        Self {
            hop: offer.hop,
            host: offer.host,
            port: offer.port,
            fingerprint: offer.fingerprint,
            place: match offer.place {
                HostKeyOfferPlace::AppFile => HostKeyPlaceItem::AppFile,
                HostKeyOfferPlace::TeamFile { file, line } => HostKeyPlaceItem::TeamFile {
                    file: file.display().to_string(),
                    line,
                },
            },
        }
    }
}

/// What one hop agreed for its key exchange, which host key its server proved itself with and
/// how the person logged in there, each post-quantum or not (AUTH-10, ADR-029).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyExchangeItem {
    /// The hop, counted from 1; the last one is the server.
    pub hop: u32,
    pub name: String,
    pub post_quantum: bool,
    pub host_key: HostKeyItem,
    pub login: LoginItem,
}

impl From<spelaionssh_core::HopKeyExchange> for KeyExchangeItem {
    fn from(exchange: spelaionssh_core::HopKeyExchange) -> Self {
        Self {
            hop: exchange.hop,
            name: exchange.name,
            post_quantum: exchange.post_quantum,
            host_key: exchange.host_key.into(),
            login: exchange.login.into(),
        }
    }
}

/// The host key a hop's server proved itself with (ADR-029), as the core decided it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HostKeyItem {
    /// A key pinned for the host, or accepted on first use.
    Key {
        algorithm: String,
        post_quantum: bool,
    },
    /// A host certificate an authority trusted for the host signed.
    Certificate {
        algorithm: String,
        authority: String,
        post_quantum: bool,
    },
    /// What would be post-quantum, but a classical authority is trusted for the host.
    ClassicalAuthorityTrusted { algorithm: String },
}

impl From<spelaionssh_core::HostKeyPart> for HostKeyItem {
    fn from(part: spelaionssh_core::HostKeyPart) -> Self {
        use spelaionssh_core::HostKeyPart;
        match part {
            HostKeyPart::Key {
                algorithm,
                post_quantum,
            } => Self::Key {
                algorithm,
                post_quantum,
            },
            HostKeyPart::Certificate {
                algorithm,
                authority,
                post_quantum,
            } => Self::Certificate {
                algorithm,
                authority,
                post_quantum,
            },
            HostKeyPart::ClassicalAuthorityTrusted { algorithm } => {
                Self::ClassicalAuthorityTrusted { algorithm }
            }
        }
    }
}

/// How the person logged in at a hop (ADR-029), as the core decided it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LoginItem {
    Key {
        algorithm: String,
        post_quantum: bool,
    },
    Certificate {
        algorithm: String,
        authority: String,
        post_quantum: bool,
    },
    /// A password: no key of the person's.
    Password,
    /// Keyboard-interactive: no key of the person's.
    KeyboardInteractive,
}

impl From<spelaionssh_core::LoginPart> for LoginItem {
    fn from(part: spelaionssh_core::LoginPart) -> Self {
        use spelaionssh_core::LoginPart;
        match part {
            LoginPart::Key {
                algorithm,
                post_quantum,
            } => Self::Key {
                algorithm,
                post_quantum,
            },
            LoginPart::Certificate {
                algorithm,
                authority,
                post_quantum,
            } => Self::Certificate {
                algorithm,
                authority,
                post_quantum,
            },
            LoginPart::Password => Self::Password,
            LoginPart::KeyboardInteractive => Self::KeyboardInteractive,
        }
    }
}

/// Something a session's options did, for the window to say (SSH-71).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "notice", rename_all = "camelCase")]
pub enum SessionNoticeItem {
    /// The person's agent is forwarded to the server: it can ask the agent to sign while the
    /// connection is up.
    AgentForwarded,
    /// The server refused to forward the agent.
    AgentForwardingRefused,
    /// The server did not set these environment variables.
    EnvRefused { names: Vec<String> },
    /// X11 is forwarded to `display`: the server can show windows on it, watch it and type
    /// into it.
    X11Forwarded { display: String },
    /// The server refused X11 forwarding.
    X11Refused,
    /// No X server answers here (`display`, `null` when none is set): not forwarded, and why.
    X11Unavailable {
        display: Option<String>,
        why: String,
    },
    /// The shell did not start in the server's start directory (SSH-120), as its file writes
    /// it, and why: it started in the home directory.
    StartDirectoryNotUsed {
        directory: String,
        problem: StartDirectoryProblemItem,
    },
}

/// Why a shell did not start in its start directory (SSH-120).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StartDirectoryProblemItem {
    /// `cd` could not enter it, with the first line of what the server said.
    Missing { detail: String },
    /// The account's login shell does not read a quoted path as a POSIX shell does: nothing
    /// with the directory was sent.
    ShellNotPosix,
    /// The server did not answer the questions asked before the shell.
    NoAnswer,
    /// The directory cannot be written as a command's word.
    Unwritable,
}

impl From<StartDirectoryProblem> for StartDirectoryProblemItem {
    fn from(problem: StartDirectoryProblem) -> Self {
        match problem {
            StartDirectoryProblem::Missing { detail } => Self::Missing { detail },
            StartDirectoryProblem::ShellNotPosix => Self::ShellNotPosix,
            StartDirectoryProblem::NoAnswer => Self::NoAnswer,
            StartDirectoryProblem::Unwritable => Self::Unwritable,
        }
    }
}

impl From<SessionNotice> for SessionNoticeItem {
    fn from(notice: SessionNotice) -> Self {
        match notice {
            SessionNotice::AgentForwarded => Self::AgentForwarded,
            SessionNotice::AgentForwardingRefused => Self::AgentForwardingRefused,
            SessionNotice::EnvRefused { names } => Self::EnvRefused { names },
            SessionNotice::X11Forwarded { display } => Self::X11Forwarded { display },
            SessionNotice::X11Refused => Self::X11Refused,
            SessionNotice::X11Unavailable { display, why } => Self::X11Unavailable { display, why },
            SessionNotice::StartDirectoryNotUsed { directory, problem } => {
                Self::StartDirectoryNotUsed {
                    directory,
                    problem: problem.into(),
                }
            }
        }
    }
}

impl From<SessionSummary> for SessionItem {
    fn from(summary: SessionSummary) -> Self {
        Self {
            session: SessionIdItem(summary.session.0),
            kind: summary.kind.into(),
            connection: summary.connection.as_ref().map(ConnectionKeyItem::from),
            name: summary.name,
            state: summary.state.into(),
            connection_number: summary.connection_number,
            legacy_algorithms: summary.legacy_algorithms,
            notices: summary.notices.into_iter().map(Into::into).collect(),
            post_quantum_throughout: spelaionssh_core::HopKeyExchange::post_quantum_throughout(
                &summary.key_exchanges,
            ),
            key_exchanges: summary.key_exchanges.into_iter().map(Into::into).collect(),
            host_key_offers: summary
                .host_key_offers
                .into_iter()
                .map(Into::into)
                .collect(),
            server_figures: summary.server_figures.map(Into::into),
        }
    }
}

/// What the core announced, told to every window.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum SessionEvent {
    Opened {
        session: SessionItem,
    },
    Changed {
        session: SessionIdItem,
        state: SessionStateItem,
    },
    /// The session is on connection `number` of its route (ADR-021).
    OnConnection {
        session: SessionIdItem,
        number: u32,
    },
    /// The session is connected with legacy algorithms, which it names (ADR-019).
    LegacyAlgorithms {
        session: SessionIdItem,
        algorithms: Vec<String>,
    },
    /// The key exchange each hop of the session's route agreed, its host key and the person's
    /// login (AUTH-10), and whether every part of every hop is post-quantum.
    KeyExchanges {
        session: SessionIdItem,
        exchanges: Vec<KeyExchangeItem>,
        #[serde(rename = "postQuantumThroughout")]
        post_quantum_throughout: bool,
    },
    /// The post-quantum host keys the session offers now (ADR-029), none once each is added or
    /// its connection ends.
    HostKeyOffers {
        session: SessionIdItem,
        offers: Vec<HostKeyOfferItem>,
    },
    /// The CPU, memory and disk of the session's server (ADR-041), or `null` when they are no
    /// longer shown for it.
    ServerFigures {
        session: SessionIdItem,
        figures: Option<ServerFiguresItem>,
    },
    /// What the session's options did (SSH-71): agent forwarding on, or what the server refused.
    Notices {
        session: SessionIdItem,
        notices: Vec<SessionNoticeItem>,
    },
    Removed {
        session: SessionIdItem,
    },
    /// Input groups arrive with SSH-42; their changes are passed on as they are.
    GroupChanged {
        group: u32,
        members: Vec<SessionIdItem>,
    },
    /// A password the person asked to remember was not saved in the system keychain;
    /// `message` says why, never the password. The session goes on.
    SecretNotSaved {
        session: SessionIdItem,
        message: String,
    },
    /// The session's log could not be written; `message` names the file and why. The session
    /// goes on.
    SessionLogFailed {
        session: SessionIdItem,
        message: String,
    },
    /// One more line of the session's connection log, as the panel shows it.
    LogLine {
        session: SessionIdItem,
        line: String,
    },
}

impl From<CoreEvent> for SessionEvent {
    fn from(event: CoreEvent) -> Self {
        match event {
            CoreEvent::SessionOpened {
                session,
                kind,
                connection,
                name,
                state,
            } => Self::Opened {
                session: SessionItem {
                    session: SessionIdItem(session.0),
                    kind: kind.into(),
                    connection: connection.as_ref().map(ConnectionKeyItem::from),
                    name,
                    state: state.into(),
                    connection_number: None,
                    legacy_algorithms: Vec::new(),
                    notices: Vec::new(),
                    key_exchanges: Vec::new(),
                    post_quantum_throughout: false,
                    host_key_offers: Vec::new(),
                    server_figures: None,
                },
            },
            CoreEvent::SessionChanged { session, state } => Self::Changed {
                session: SessionIdItem(session.0),
                state: state.into(),
            },
            CoreEvent::SessionOnConnection { session, number } => Self::OnConnection {
                session: SessionIdItem(session.0),
                number,
            },
            CoreEvent::LegacyAlgorithms {
                session,
                algorithms,
            } => Self::LegacyAlgorithms {
                session: SessionIdItem(session.0),
                algorithms,
            },
            CoreEvent::KeyExchanges { session, exchanges } => Self::KeyExchanges {
                session: SessionIdItem(session.0),
                post_quantum_throughout: spelaionssh_core::HopKeyExchange::post_quantum_throughout(
                    &exchanges,
                ),
                exchanges: exchanges.into_iter().map(Into::into).collect(),
            },
            CoreEvent::HostKeyOffers { session, offers } => Self::HostKeyOffers {
                session: SessionIdItem(session.0),
                offers: offers.into_iter().map(Into::into).collect(),
            },
            CoreEvent::ServerFigures { session, figures } => Self::ServerFigures {
                session: SessionIdItem(session.0),
                figures: figures.map(Into::into),
            },
            CoreEvent::SessionNotices { session, notices } => Self::Notices {
                session: SessionIdItem(session.0),
                notices: notices.into_iter().map(Into::into).collect(),
            },
            CoreEvent::SessionRemoved { session } => Self::Removed {
                session: SessionIdItem(session.0),
            },
            // Which members are not connected is the window's to show with SSH-43.
            CoreEvent::GroupChanged { group, members, .. } => Self::GroupChanged {
                group: u32::try_from(group.0).unwrap_or(u32::MAX),
                members: members.into_iter().map(|m| SessionIdItem(m.0)).collect(),
            },
            CoreEvent::SecretNotSaved { session, message } => Self::SecretNotSaved {
                session: SessionIdItem(session.0),
                message,
            },
            CoreEvent::SessionLogFailed { session, message } => Self::SessionLogFailed {
                session: SessionIdItem(session.0),
                message,
            },
            CoreEvent::SessionLog { session, line } => Self::LogLine {
                session: SessionIdItem(session.0),
                line: line.to_string(),
            },
        }
    }
}

/// A terminal's size in cells. The core takes at least 1×1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TerminalSizeItem {
    pub cols: u16,
    pub rows: u16,
}

impl From<TerminalSizeItem> for TerminalSize {
    fn from(size: TerminalSizeItem) -> Self {
        TerminalSize {
            cols: size.cols.max(1),
            rows: size.rows.max(1),
        }
    }
}

/// Every session that exists, in the order they were opened.
#[command]
pub async fn list_sessions(state: State<'_, Option<Sessions>>) -> CmdResult<Vec<SessionItem>> {
    Ok(core(&state)?
        .sessions()
        .into_iter()
        .map(SessionItem::from)
        .collect())
}

/// Opens a session to a connection, reading the files again first so a connection just added
/// or changed opens as it is now. Connecting goes on behind, announced as `SessionEvent`s;
/// failing to connect is the session's state, not an error here. Its questions are asked in
/// the window that called this.
#[command]
pub async fn open_session(
    key: ConnectionKeyItem,
    size: TerminalSizeItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SessionIdItem> {
    let core = core(&state)?;
    let prompts = state
        .as_ref()
        .map(|sessions| sessions.prompts.clone())
        .ok_or(CommandError::NoPersonalFolder)?;
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let config = load_config(&personal);
    let key: spelaionssh_core::ConnectionKey = key.into();
    // The name the questions show; the core resolves the connection itself and refuses what
    // does not resolve.
    let name = config
        .resolve(&key)
        .map(|connection| connection.name)
        .unwrap_or_else(|_| key.id.to_string());
    core.reload(config);
    let interaction = crate::prompts::interaction(&prompts, &window, name);
    let session = core
        .open(&key, size.into(), interaction)
        .await
        .map_err(not_opened)?;
    let session = crate::windows::opened(&window, &core, session);
    crate::at_hand::record(window.app_handle(), crate::at_hand::Change::Opened(key)).await;
    Ok(session)
}

/// A quick connection's target as the page shows it (CONN-5); it moves with its tab to another
/// window (SSH-41).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QuickItem {
    /// As it is typed again: what names the tab and reopens it.
    pub text: String,
    pub protocol: crate::connections::ProtocolItem,
    pub user: Option<String>,
    pub host: String,
    /// Written only when it was typed; the protocol's own otherwise.
    pub port: Option<u16>,
    /// The person turned the legacy algorithms on for it (ADR-019).
    pub legacy_algorithms: bool,
}

/// A quick connection opened: its session, and what it reaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct QuickOpened {
    pub session: SessionIdItem,
    pub target: QuickItem,
}

/// Opens a quick connection (CONN-5): `text` is `user@host:port`, `ssh://…` or `telnet://…`,
/// read by the configuration. No file is saved. Its questions are asked in this window.
#[command]
pub async fn open_quick_session(
    text: String,
    legacy_algorithms: bool,
    size: TerminalSizeItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<QuickOpened> {
    let mut target =
        spelaionssh_config::QuickTarget::parse(&text).map_err(|error| CommandError::NotOpened {
            reason: crate::reasons::quick(error),
        })?;
    // Only from the person's own tick, never from what was typed (ADR-019).
    target.legacy_algorithms = legacy_algorithms;
    let core = core(&state)?;
    let prompts = state
        .as_ref()
        .map(|sessions| sessions.prompts.clone())
        .ok_or(CommandError::NoPersonalFolder)?;
    let interaction = crate::prompts::interaction(&prompts, &window, target.text());
    let session = core.open_quick(&target, size.into(), interaction);
    Ok(QuickOpened {
        session: crate::windows::opened(&window, &core, session),
        target: QuickItem {
            text: target.text(),
            protocol: target.protocol.into(),
            user: target.user.clone(),
            host: target.host.clone(),
            port: target.port,
            legacy_algorithms: target.legacy_algorithms,
        },
    })
}

/// A session's connection log so far (TERM-12), each line as the panel shows it.
#[command]
pub async fn session_log(
    session: SessionIdItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    Ok(core(&state)?
        .session_log(spelaionssh_core::SessionId(session.0))
        .iter()
        .map(ToString::to_string)
        .collect())
}

/// Saves a session's connection log, as the panel shows it, to a new file of the personal
/// folder's `ssh/logs/`, and only when the person asks: its path. The log holds no secret.
#[command]
pub async fn save_session_log(
    session: SessionIdItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<String> {
    let core = core(&state)?;
    let id = spelaionssh_core::SessionId(session.0);
    let name = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == id)
        .map(|summary| summary.name)
        .ok_or(CommandError::NotFound)?;
    let lines: Vec<String> = core
        .session_log(id)
        .iter()
        .map(ToString::to_string)
        .collect();
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let folder = personal.join("ssh").join("logs");
    // A file's name of the session's name: letters, digits, `.`, `_` and `-`, the rest `-`.
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();
    let file = folder.join(format!("{safe}-{seconds}.log"));
    let not_saved = |at: &std::path::Path, error: std::io::Error| {
        crate::reasons::not_saved(crate::reasons::io(at, &error))
    };
    std::fs::create_dir_all(&folder).map_err(|error| not_saved(&folder, error))?;
    let mut text = lines.join("\n");
    text.push('\n');
    std::fs::write(&file, text).map_err(|error| not_saved(&file, error))?;
    Ok(file.display().to_string())
}

/// The personal folder's files and the open team folders', with the settings' keepalive for
/// servers that set none.
pub(crate) fn load_config(personal: &std::path::Path) -> spelaionssh_config::Config {
    let settings = crate::settings::current();
    crate::connections::load_all(personal)
        .with_keepalive_interval(settings.connection.keepalive_interval)
        .with_terminal_type(&settings.terminal.term_type)
        .with_session_log(settings.session_log)
        .with_x11_display(&settings.connection.x11_display)
        .with_local_shell(settings.local_shell)
}

/// A local shell tab's session (SSH-108), and the name its program gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct LocalShellOpened {
    pub session: SessionIdItem,
    pub name: String,
}

/// Opens a shell of this computer in a new tab (WORK-8, SSH-108): the settings' `[local_shell]`,
/// else this computer's own, read again first. No file holds it. Its program not being on this
/// machine is the error, said in the person's terms.
#[command]
pub async fn open_local_shell(
    size: TerminalSizeItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<LocalShellOpened> {
    let core = core(&state)?;
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    core.reload(load_config(&personal));
    let session = core
        .open_local_shell(size.into())
        .map_err(|missing| crate::reasons::not_opened(crate::reasons::program_missing(missing)))?;
    let name = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .map(|summary| summary.name)
        .unwrap_or_default();
    Ok(LocalShellOpened {
        session: crate::windows::opened(&window, &core, session),
        name,
    })
}

/// A shell found on this computer, for the settings to offer (SSH-108).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FoundShellItem {
    /// What the settings' program is set to for it.
    pub program: String,
    /// Its full path, shown beside it.
    pub path: String,
}

/// The shells found on this computer, this computer's own first; and that one's program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalShells {
    pub found: Vec<FoundShellItem>,
    /// What runs when the settings name no program.
    pub default_program: String,
}

#[command]
pub async fn local_shells() -> CmdResult<LocalShells> {
    let (found, default_program) = tauri::async_runtime::spawn_blocking(|| {
        (
            spelaionssh_core::local::found_shells(),
            spelaionssh_core::local::default_shell().0,
        )
    })
    .await
    .map_err(|error| CommandError::NotOpened {
        reason: crate::reasons::ReasonItem::System {
            detail: error.to_string(),
        },
    })?;
    Ok(LocalShells {
        found: found
            .into_iter()
            .map(|shell| FoundShellItem {
                program: shell.program,
                path: shell.path.display().to_string(),
            })
            .collect(),
        default_program,
    })
}

/// Connects a disconnected or failed session again, in the same tab: the files are read again
/// first, and its questions are asked in the window that called this. Nothing typed before is
/// sent again. A session that is connecting or connected is left as it is.
#[command]
pub async fn reconnect_session(
    session: SessionIdItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let core = core(&state)?;
    let prompts = state
        .as_ref()
        .map(|sessions| sessions.prompts.clone())
        .ok_or(CommandError::NoPersonalFolder)?;
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    core.reload(load_config(&personal));
    let id = SessionId(session.0);
    let name = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == id)
        .map(|summary| summary.name)
        .ok_or(CommandError::NotFound)?;
    let interaction = crate::prompts::interaction(&prompts, &window, name);
    core.reconnect(id, interaction).map_err(not_opened)
}

/// Why the core did not resolve a connection, as the page tells it: a team folder to trust or
/// to review is a variant of its own, so the page can say where to do it.
pub(crate) fn not_opened(error: ResolveError) -> CommandError {
    crate::reasons::resolve(error).into_error(crate::reasons::not_opened)
}

/// Puts `session` in the input group `group`, or in a new one of its own when `group` is
/// `None`, and returns the group (ADR-009, SSH-43). `agreed` says the window asked the person,
/// naming this session, and they said yes: the core refuses a server that asks first without it
/// (`GroupMustAsk`), and the window asks then.
#[command]
pub async fn join_group(
    session: SessionIdItem,
    group: Option<u32>,
    agreed: bool,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<u32> {
    let joining = if agreed {
        Joining::PersonAgreed
    } else {
        Joining::NotAsked
    };
    let joined = core(&state)?
        .join(
            group.map(|g| GroupId(u64::from(g))),
            SessionId(session.0),
            joining,
        )
        .map_err(join_error)?;
    Ok(u32::try_from(joined.0).unwrap_or(u32::MAX))
}

/// Why a session did not join, for the window: a server that asks first is a question to ask,
/// not a failure to show.
fn join_error(error: GroupError) -> CommandError {
    match error {
        GroupError::MustAsk { name } => CommandError::GroupMustAsk { name },
        GroupError::NoSession(_) | GroupError::NoGroup(_) => CommandError::NotJoined {
            detail: error.to_string(),
        },
    }
}

/// Takes `session` out of its input group: one action (WORK-4).
#[command]
pub async fn leave_group(
    session: SessionIdItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    core(&state)?.leave(SessionId(session.0));
    Ok(())
}

/// Ends the session, whatever its state.
#[command]
pub async fn close_session(
    session: SessionIdItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    core(&state)?.close(SessionId(session.0));
    Ok(())
}

/// Detaches a view; its session goes on.
#[command]
pub async fn detach_view(
    view: ViewIdItem,
    window: WebviewWindow,
    windows: State<'_, Windows>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    core(&state)?.detach(ViewId(view.0));
    windows.tabs().detached(window.label(), view);
    Ok(())
}

/// The view has drawn its session's output up to `offset`.
#[command]
pub async fn acknowledge_view(
    view: ViewIdItem,
    offset: OffsetItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    core(&state)?.acknowledge(ViewId(view.0), offset.0);
    Ok(())
}

/// The person is in this view now (ADR-020).
#[command]
pub async fn focus_view(view: ViewIdItem, state: State<'_, Option<Sessions>>) -> CmdResult<()> {
    core(&state)?.focus(ViewId(view.0));
    Ok(())
}

/// The window's title, built by the page from the tab in front and the settings' pattern
/// (SSH-23): from the server's own configuration only, never from what a server sent.
#[command]
pub async fn set_window_title(title: String, window: tauri::WebviewWindow) -> CmdResult<()> {
    let title: String = title
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    // A window that cannot take a title keeps its own.
    let _ = window.set_title(&title);
    // The other windows' "Move to" menus name it by its title.
    let _ = crate::windows::WindowsChanged.emit(window.app_handle());
    Ok(())
}

/// "Full screen" (SSH-47): the window fills the screen, or goes back. Returns whether it is in
/// full screen now.
#[command]
pub async fn toggle_full_screen(window: tauri::WebviewWindow) -> CmdResult<bool> {
    let now = !window.is_fullscreen().unwrap_or(false);
    window
        .set_fullscreen(now)
        .map_err(|error| CommandError::Internal {
            command: format!("toggle_full_screen: {error}"),
        })?;
    Ok(now)
}

/// The view is this size now.
#[command]
pub async fn resize_view(
    view: ViewIdItem,
    size: TerminalSizeItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    core(&state)?.resize(ViewId(view.0), size.into());
    Ok(())
}

/// What marks the core's drawing of the screen on the output channel, in place of an offset:
/// no batch can start there.
const SCREEN_MARK: u64 = u64::MAX;

/// A view over two channels to the page: raw bytes for the output, each message the batch's
/// offset (8 bytes, little-endian) and then its bytes, never JSON or base64; the core's drawing
/// of the screen the same way with [`SCREEN_MARK`] for its offset; typed states.
struct ChannelSink {
    output: Channel<InvokeResponseBody>,
    states: Channel<SessionStateItem>,
}

impl ChannelSink {
    fn send(&self, offset: u64, bytes: &[u8]) -> Result<(), ViewGone> {
        let mut message = Vec::with_capacity(8 + bytes.len());
        message.extend_from_slice(&offset.to_le_bytes());
        message.extend_from_slice(bytes);
        self.output
            .send(InvokeResponseBody::Raw(message))
            .map_err(|_| ViewGone)
    }
}

impl ViewSink for ChannelSink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        self.send(batch.offset, &batch.bytes)
    }

    /// The core's copy of the screen, drawn on top of the replayed output (ADR-020): the page
    /// writes it like a batch and acknowledges where its live stream starts only once it has
    /// drawn it, so nothing it sends meanwhile reaches the program.
    fn screen(&self, drawing: Vec<u8>) -> Result<(), ViewGone> {
        self.send(SCREEN_MARK, &drawing)
    }

    fn state(&self, state: &SessionState) -> Result<(), ViewGone> {
        self.states
            .send(SessionStateItem::from(state.clone()))
            .map_err(|_| ViewGone)
    }
}

/// The commands outside tauri-specta, which types neither a channel of raw bytes nor a raw
/// request body; their TypeScript wrappers are in `src/terminalIpc.ts`. Like every command,
/// they answer when they panic (`panics::catch_sync` runs the whole handler).
pub fn raw_handler(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool =
        tauri::generate_handler![attach_view, terminal_input];
    handler(invoke)
}

/// Attaches a terminal to a session: it gets the session's state on `states`, then its
/// rebuilt screen and the live stream on `output`. It becomes the session's speaking view.
/// Its id; an error when the session is not there any more.
#[command(raw)]
fn attach_view(
    session: u64,
    output: Channel<InvokeResponseBody>,
    states: Channel<SessionStateItem>,
    window: WebviewWindow,
    windows: State<'_, Windows>,
    state: State<'_, Option<Sessions>>,
) -> Result<u64, CommandError> {
    let core = core(&state)?;
    let view = core
        .attach(SessionId(session), Arc::new(ChannelSink { output, states }))
        .ok_or(CommandError::NotFound)?;
    // Its window may have gone meanwhile, and then nothing would detach it.
    if !windows.tabs().attached(window.label(), ViewIdItem(view.0)) {
        core.detach(view);
    }
    Ok(view.0)
}

/// Bytes a terminal sent (typed, pasted, or its answer to the program), as the request's raw
/// body; the session and view in the `x-session` and `x-view` headers. The core decides
/// whether they reach the program (ADR-020).
#[command(raw)]
fn terminal_input(
    request: tauri::ipc::Request<'_>,
    state: State<'_, Option<Sessions>>,
) -> Result<(), CommandError> {
    // The measurement build: when the bytes of a key arrived (SSH-152).
    #[cfg(feature = "measure")]
    crate::measure::PROBE.on_input(std::time::Instant::now());
    let core = core(&state)?;
    let header = |name: &str| -> Option<u64> {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok())
    };
    let (Some(session), Some(view)) = (header("x-session"), header("x-view")) else {
        return Err(CommandError::NotFound);
    };
    let bytes = match request.body() {
        InvokeBody::Raw(bytes) => bytes.clone(),
        // Not what the page sends; nothing to write.
        InvokeBody::Json(_) => return Ok(()),
    };
    core.write(SessionId(session), bytes, InputOrigin::View(ViewId(view)));
    Ok(())
}

/// Starts the core and passes its events on to every window.
pub fn setup(app: &tauri::App) {
    let sessions = Sessions::start();
    if let Some(sessions) = &sessions {
        sessions.announce_to(app.handle().clone());
        crate::transfers::announce_to(sessions, app.handle().clone());
        crate::edits::announce_to(sessions, app.handle().clone());
        crate::forwards::announce_to(sessions, app.handle().clone());
        crate::tools::announce_to(sessions, app.handle().clone());
        crate::runner::announce_to(sessions, app.handle().clone());
    }
    app.manage(sessions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_that_asks_first_is_a_question_and_a_group_gone_a_failure() {
        assert_eq!(
            join_error(GroupError::MustAsk {
                name: "db-prod".into()
            }),
            CommandError::GroupMustAsk {
                name: "db-prod".into()
            }
        );
        assert!(matches!(
            join_error(GroupError::NoGroup(4)),
            CommandError::NotJoined { detail } if detail.contains("no input group 4")
        ));
        assert!(matches!(
            join_error(GroupError::NoSession(9)),
            CommandError::NotJoined { detail } if detail.contains("no session 9")
        ));
    }
}
