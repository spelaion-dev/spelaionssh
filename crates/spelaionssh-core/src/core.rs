//! [`Core`]: what the adapters drive (`docs/contracts.md`, "Core → adapters").
//!
//! Each session is an actor ([`crate::actor`]): a tokio task that owns its channel, its
//! output and its views, spoken to through a channel. A server's connections belong to its
//! route's actor ([`crate::routes`]), shared by its sessions. The `Core` keeps only a
//! directory of the sessions, behind a lock that is never held across an `.await`: which
//! exist, the state each announced last, which session each view belongs to, the input groups
//! (ADR-009), and who subscribed.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, Weak};

use spelaion_transport::{Interaction, KnownHosts, KnownHostsError, KnownHostsListing};

use crate::check::{self, ConnectionCheck};
use crate::secrets::{
    Keychain, Programs, SystemKeychain, SystemPrograms, read_route_secrets_with, read_secrets_with,
};
use spelaionssh_config::{
    Config, ConnectionKey, ProfileResolveError, QuickTarget, ResolveError, ResolvedConnection,
    ResolvedEndpoint,
};
use tokio::sync::mpsc;

use crate::actor::{self, Again, Command, Start};
use crate::command_bar::{self, History, LineError, LineSent, Sending};
use crate::connection_log::{Lines, LogLine};
use crate::container_shell::ShellMark;
use crate::containers::InContainer;
use crate::event::CoreEvent;
use crate::forwards::StartedBy;
use crate::groups::{GroupError, Groups, InputGroup, Joining};
use crate::routes::Routes;
use crate::session::{
    GroupId, LifeId, SessionId, SessionKind, SessionState, SessionSummary, TerminalSize, ViewId,
};
use crate::under_way::{Change, Starts, Work};
use crate::view::{InputOrigin, RECENT_OUTPUT_DEFAULT_BYTES, ViewSink};

/// What only the person can do when a connection failed (MCP-4), so an agent is told it
/// instead of being asked anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonAction {
    /// An unknown server's key: they check it and accept it in SpelaionSSH.
    AcceptKey,
    /// A passphrase or a password nobody keeps: they keep it, or load the key into an agent.
    GiveSecret,
    /// A changed or revoked key: they check it in SpelaionSSH; nothing accepts it here.
    CheckKey,
}

impl PersonAction {
    /// What `error` needs from the person, if anything.
    pub(crate) fn of(error: &spelaion_transport::TransportError) -> Option<Self> {
        use spelaion_transport::TransportError;
        match error {
            TransportError::HostKeyRejected { .. } => Some(Self::AcceptKey),
            TransportError::Auth { .. } | TransportError::Cancelled => Some(Self::GiveSecret),
            TransportError::HostKeyChanged { .. }
            | TransportError::HostKeyRevoked { .. }
            | TransportError::HybridHostKeyMissing { .. } => Some(Self::CheckKey),
            TransportError::Connect { .. }
            | TransportError::Timeout { .. }
            | TransportError::Proxy { .. }
            | TransportError::Target { .. }
            | TransportError::SessionRefused { .. }
            | TransportError::Tunnel { .. }
            | TransportError::Hop { .. }
            | TransportError::Route(_) => None,
        }
    }

    /// What an agent reads about it.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::AcceptKey => {
                "the person opens this connection once in SpelaionSSH, checks the server's key and                  accepts it; then call again"
            }
            Self::GiveSecret => {
                "it needs something only the person can give (a key's passphrase, a password): they                  keep it in SpelaionSSH or load the key into their SSH agent; then call again"
            }
            Self::CheckKey => {
                "the person checks it in SpelaionSSH; nothing accepts a changed or revoked key here"
            }
        }
    }
}

/// What an agent reads when its connection failed (MCP-4): what failed, and, where a person
/// must act, what they do in the app. Nothing is ever asked of the agent.
fn agent_says(error: &spelaion_transport::TransportError) -> String {
    match PersonAction::of(error) {
        Some(action) => format!("{error}: {}", action.words()),
        None => error.to_string(),
    }
}

/// Why a server's route was not made, to open a channel on it.
#[derive(Debug)]
pub(crate) enum Unopened {
    /// A Telnet device: it has no channels.
    NotSsh,
    /// It does not resolve now.
    Unresolved(spelaionssh_config::ResolveError),
    /// Its passwords were not read.
    Unreached(crate::Unreached),
}

/// Why a channel the person asked for was not opened on a server's connection.
#[derive(Debug)]
pub(crate) enum NotOpened {
    /// The server could not be reached: why, as a session's failure says it.
    Unavailable(crate::Unreached),
    /// The server took no more sessions on its connection: its own words.
    NoFreeSession(String),
}

impl From<NotOpened> for crate::files::FilesError {
    fn from(not_opened: NotOpened) -> Self {
        match not_opened {
            NotOpened::Unavailable(unreached) => Self::Unavailable(unreached),
            NotOpened::NoFreeSession(said) => Self::NoFreeSession(said),
        }
    }
}

impl From<Unopened> for crate::files::FilesError {
    fn from(unopened: Unopened) -> Self {
        match unopened {
            Unopened::NotSsh => Self::NotSsh,
            Unopened::Unresolved(error) => Self::Unresolved(error),
            Unopened::Unreached(unreached) => Self::Unavailable(unreached),
        }
    }
}

/// How long a connection an agent used stays open once idle, unless set otherwise.
pub const AGENT_IDLE_DEFAULT: std::time::Duration = std::time::Duration::from_secs(300);

/// The core: every session of this run, and the views attached to them. Cloning it gives
/// another handle to the same core. Dropping the last handle ends every session.
#[derive(Clone)]
pub struct Core {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core")
            .field("sessions", &self.sessions().len())
            .finish()
    }
}

/// Every later change, in order, from the moment of subscribing. Nothing is lost: a
/// subscriber that reads slowly gets every event late, never fewer.
#[derive(Debug)]
pub struct Subscription<T> {
    events: mpsc::UnboundedReceiver<T>,
}

impl<T> Subscription<T> {
    /// The next change; `None` once the core is gone.
    pub async fn recv(&mut self) -> Option<T> {
        self.events.recv().await
    }

    /// The next change if there is one already.
    pub fn try_recv(&mut self) -> Option<T> {
        self.events.try_recv().ok()
    }
}

/// Why a connection test could not start. Failing to connect is not one: it is a step of the
/// [`ConnectionCheck`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    #[error(transparent)]
    Resolve(ResolveError),
    #[error(transparent)]
    Profile(ProfileResolveError),
    /// A password reference could not be read (a keychain, `op`, a command).
    #[error("{}", .0.for_person())]
    Secrets(crate::secrets::SecretError),
    /// Reading the route's passwords stopped before it ended.
    #[error("reading the route's passwords stopped")]
    SecretsStopped,
}

/// What every handle of the core and every session's actor share.
pub(crate) struct Shared {
    /// What `open` resolves with: the files as last loaded. Sessions already open keep the
    /// connection they resolved.
    config: RwLock<Config>,
    /// Where `password = { secret = "keychain" }` is read, and remembered.
    keychain: Arc<dyn Keychain>,
    /// What runs `op://` and `cmd:` password references.
    programs: Arc<dyn Programs>,
    routes: Routes,
    /// Uploads and downloads, for every window (SSH-52).
    transfers: crate::transfers::Transfers,
    /// Port forwards, for every window (SSH-67).
    forwards: crate::forwards::Forwards,
    /// The forwards each server's sessions started (FWD-2, SSH-174).
    session_forwards: crate::session_forwards::SessionForwards,
    /// External tools started, for every window (SSH-127).
    tools: crate::tools::Tools,
    /// What is under way with no registry of its own.
    starts: Starts,
    /// The person's own X server, which the app may start and stop (SSH-133).
    x_server: crate::x_server::XServer,
    /// The edits in the person's own editor, shared by every window (SSH-56).
    edits: crate::edits::Edits,
    /// The command runner's runs, for every window (WORK-11, SSH-139).
    runs: crate::runner::Runs,
    next_session: AtomicU64,
    next_view: AtomicU64,
    /// The last key the person typed, which sets the other sessions' pace (SSH-112).
    typing: Arc<crate::pacing::Typing>,
    /// How long a connection an agent used stays open once idle, in milliseconds (ADR-011).
    agent_idle_ms: AtomicU64,
    /// Where agents' calls are told to the app, in the server whose program an update closes.
    agents_work: std::sync::OnceLock<crate::agents_work::AgentsWork>,
    /// Agents' shells of their own (ADR-028): never in `directory`, so never a session of the
    /// person's, never viewed, never in an input group.
    agent_shells: crate::agent_shells::AgentShells,
    /// The servers with a call waiting for the person's approval, and how long it waits
    /// (ADR-034).
    approvals: crate::approval::Approvals,
    /// What the audit calls this run of the MCP server (SSH-301).
    agent_session: String,
    /// Whose CPU, memory and disk are read for the status line (ADR-041). Its lock is taken before
    /// `directory`'s.
    panes: crate::server_figures::panes::Panes,
    /// The shells open in containers and pods, which quitting the app ends (SSH-349).
    container_shells: crate::container_shell::ContainerShells,
    directory: Mutex<Directory>,
}

#[derive(Default)]
struct Directory {
    sessions: BTreeMap<SessionId, Entry>,
    views: HashMap<ViewId, SessionId>,
    /// Who is in which input group. Changed and read only under this lock, which is what
    /// gives every member a group's inputs in the same order.
    groups: Groups,
    /// The command bar's lines (WORK-5), for every window; in memory only.
    command_history: History,
    subscribers: Vec<mpsc::UnboundedSender<CoreEvent>>,
    /// The last life a session started, of any of them.
    last_life: u64,
    /// While new lives are held ([`Core::hold_new_work`]): the last one that is not.
    held_after: Option<LifeId>,
}

impl Directory {
    /// The number of a life that starts now.
    fn new_life(&mut self) -> LifeId {
        self.last_life += 1;
        LifeId(self.last_life)
    }

    /// The lives going on now.
    fn live(&self) -> Vec<LifeId> {
        self.sessions
            .values()
            .filter(|entry| entry.summary.state.is_live())
            .map(|entry| entry.life)
            .collect()
    }
}

/// Nothing that would end with the app starts until this is dropped ([`Core::hold_new_work`]).
pub struct HeldWork {
    shared: Arc<Shared>,
    under_way: Vec<Work>,
}

impl HeldWork {
    /// All that was under way when it was held: nothing is missing, and nothing starts later.
    pub fn under_way(&self) -> &[Work] {
        &self.under_way
    }
}

impl Drop for HeldWork {
    fn drop(&mut self) {
        self.shared.directory().held_after = None;
        self.shared.hold(false);
    }
}

struct Entry {
    summary: SessionSummary,
    /// Its life now, or its last one.
    life: LifeId,
    commands: mpsc::UnboundedSender<Command>,
    /// A quick connection's target (CONN-5): what it is resolved from again to reconnect, since
    /// no file holds it.
    quick: Option<QuickTarget>,
    /// Its connection log, for as long as the session exists.
    log: Lines,
    /// A container or pod session's container (SSH-94, SSH-104): applied again to its host's
    /// connection to reconnect.
    container: Option<InContainer>,
    /// Its connection asks before it joins an input group (`ResolvedConnection::guarded`), as
    /// last resolved.
    guarded: bool,
    /// What a snippet's `${server.…}` takes for it (SSH-73), from the connection it last opened
    /// with.
    values: spelaionssh_config::ServerValues,
    /// The host keys behind `summary.host_key_offers`, as the transport proved them: what
    /// [`Core::add_host_key`] adds, so the page never names a key.
    proven: Vec<spelaion_transport::ProvenHostKey>,
}

/// A server's session connected, or its last one closed: what its with-session forwards do
/// (SSH-174).
enum WithSession {
    Connected(ConnectionKey, LifeId),
    LastClosed(ConnectionKey),
}

/// The server a session is a shell of: an SSH session of a saved connection. A quick
/// connection, a Telnet device, a container's or a local session starts no server's forwards.
fn server_session(summary: &SessionSummary) -> Option<ConnectionKey> {
    match summary.kind {
        SessionKind::Ssh => summary.connection.clone(),
        SessionKind::Telnet
        | SessionKind::Local
        | SessionKind::ContainerShell
        | SessionKind::ContainerLogs => None,
    }
}

/// The command "Install on a server" runs (SSH-136): fixed, the key read from its standard
/// input. Owner-only permissions for what it makes (`umask 077`); a file whose last line has no
/// end gets one first, so the key is never joined to another line; the key is added once.
const INSTALL_PUBLIC_KEY: &str = "umask 077; mkdir -p \"$HOME/.ssh\" && f=\"$HOME/.ssh/authorized_keys\" && \
     touch \"$f\" && IFS= read -r line && \
     if grep -qxF -- \"$line\" \"$f\"; then echo present; else \
     if [ -s \"$f\" ] && [ -n \"$(tail -c 1 \"$f\")\" ]; then echo >> \"$f\"; fi && \
     printf '%s\\n' \"$line\" >> \"$f\" && echo added; fi";

impl Core {
    /// A core that resolves connections with `config` and checks every server's key against
    /// `known_hosts` (ADR-007).
    pub fn new(config: Config, known_hosts: KnownHosts) -> Self {
        Self::with_keychain(config, known_hosts, Arc::new(SystemKeychain))
    }

    /// [`Core::new`], with the secrets of `keychain` instead of the system's.
    pub fn with_keychain(
        config: Config,
        known_hosts: KnownHosts,
        keychain: Arc<dyn Keychain>,
    ) -> Self {
        Self::with_secrets(
            config,
            known_hosts,
            keychain,
            Arc::new(SystemPrograms::default()),
        )
    }

    /// [`Core::new`], with the secrets of `keychain` and the password programs (`op://`,
    /// `cmd:`) of `programs` instead of the system's.
    pub fn with_secrets(
        config: Config,
        known_hosts: KnownHosts,
        keychain: Arc<dyn Keychain>,
        programs: Arc<dyn Programs>,
    ) -> Self {
        let starts = Starts::default();
        Self {
            shared: Arc::new(Shared {
                config: RwLock::new(config),
                keychain,
                programs,
                routes: Routes::new(known_hosts),
                transfers: crate::transfers::Transfers::new(),
                forwards: crate::forwards::Forwards::new(),
                session_forwards: crate::session_forwards::SessionForwards::default(),
                tools: crate::tools::Tools::new(),
                x_server: crate::x_server::XServer::new(starts.clone()),
                starts,
                edits: crate::edits::Edits::default(),
                runs: crate::runner::Runs::default(),
                next_session: AtomicU64::new(1),
                next_view: AtomicU64::new(1),
                typing: Arc::new(crate::pacing::Typing::new()),
                agent_idle_ms: AtomicU64::new(AGENT_IDLE_DEFAULT.as_millis() as u64),
                agents_work: std::sync::OnceLock::new(),
                agent_shells: crate::agent_shells::AgentShells::default(),
                approvals: crate::approval::Approvals::default(),
                agent_session: crate::agents::new_agent_session(),
                panes: crate::server_figures::panes::Panes::default(),
                container_shells: crate::container_shell::ContainerShells::default(),
                directory: Mutex::new(Directory::default()),
            }),
        }
    }

    /// Agents' shells of their own (ADR-028), apart from the person's sessions.
    pub(crate) fn agent_shells(&self) -> &crate::agent_shells::AgentShells {
        &self.shared.agent_shells
    }

    /// From now on agents' calls and shells are told to the app in the personal folder
    /// `personal`, and none starts while it installs an update (SSH-428): for a process that an
    /// installer closes.
    pub fn tell_agents_work(&self, personal: &std::path::Path) {
        let _ = self
            .shared
            .agents_work
            .set(crate::agents_work::AgentsWork::new(personal));
    }

    /// Something of an agent starts: it is under way until what this gives is dropped. `None`
    /// when no update would cut it.
    pub(crate) async fn agent_starts(
        &self,
    ) -> Result<Option<crate::agents_work::AtWork>, crate::agents::AgentError> {
        match self.shared.agents_work.get() {
            None => Ok(None),
            Some(work) => work
                .start()
                .await
                .map(Some)
                .map_err(|_| crate::agents::AgentError::UpdateInstalling),
        }
    }

    /// What the audit calls this run of the MCP server.
    pub(crate) fn agent_session(&self) -> &str {
        &self.shared.agent_session
    }

    /// The calls waiting for the person's approval (ADR-034).
    pub(crate) fn approvals(&self) -> &crate::approval::Approvals {
        &self.shared.approvals
    }

    /// Runs `read` with the files as last loaded; the lock is never held across an `.await`.
    pub(crate) fn with_config<R>(&self, read: impl FnOnce(&Config) -> R) -> R {
        let config = self.shared.config();
        read(&config)
    }

    /// The person's own folder.
    pub(crate) fn personal(&self) -> PathBuf {
        self.with_config(|config| config.personal_folder().to_path_buf())
    }

    /// Where a server's own saved password is.
    pub(crate) fn keychain(&self) -> &dyn Keychain {
        &*self.shared.keychain
    }

    /// The connections agents may see, with what each allows (`ssh/agents.toml`).
    pub(crate) fn agent_access_list(
        &self,
    ) -> Vec<(ConnectionKey, spelaionssh_config::AgentAccess)> {
        self.with_config(Config::agent_connections)
    }

    /// Exports the personal servers `ids` (every one when empty), with their folder files,
    /// profiles and keychain values, sealed with `passphrase` (ADR-023).
    pub fn export_personal(
        &self,
        ids: &[spelaionssh_config::ConnectionId],
        passphrase: &spelaion_transport::Secret,
        confirm: &spelaion_transport::Secret,
    ) -> Result<(Vec<u8>, crate::transfer::ExportSummary), crate::transfer::TransferError> {
        let config = self.shared.config();
        crate::transfer::export(
            &config,
            &*self.shared.keychain,
            ids,
            passphrase,
            confirm,
            crate::transfer::Cost::EXPORT,
        )
    }

    /// What importing `file` would do, without writing anything.
    pub fn preview_import(
        &self,
        file: &[u8],
        passphrase: &spelaion_transport::Secret,
    ) -> Result<Vec<crate::transfer::PreviewItem>, crate::transfer::TransferError> {
        let personal = self.shared.config().personal_folder().to_path_buf();
        crate::transfer::preview(file, passphrase, &personal, &*self.shared.keychain)
    }

    /// Imports `file` into the personal folder and the keychain; reload the configuration
    /// afterwards.
    pub fn import_personal(
        &self,
        file: &[u8],
        passphrase: &spelaion_transport::Secret,
        replace: &[(spelaionssh_config::ItemKind, String)],
    ) -> Result<Vec<crate::transfer::ImportedItem>, crate::transfer::TransferError> {
        let personal = self.shared.config().personal_folder().to_path_buf();
        crate::transfer::import(file, passphrase, &personal, &*self.shared.keychain, replace)
    }

    /// What `key` needs that this person has not given (TEAM-8): its `${user.*}` variables
    /// with no value and its named secrets not in the keychain, to ask together, once. A team
    /// folder's connection that is not trusted, or changed, is refused first.
    pub fn missing_values(
        &self,
        key: &ConnectionKey,
    ) -> Result<crate::onboarding::MissingValues, ResolveError> {
        let config = self.shared.config();
        crate::onboarding::missing_values(&config, key, &*self.shared.keychain)
    }

    /// Saves what the person typed for `key`'s missing values; only values `key` misses now
    /// are taken, or nothing is saved. Reload the configuration afterwards.
    pub fn give_values(
        &self,
        key: &ConnectionKey,
        given: crate::onboarding::GivenValues,
    ) -> Result<(), crate::onboarding::OnboardingError> {
        let config = self.shared.config();
        crate::onboarding::give_values(&config, key, &*self.shared.keychain, given)
    }

    /// The `${user.*}` variables cluster `key` misses (SSH-199), or why it cannot be asked.
    pub fn cluster_missing_values(
        &self,
        key: &spelaionssh_config::ClusterKey,
    ) -> Result<Vec<String>, spelaionssh_config::ClusterError> {
        let config = self.shared.config();
        crate::onboarding::cluster_missing_values(&config, key)
    }

    /// Saves what the person typed for cluster `key`'s missing variables; only variables `key`
    /// misses now are taken, or nothing is saved. Reload the configuration afterwards.
    pub fn give_cluster_values(
        &self,
        key: &spelaionssh_config::ClusterKey,
        variables: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), crate::onboarding::OnboardingError> {
        let config = self.shared.config();
        crate::onboarding::give_cluster_values(&config, key, variables)
    }

    /// Every named secret this person's connections use, with whether the keychain holds it.
    pub fn named_secrets(&self) -> Vec<crate::onboarding::StoredSecret> {
        let config = self.shared.config();
        crate::onboarding::named_secrets(&config, &*self.shared.keychain)
    }

    /// Changes a named secret, for every connection that names it.
    pub fn set_named_secret(
        &self,
        entry: &str,
        secret: &spelaion_transport::Secret,
    ) -> Result<(), crate::onboarding::OnboardingError> {
        let config = self.shared.config();
        crate::onboarding::set_named_secret(&config, &*self.shared.keychain, entry, secret)
    }

    /// Removes a variable's value from `user.toml`. Reload the configuration afterwards.
    pub fn forget_variable(&self, name: &str) -> Result<(), crate::onboarding::OnboardingError> {
        let config = self.shared.config();
        crate::onboarding::forget_variable(&config, name)
    }

    /// Removes a named secret from the keychain.
    pub fn forget_named_secret(
        &self,
        entry: &str,
    ) -> Result<(), crate::onboarding::OnboardingError> {
        let config = self.shared.config();
        crate::onboarding::forget_named_secret(&config, &*self.shared.keychain, entry)
    }

    /// Every later change, in order. Subscribe, then ask [`Core::sessions`], then follow
    /// these: a change may then be both in the list and in an event, never in neither.
    pub fn subscribe(&self) -> Subscription<CoreEvent> {
        let (sender, events) = mpsc::unbounded_channel();
        self.shared.directory().subscribers.push(sender);
        Subscription { events }
    }

    /// Every session that exists, in the order they were opened, with its state now.
    pub fn sessions(&self) -> Vec<SessionSummary> {
        self.shared
            .directory()
            .sessions
            .values()
            .map(|entry| entry.summary.clone())
            .collect()
    }

    /// What would end if the app closed now: the live sessions, by the life each is in, the
    /// transfers and runs with work left, the forwards, the files open for editing, the short
    /// changes and the X server the app started.
    pub fn under_way(&self) -> Vec<Work> {
        let live = self.shared.directory().live();
        self.shared.under_way(live)
    }

    /// `change` starts: it is under way until what this gives is dropped (SSH-429).
    pub(crate) fn changes(
        &self,
        change: Change,
    ) -> Result<crate::under_way::Going, crate::under_way::UpdateInstalling> {
        self.shared.starts.start(|id| Work::Change(change, id))
    }

    /// An update is about to close the app (SSH-423, SSH-424): from now until what this gives is
    /// dropped, nothing of [`Core::under_way`] starts. A session that opens or connects again
    /// fails at once ([`FailureKind::UpdateInstalling`]) and reaches nothing, and the rest says
    /// [`UpdateInstalling`](crate::under_way::UpdateInstalling) its own way. What is under way
    /// goes on. Held by one at a time.
    ///
    /// [`FailureKind::UpdateInstalling`]: crate::FailureKind::UpdateInstalling
    pub fn hold_new_work(&self) -> HeldWork {
        // Held first and looked at then, so that nothing starts unseen in between.
        self.shared.hold(true);
        let live = {
            let mut directory = self.shared.directory();
            directory.held_after = Some(LifeId(directory.last_life));
            directory.live()
        };
        HeldWork {
            shared: Arc::clone(&self.shared),
            under_way: self.shared.under_way(live),
        }
    }

    /// Resolves the connection and starts a session at `size`. It returns as soon as the
    /// session exists: connecting goes on behind, announced as events, and failing to
    /// connect is the session's state [`crate::SessionState::Failed`], not an error here.
    /// `interaction` is whoever opened it: its prompts appear there.
    pub async fn open(
        &self,
        key: &ConnectionKey,
        size: TerminalSize,
        interaction: Arc<dyn Interaction>,
    ) -> Result<SessionId, ResolveError> {
        let resolved = {
            let config = self
                .shared
                .config
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match config.resolve(key) {
                Ok(connection) => Ok(connection),
                // One of the person's local shells (SSH-108): opened as one, never as a server.
                Err(ResolveError::LocalShell { .. }) => Err(config.resolve_local(key)?),
                Err(error) => return Err(error),
            }
        };
        match resolved {
            Ok(connection) => {
                Ok(self.start(connection, Some(key.clone()), None, None, size, interaction))
            }
            Err(shell) => self
                .start_shell(shell, size)
                .map_err(|missing| ResolveError::Invalid {
                    key: key.clone(),
                    problem: match missing {
                        crate::tools::ProgramMissing::NoFile { program } => {
                            spelaionssh_config::InvalidConnection::ProgramNotAFile { program }
                        }
                        crate::tools::ProgramMissing::NotOnPath { program } => {
                            spelaionssh_config::InvalidConnection::ProgramNotOnPath { program }
                        }
                    },
                }),
        }
    }

    /// Opens a session in a container of `key`'s host (SSH-94, CONT-2, CONT-3): its shell or its
    /// followed logs, on an exec channel with a PTY of the host's connection, so nothing logs
    /// in again when one is open. The name is checked before anything is sent (ADR-022). The
    /// session has the usual lifecycle and views; its state says when the container ended.
    pub fn open_container(
        &self,
        key: &ConnectionKey,
        target: crate::containers::ContainerTarget,
        size: TerminalSize,
        interaction: Arc<dyn Interaction>,
    ) -> Result<SessionId, crate::containers::ContainerError> {
        use crate::containers::ContainerError;
        let connection = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve(key)
            .map_err(ContainerError::Unresolved)?;
        // The name, checked before anything else.
        target.command(ShellMark::new())?;
        let target = InContainer::Engine(target);
        let connection =
            in_container(connection, &target, ShellMark::new()).map_err(|error| match error {
                crate::containers::InContainerError::NotSsh => ContainerError::NotSsh,
                crate::containers::InContainerError::Container(error) => error,
                crate::containers::InContainerError::Kube(error) => {
                    ContainerError::Kube(Box::new(error))
                }
            })?;
        Ok(self.start(
            connection,
            Some(key.clone()),
            None,
            Some(target),
            size,
            interaction,
        ))
    }

    /// A cluster entry ready to use (SSH-102): its team folder trusted and the entry as it was
    /// then, this person's variables replaced and every name checked. What runs `kubectl` for
    /// it is [`crate::kube::Kubectl::for_cluster`].
    pub fn resolve_cluster(
        &self,
        key: &spelaionssh_config::ClusterKey,
    ) -> Result<spelaionssh_config::ResolvedCluster, spelaionssh_config::ClusterError> {
        self.shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve_cluster(key)
    }

    /// Opens a session in a pod's container through the `kubectl` of `key`'s host (SSH-104,
    /// CONT-10): its shell or its followed logs, on an exec channel with a PTY of the host's
    /// connection, as a container's are, through the host's whole route. The host's kubeconfig
    /// and account decide what is allowed: a refusal is `kubectl`'s message in the session,
    /// which then ends. Every name is checked before anything is sent (ADR-022). Its state says
    /// when the pod no longer runs.
    pub fn open_pod_on_host(
        &self,
        key: &ConnectionKey,
        target: crate::kube::PodTarget,
        size: TerminalSize,
        interaction: Arc<dyn Interaction>,
    ) -> Result<SessionId, crate::kube::KubeError> {
        use crate::kube::KubeError;
        target.host_command(ShellMark::new())?;
        let connection = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve(key)
            .map_err(KubeError::Unresolved)?;
        let target = InContainer::Pod(target);
        let connection =
            in_container(connection, &target, ShellMark::new()).map_err(|error| match error {
                crate::containers::InContainerError::NotSsh => KubeError::NotSsh,
                crate::containers::InContainerError::Kube(error) => error,
                crate::containers::InContainerError::Container(error) => {
                    KubeError::Container(Box::new(error))
                }
            })?;
        Ok(self.start(
            connection,
            Some(key.clone()),
            None,
            Some(target),
            size,
            interaction,
        ))
    }

    /// Opens a session in each of `targets` through the `kubectl` of `key`'s host, and puts them
    /// all in one new input group (SSH-100, CONT-8, ADR-009): a workload's pods, so that what is
    /// typed in one reaches every one. The sessions are returned in the order of `targets`. A
    /// production host joins only with [`Joining::PersonAgreed`], once the window asked. When
    /// one does not open or the group refuses them, none is left open. A pod that ends later
    /// says so in its session and is not replaced.
    pub fn open_pods_grouped(
        &self,
        key: &ConnectionKey,
        targets: Vec<crate::kube::PodTarget>,
        size: TerminalSize,
        joining: Joining,
        interaction: Arc<dyn Interaction>,
    ) -> Result<(GroupId, Vec<SessionId>), crate::kube::OpenAllError> {
        use crate::kube::OpenAllError;
        if targets.is_empty() {
            return Err(OpenAllError::NoPods);
        }
        // Every name is checked, and a production host asked about, before any session opens.
        for target in &targets {
            target.host_command(ShellMark::new())?;
        }
        let connection = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve(key)
            .map_err(crate::kube::KubeError::Unresolved)?;
        match joining {
            Joining::PersonAgreed => {}
            Joining::NotAsked => {
                if connection.guarded() {
                    return Err(OpenAllError::Group(GroupError::MustAsk {
                        name: connection.name.clone(),
                    }));
                }
            }
        }
        self.grouped(targets, joining, |target| {
            self.open_pod_on_host(key, target, size, interaction.clone())
        })
    }

    /// Opens a session in a pod's container through this machine's `kubectl` (SSH-101, CONT-8):
    /// its shell or its followed logs, as a local session behind a pseudo-terminal, `kubectl`
    /// run from its list of arguments with the settings' kubeconfig. Every name is checked
    /// before it runs. When `kubectl` ends, the session ends with it; reconnecting runs it again.
    pub fn open_local_pod(
        &self,
        kubectl: &crate::kube::Kubectl,
        target: crate::kube::PodTarget,
        size: TerminalSize,
    ) -> Result<SessionId, crate::kube::KubeError> {
        let program = kubectl.local_program(&target)?;
        self.open_local(program, size)
            .map_err(|missing| crate::kube::KubeError::NotInstalled {
                why: crate::kube::KubectlMissing::Missing(missing),
            })
    }

    /// Opens a session in each of `targets` through this machine's `kubectl`, all in one new
    /// input group (SSH-101): a workload's pods, as [`Core::open_pods_grouped`] does through a
    /// host's. A local session has no environment type, so nothing asks first.
    pub fn open_local_pods_grouped(
        &self,
        kubectl: &crate::kube::Kubectl,
        targets: Vec<crate::kube::PodTarget>,
        size: TerminalSize,
    ) -> Result<(GroupId, Vec<SessionId>), crate::kube::OpenAllError> {
        use crate::kube::OpenAllError;
        if targets.is_empty() {
            return Err(OpenAllError::NoPods);
        }
        // Every name is checked, and the program found, before any session opens.
        for target in &targets {
            kubectl.local_program(target)?;
        }
        self.grouped(targets, Joining::NotAsked, |target| {
            self.open_local_pod(kubectl, target, size)
        })
    }

    /// Opens each of `targets` with `open` and joins them into one new group; when one does not
    /// open or does not join, every session it opened is closed.
    fn grouped(
        &self,
        targets: Vec<crate::kube::PodTarget>,
        joining: Joining,
        open: impl Fn(crate::kube::PodTarget) -> Result<SessionId, crate::kube::KubeError>,
    ) -> Result<(GroupId, Vec<SessionId>), crate::kube::OpenAllError> {
        use crate::kube::OpenAllError;
        let mut sessions = Vec::with_capacity(targets.len());
        let mut group = None;
        for target in targets {
            let opened = open(target)
                .map_err(OpenAllError::from)
                .and_then(|session| {
                    sessions.push(session);
                    self.join(group, session, joining)
                        .map_err(OpenAllError::from)
                });
            match opened {
                Ok(joined) => group = Some(joined),
                Err(error) => {
                    for session in sessions {
                        self.close(session);
                    }
                    return Err(error);
                }
            }
        }
        let group = group.ok_or(OpenAllError::NoPods)?;
        Ok((group, sessions))
    }

    /// Opens a session of a program on this machine, behind a pseudo-terminal (SSH-92, ADR-015):
    /// the same lifecycle, views, copy of the screen and backpressure as a server's. The
    /// program is found here first (on Windows by its full `.exe`, with `PATHEXT`), and refused
    /// with why when it is not on this machine; it runs from its list of arguments, never a
    /// shell line. Reconnecting starts it again. Only the person opens one.
    pub fn open_local(
        &self,
        program: crate::local::LocalProgram,
        size: TerminalSize,
    ) -> Result<SessionId, crate::tools::ProgramMissing> {
        let path = crate::tools::find_program(&program.program)?;
        Ok(self.spawn_local(LocalStart {
            name: program.name,
            // A container's name, from its engine: checked before it goes into a line.
            name_from: spelaionssh_config::ValuesFrom::Elsewhere,
            key: None,
            guarded: false,
            program: path,
            args: program.args,
            env: program.env,
            container: program.container,
            directory: None,
            size,
        }))
    }

    /// Opens a shell of this computer in a local shell tab (WORK-8, SSH-108): the settings'
    /// `[local_shell]`, else this computer's own ([`crate::local::default_shell`]), in the
    /// person's home folder. It is a local session like any other: views, panes, input groups;
    /// no files, forwards or agent access. Reconnecting starts it again. Only the person opens
    /// one. The error says why it did not start (its program is not on this machine).
    pub fn open_local_shell(
        &self,
        size: TerminalSize,
    ) -> Result<SessionId, crate::tools::ProgramMissing> {
        let shell = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve_default_shell();
        self.start_shell(shell, size)
    }

    /// Starts a resolved local shell: its program found here first, refused with why.
    fn start_shell(
        &self,
        shell: spelaionssh_config::ResolvedLocal,
        size: TerminalSize,
    ) -> Result<SessionId, crate::tools::ProgramMissing> {
        let (program, args) = match shell.program {
            Some(program) => (program, shell.args),
            None => crate::local::default_shell(),
        };
        let path = crate::tools::find_program(&program)?;
        let (name, name_from) = if shell.name.is_empty() {
            (
                path.file_stem().map_or_else(
                    || program.clone(),
                    |stem| stem.to_string_lossy().into_owned(),
                ),
                spelaionssh_config::ValuesFrom::Person,
            )
        } else {
            (
                shell.name,
                crate::snippets::shell_name_from(shell.key.as_ref()),
            )
        };
        Ok(self.spawn_local(LocalStart {
            name,
            name_from,
            key: shell.key,
            guarded: shell
                .environment
                .as_ref()
                .is_some_and(|environment| environment.guarded),
            program: path,
            args,
            env: crate::local::shell_environment(&shell.terminal.term_type),
            container: None,
            directory: crate::local::home(),
            size,
        }))
    }

    /// Announces a local session and starts its task.
    fn spawn_local(&self, start: LocalStart) -> SessionId {
        let LocalStart {
            name,
            name_from,
            key,
            guarded,
            program,
            args,
            env,
            container,
            directory: start_in,
            size,
        } = start;
        let session = SessionId(self.shared.next_session.fetch_add(1, Ordering::Relaxed));
        let (commands, receiver) = mpsc::unbounded_channel();
        let log: Lines = Arc::default();
        let values =
            crate::snippets::local_values(&self.shared.config(), &name, name_from, key.as_ref());
        let state = crate::session::SessionState::Connecting {
            stage: crate::session::ConnectStage::Opening,
        };
        let summary = SessionSummary {
            session,
            kind: SessionKind::Local,
            connection: key,
            name,
            state: state.clone(),
            connection_number: None,
            legacy_algorithms: Vec::new(),
            notices: Vec::new(),
            key_exchanges: Vec::new(),
            host_key_offers: Vec::new(),
            server_figures: None,
        };
        {
            let mut directory = self.shared.directory();
            directory.announce(CoreEvent::SessionOpened {
                session,
                kind: SessionKind::Local,
                connection: summary.connection.clone(),
                name: summary.name.clone(),
                state,
            });
            let life = directory.new_life();
            directory.sessions.insert(
                session,
                Entry {
                    summary,
                    life,
                    commands,
                    quick: None,
                    log: log.clone(),
                    container: None,
                    guarded,
                    values,
                    proven: Vec::new(),
                },
            );
        }
        tokio::spawn(actor::run_local(actor::StartLocal {
            session,
            program,
            args,
            env,
            container,
            directory: start_in,
            routes: self.shared.routes.clone(),
            size,
            recent_output_bytes: RECENT_OUTPUT_DEFAULT_BYTES,
            commands: receiver,
            log,
            core: Arc::downgrade(&self.shared),
            typing: self.shared.typing.clone(),
        }));
        session
    }

    /// Opens a quick connection (CONN-5): `target` with every default, no file saved. It is
    /// reconnected from the same target; no key of it names a saved connection.
    pub fn open_quick(
        &self,
        target: &QuickTarget,
        size: TerminalSize,
        interaction: Arc<dyn Interaction>,
    ) -> SessionId {
        let connection = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve_quick(target);
        self.start(
            connection,
            None,
            Some(target.clone()),
            None,
            size,
            interaction,
        )
    }

    /// Starts the session of a resolved connection; `key` is its saved connection, if any.
    fn start(
        &self,
        connection: ResolvedConnection,
        key: Option<ConnectionKey>,
        quick: Option<QuickTarget>,
        container: Option<InContainer>,
        size: TerminalSize,
        interaction: Arc<dyn Interaction>,
    ) -> SessionId {
        use crate::containers::ContainerSession;
        let kind = match (
            &connection.endpoint,
            container.as_ref().map(InContainer::session),
        ) {
            (_, Some(ContainerSession::Shell)) => SessionKind::ContainerShell,
            (_, Some(ContainerSession::Logs)) => SessionKind::ContainerLogs,
            (ResolvedEndpoint::Ssh { .. }, None) => SessionKind::Ssh,
            (ResolvedEndpoint::Telnet { .. }, None) => SessionKind::Telnet,
        };
        let session = SessionId(self.shared.next_session.fetch_add(1, Ordering::Relaxed));
        let (commands, receiver) = mpsc::unbounded_channel();
        let log: Lines = Arc::default();
        let state = actor::first_state(&connection);
        let guarded = connection.guarded();
        let values =
            crate::snippets::server_values(&self.shared.config(), &connection, container.is_some());
        let summary = SessionSummary {
            session,
            kind,
            connection: key,
            name: connection.name.clone(),
            state: state.clone(),
            connection_number: None,
            legacy_algorithms: Vec::new(),
            notices: Vec::new(),
            key_exchanges: Vec::new(),
            host_key_offers: Vec::new(),
            server_figures: None,
        };
        {
            let mut directory = self.shared.directory();
            directory.announce(CoreEvent::SessionOpened {
                session,
                kind: summary.kind,
                connection: summary.connection.clone(),
                name: summary.name.clone(),
                state,
            });
            let life = directory.new_life();
            directory.sessions.insert(
                session,
                Entry {
                    summary,
                    life,
                    commands,
                    quick,
                    log: log.clone(),
                    container: container.clone(),
                    guarded,
                    values,
                    proven: Vec::new(),
                },
            );
        }
        tokio::spawn(actor::run(Start {
            session,
            connection,
            routes: self.shared.routes.clone(),
            personal: self.personal(),
            keychain: self.shared.keychain.clone(),
            programs: self.shared.programs.clone(),
            interaction,
            size,
            recent_output_bytes: RECENT_OUTPUT_DEFAULT_BYTES,
            commands: receiver,
            log,
            core: Arc::downgrade(&self.shared),
            typing: self.shared.typing.clone(),
            container,
        }));
        session
    }

    /// Tests the connection `key` (ROUTE-5): each part of its route reached in order on a
    /// connection of its own, once what runs before connecting ended well, its secrets read as a
    /// session reads them, its questions asked through `interaction`. No session is opened and
    /// nothing typed is remembered. A failure to connect is a step of the result, not an error here.
    pub async fn check_connection(
        &self,
        key: &ConnectionKey,
        interaction: Arc<dyn Interaction>,
    ) -> Result<ConnectionCheck, CheckError> {
        let connection = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve(key)
            .map_err(CheckError::Resolve)?;
        let (owned, personal, keychain, programs) = (
            connection.clone(),
            self.personal(),
            self.shared.keychain.clone(),
            self.shared.programs.clone(),
        );
        let read = tokio::task::spawn_blocking(move || {
            read_secrets_with(
                &owned,
                &personal,
                keychain.as_ref(),
                &|name| std::env::var(name).ok(),
                programs.as_ref(),
            )
        })
        .await
        .map_err(|_| CheckError::SecretsStopped)?
        .map_err(CheckError::Secrets)?;
        let subject = check::of_connection(&connection, read.secrets);
        Ok(self.run_check(subject, interaction).await)
    }

    /// Tests the personal network profile `name` alone: its proxy and its hops in order, the
    /// last hop logged in to, as [`Core::check_connection`] does for a server.
    pub async fn check_profile(
        &self,
        name: &str,
        interaction: Arc<dyn Interaction>,
    ) -> Result<ConnectionCheck, CheckError> {
        let (route, network) = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve_personal_profile(name)
            .map_err(CheckError::Profile)?;
        let (owned, personal, keychain, programs) = (
            route.clone(),
            self.personal(),
            self.shared.keychain.clone(),
            self.shared.programs.clone(),
        );
        let read = tokio::task::spawn_blocking(move || {
            read_route_secrets_with(
                &owned,
                &personal,
                keychain.as_ref(),
                &|name| std::env::var(name).ok(),
                programs.as_ref(),
            )
        })
        .await
        .map_err(|_| CheckError::SecretsStopped)?
        .map_err(|error| CheckError::Secrets(error.without_output()))?;
        let subject = check::of_profile(&route, network, read.secrets);
        Ok(self.run_check(subject, interaction).await)
    }

    async fn run_check(
        &self,
        subject: check::Subject,
        interaction: Arc<dyn Interaction>,
    ) -> ConnectionCheck {
        let routes = &self.shared.routes;
        let person = check::Person {
            folder: &self.personal(),
            programs: routes.profile_programs(),
            interaction,
        };
        check::run(subject, routes.known_hosts(), person).await
    }

    /// Every `known_hosts` the core checks servers against, line by line (SSH-132): the app's
    /// own, the person's, each trusted team folder's.
    pub fn known_hosts(&self) -> KnownHostsListing {
        self.shared.routes.known_hosts().listing()
    }

    /// Removes line `line` of the app's own `known_hosts`, only if it still says `text`: how a
    /// server whose key really changed is reached again, and the next connection asks for its
    /// key as a first-time one. Only the app's own file is written; nothing connects.
    pub fn forget_host_key(&self, line: usize, text: &str) -> Result<(), KnownHostsError> {
        self.shared.routes.known_hosts().forget_line(line, text)
    }

    /// Trusts the host certificates `key` signs for `hosts`, in the app's own `known_hosts`.
    pub fn trust_host_authority(&self, hosts: &str, key: &str) -> Result<(), KnownHostsError> {
        self.shared.routes.known_hosts().trust_authority(hosts, key)
    }

    /// Adds the post-quantum host key that hop `hop` (counted from 1) of session `session`'s
    /// route proved and the session offers (ADR-029), beside the host's old line in the app's own
    /// `known_hosts`: from the next connection on, the host is asked for it alone. Only the
    /// person calls this: never an agent, whose connections offer none and are no session here.
    /// The offer goes from every session that has it.
    pub fn add_host_key(&self, session: SessionId, hop: u32) -> Result<(), KnownHostsError> {
        let key = self
            .shared
            .directory()
            .sessions
            .get(&session)
            .and_then(|entry| {
                entry
                    .proven
                    .iter()
                    .find(|key| crate::session::hop_number(key) == hop)
            })
            .cloned()
            .ok_or(KnownHostsError::NotOffered)?;
        key.add()?;
        let mut directory = self.shared.directory();
        let sessions: Vec<SessionId> = directory.sessions.keys().copied().collect();
        for session in sessions {
            let left = directory.sessions[&session]
                .proven
                .iter()
                .filter(|other| !other.same_key(&key))
                .cloned()
                .collect();
            directory.offer_host_keys(session, left);
        }
        Ok(())
    }

    /// The files as they are now, loaded again by the adapter (a connection was added or
    /// changed): later calls of [`Core::open`] resolve with them. Sessions already open keep
    /// the connection they resolved; nothing reconnects.
    pub fn reload(&self, config: Config) {
        *self
            .shared
            .config
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = config;
        self.shared
            .panes
            .settings_changed(|server| crate::server_figures::panes::shows(&self.shared, server));
    }

    /// `window` shows the panes of `sessions` now, and no others: none when it is minimised or
    /// gone. A server's figures are read only for a pane somebody can see (ADR-041).
    pub fn window_shows(&self, window: &str, sessions: impl IntoIterator<Item = SessionId>) {
        self.shared
            .panes
            .window_shows(window, sessions.into_iter().collect());
    }

    /// Connects a disconnected or failed session again, as the person asked: the same session
    /// and id, its views and its output kept (the new output follows the old in the same
    /// stream), its connection resolved again with the files as they are now. Nothing typed
    /// in its last life is sent again. `interaction` is whoever asked: its prompts appear
    /// there. A session that is connecting, connected or gone is left as it is; one whose
    /// connection no longer resolves stays as it is, with the error here.
    pub fn reconnect(
        &self,
        session: SessionId,
        interaction: Arc<dyn Interaction>,
    ) -> Result<(), ResolveError> {
        let found = self.shared.directory().sessions.get(&session).map(|entry| {
            (
                entry.summary.kind,
                entry.summary.connection.clone(),
                entry.quick.clone(),
                entry.container.clone(),
            )
        });
        // The directory's lock is let go before anything is sent: sending takes it again.
        let (key, quick, container) = match found {
            // A local session starts its program again (SSH-92).
            Some((SessionKind::Local, _, _, _)) => {
                self.shared.send(session, Command::Restart);
                return Ok(());
            }
            Some((
                SessionKind::Ssh
                | SessionKind::Telnet
                | SessionKind::ContainerShell
                | SessionKind::ContainerLogs,
                key,
                quick,
                container,
            )) => (key, quick, container),
            None => return Ok(()),
        };
        let config = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let connection = match (key, quick) {
            (Some(key), _) => config.resolve(&key)?,
            (None, Some(target)) => config.resolve_quick(&target),
            (None, None) => return Ok(()),
        };
        // A container session opens the same container again, on its host's connection.
        let connection = match &container {
            Some(target) => match in_container(connection, target, ShellMark::new()) {
                Ok(connection) => connection,
                Err(_) => return Ok(()),
            },
            None => connection,
        };
        let values = crate::snippets::server_values(&config, &connection, container.is_some());
        if let Some(entry) = self.shared.directory().sessions.get_mut(&session) {
            entry.guarded = connection.guarded();
            entry.values = values;
        }
        self.shared.send(
            session,
            Command::Reconnect(Box::new(Again {
                connection,
                interaction,
            })),
        );
        Ok(())
    }

    /// The keys page's keys (SSH-135, SSH-163): every key file a server names, with the files
    /// as last loaded, the ones the person added and the default ones; whether each is unlocked
    /// or in the keychain is `prompts`'.
    pub fn keys(&self, prompts: &crate::Prompts) -> Vec<crate::keys::KeyEntry> {
        let config = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        crate::keys::keys(&config, prompts)
    }

    /// Opens the files of `key`'s server (ADR-010, SSH-51): an SFTP channel on its route's
    /// connection, the one its sessions use, so nothing logs in again when one is open. Its
    /// `[files]` decide the rest (FILE-9): SCP forced, or SFTP with no fallback; another port,
    /// on a connection of their own through the same route, with the secrets it reads and the
    /// keys the person unlocked; the encoding names are shown and typed in. A
    /// server with no connection yet is connected to as a session would be, its secrets read
    /// and its questions asked through `interaction`. Every SFTP channel is a session the server
    /// counts (ADR-021).
    pub async fn open_files(
        &self,
        key: &ConnectionKey,
        interaction: Arc<dyn Interaction>,
    ) -> Result<crate::files::Files, crate::files::FilesError> {
        self.files(key, interaction, None).await
    }

    /// [`Core::open_files`] as another account of the server (FILE-8, SSH-59): its SFTP program
    /// started through `sudo` (`sudo -n`, or with the login user's password asked through
    /// `interaction` when `sudo` wants one), for the explorer and every transfer of these files.
    /// `user` is a plain account name; anything else is refused before the server is asked.
    pub async fn open_files_as(
        &self,
        key: &ConnectionKey,
        user: &str,
        interaction: Arc<dyn Interaction>,
    ) -> Result<crate::files::Files, crate::files::FilesError> {
        self.files(key, interaction, Some(user)).await
    }

    /// Opens the files of the container `name` of `key`'s host, run by its `engine` (CONT-5,
    /// SSH-97): the same explorer and queue, every operation one of the fixed scripts of files
    /// reached by commands, run by the container's `sh` through the host's engine on channels
    /// of the host's connection (the one its sessions and its containers' use, never the
    /// files' own port), held while the files are open. The host's login shell is probed
    /// first (ADR-022), and the container asked which programs its image lacks: with no `sh`
    /// or no `stat` nothing opens, saying why; with no other, what needs it is refused.
    /// `name` is checked before anything is sent.
    pub async fn open_container_files(
        &self,
        key: &ConnectionKey,
        engine: crate::containers::ContainerEngine,
        name: &str,
        interaction: Arc<dyn Interaction>,
    ) -> Result<crate::files::Files, crate::files::FilesError> {
        let inside = crate::files::Inside::new(engine, name)?;
        self.container_files(key, inside, interaction).await
    }

    /// Opens the files of a pod's container through the `kubectl` of `key`'s host (CONT-5 for
    /// pods, SSH-105): `target`'s context, namespace, pod and container (its default one when
    /// none is named), its session not used. The same explorer and queue as a container's,
    /// every operation one of the same fixed scripts run by the container's `sh` through
    /// `kubectl exec` on channels of the host's connection. The host's kubeconfig and account
    /// decide what is allowed, and what the image lacks turns off what needs it. Every name is
    /// checked before anything is sent (ADR-022).
    pub async fn open_pod_files(
        &self,
        key: &ConnectionKey,
        target: &crate::kube::PodTarget,
        interaction: Arc<dyn Interaction>,
    ) -> Result<crate::files::Files, crate::files::FilesError> {
        let inside = crate::files::Inside::pod(target)?;
        self.container_files(key, inside, interaction).await
    }

    /// [`Core::open_container_files`] once the container's name is checked.
    async fn container_files(
        &self,
        key: &ConnectionKey,
        inside: crate::files::Inside,
        interaction: Arc<dyn Interaction>,
    ) -> Result<crate::files::Files, crate::files::FilesError> {
        let (connection, route) = self.shell_connection_and_route(key).await?;
        crate::files::Files::open_in(
            self.shared.routes.clone(),
            connection,
            route,
            interaction,
            crate::routes::Asker::Person,
            self.person_before(),
            inside,
        )
        .await
        .map(|files| files.told_in(self.shared.starts.clone()))
    }

    /// Continues a paused transfer, or tries a failed one again, from what is already there
    /// (SSH-204). A failed transfer let go of its server's files, so they are opened again
    /// first, as the person's, through `interaction`: a server whose connection closed meanwhile
    /// asks what a new connection asks. Nothing else is done if they cannot be opened.
    pub async fn resume_transfer(
        &self,
        id: crate::transfers::TransferId,
        interaction: Arc<dyn Interaction>,
    ) -> Result<(), crate::files::FilesError> {
        let transfers = &self.shared.transfers;
        let Some((key, whose)) = transfers.to_reopen(id) else {
            transfers.resume(id);
            return Ok(());
        };
        let files = match whose {
            crate::files::Whose::Login => self.files(&key, interaction, None).await?,
            crate::files::Whose::As(user) => self.files(&key, interaction, Some(&user)).await?,
            crate::files::Whose::Container(inside) => {
                self.container_files(&key, inside, interaction).await?
            }
        };
        transfers.retry_on(id, Arc::new(files));
        Ok(())
    }

    async fn files(
        &self,
        key: &ConnectionKey,
        interaction: Arc<dyn Interaction>,
        as_user: Option<&str>,
    ) -> Result<crate::files::Files, crate::files::FilesError> {
        let (connection, route) = self.connection_and_route(key).await?;
        let before = self.person_before();
        crate::files::Files::open(
            self.shared.routes.clone(),
            connection,
            route,
            interaction,
            as_user,
            crate::routes::Asker::Person,
            before,
        )
        .await
        .map(|files| files.told_in(self.shared.starts.clone()))
    }

    /// `key` resolved, and its route with its secrets read: what opening a channel on its
    /// connection needs when it has none yet.
    pub(crate) async fn connection_and_route(
        &self,
        key: &ConnectionKey,
    ) -> Result<
        (
            spelaionssh_config::ResolvedConnection,
            spelaion_transport::RouteSpec,
        ),
        Unopened,
    > {
        self.route_of(key, true).await
    }

    /// [`connection_and_route`](Self::connection_and_route) for the server's shell, whatever
    /// its files' own port: where its containers are listed (SSH-93).
    pub(crate) async fn shell_connection_and_route(
        &self,
        key: &ConnectionKey,
    ) -> Result<
        (
            spelaionssh_config::ResolvedConnection,
            spelaion_transport::RouteSpec,
        ),
        Unopened,
    > {
        self.route_of(key, false).await
    }

    /// The servers' shared connections (ADR-021), for the modules that open channels on them.
    pub(crate) fn routes(&self) -> &crate::routes::Routes {
        &self.shared.routes
    }

    async fn route_of(
        &self,
        key: &ConnectionKey,
        files_port: bool,
    ) -> Result<
        (
            spelaionssh_config::ResolvedConnection,
            spelaion_transport::RouteSpec,
        ),
        Unopened,
    > {
        let mut connection = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve(key)
            .map_err(Unopened::Unresolved)?;
        // A port for files (`files.port`, FILE-9): the same route and credentials to another
        // port of the server, so a connection of the files' own, in the same route actor.
        if let (true, Some(port), spelaionssh_config::ResolvedEndpoint::Ssh { server }) =
            (files_port, connection.files.port, &mut connection.endpoint)
        {
            server.port = port;
        }
        let (owned, personal, keychain, programs) = (
            connection.clone(),
            self.personal(),
            self.shared.keychain.clone(),
            self.shared.programs.clone(),
        );
        let read = tokio::task::spawn_blocking(move || {
            read_secrets_with(
                &owned,
                &personal,
                keychain.as_ref(),
                &|name| std::env::var(name).ok(),
                programs.as_ref(),
            )
        })
        .await
        .map_err(|_| Unopened::Unreached(crate::Unreached::secrets_stopped()))?
        .map_err(|error| Unopened::Unreached(crate::Unreached::secrets(&error)))?;
        let crate::route::Plan::Connection { route } =
            crate::route::plan(&connection, read.secrets)
        else {
            return Err(Unopened::NotSsh);
        };
        Ok((connection, route))
    }

    /// "Install on a server" (AUTH-9, SSH-136): adds the public key `public_line` to the login
    /// account's `~/.ssh/authorized_keys` on `key`'s server, once, through a channel of its
    /// connection (asking as a session would when there is none). The directory and the file
    /// are made with owner-only permissions when missing; an existing file keeps its other
    /// lines and its permissions. The command is fixed and the key goes on its standard input:
    /// nothing of it is part of the command (ADR-022). Returns whether a line was added (false:
    /// it was there already). The window asks the person first; an agent never calls this.
    pub async fn install_public_key(
        &self,
        key: &ConnectionKey,
        public_line: &str,
        interaction: Arc<dyn Interaction>,
    ) -> Result<bool, crate::files::FilesError> {
        use crate::files::{Effect, FilesError, RemotePath, output_of};
        let line = spelaion_transport::canonical_public_line(public_line).map_err(|error| {
            FilesError::Failed {
                path: "authorized_keys".into(),
                message: error.to_string(),
            }
        })?;
        let _going = self.changes(Change::PublicKey)?;
        let (connection, route) = self.connection_and_route(key).await?;
        let unavailable = |error: spelaion_transport::TransportError| {
            FilesError::Unavailable(crate::Unreached::transport(&error))
        };
        // The command is a script in POSIX `sh`: it is sent only to a login shell that reads
        // it so (ADR-022), asked first with a fixed probe on a channel of its own.
        let probe = self
            .person_channel(&connection, route.clone(), interaction.clone())
            .await?;
        let mut channel = probe.channel;
        channel
            .exec_answered(crate::files::SHELL_PROBE)
            .await
            .map_err(unavailable)?;
        let (status, out, _) = output_of(&mut channel, Effect::ReadsShort).await?;
        drop(channel);
        drop(probe.lease);
        if !crate::files::reads_quotes_as_posix(status, &out) {
            return Err(FilesError::Failed {
                path: "~/.ssh/authorized_keys".into(),
                message: "the account's login shell does not read commands as a POSIX shell                           does, so the key was not installed"
                    .into(),
            });
        }
        let opened = self.person_channel(&connection, route, interaction).await?;
        let mut channel = opened.channel;
        let keys = RemotePath::from("~/.ssh/authorized_keys");
        let installs = Effect::Changes(&keys);
        channel
            .exec_answered(INSTALL_PUBLIC_KEY)
            .await
            .map_err(|error| installs.failed(&error))?;
        channel
            .write(
                format!(
                    "{line}
"
                )
                .as_bytes(),
            )
            .await
            .map_err(unavailable)?;
        channel.eof().await.map_err(unavailable)?;
        let (status, out, err) = output_of(&mut channel, installs).await?;
        drop(channel);
        drop(opened.lease);
        let said = String::from_utf8_lossy(&out);
        match (status, said.trim()) {
            (0, "added") => Ok(true),
            (0, "present") => Ok(false),
            _ => Err(FilesError::Failed {
                path: "~/.ssh/authorized_keys".into(),
                message: String::from_utf8_lossy(&err).trim().to_owned(),
            }),
        }
    }

    /// How long a connection an agent used stays open once idle (ADR-011): the next call within
    /// it does not log in again. Five minutes by default.
    pub fn set_agent_idle(&self, idle: std::time::Duration) {
        let ms = u64::try_from(idle.as_millis()).unwrap_or(u64::MAX);
        self.shared.agent_idle_ms.store(ms, Ordering::Relaxed);
    }

    /// A channel on `connection`'s server for something the person asked for, asking as a
    /// session would when there is no connection yet.
    pub(crate) async fn person_channel(
        &self,
        connection: &spelaionssh_config::ResolvedConnection,
        route: spelaion_transport::RouteSpec,
        interaction: Arc<dyn Interaction>,
    ) -> Result<crate::routes::Opened, NotOpened> {
        self.shared
            .routes
            .session(
                connection,
                route,
                crate::routes::Asker::Person,
                self.person_before(),
                interaction,
                crate::routes::Watch::default(),
            )
            .await
            .map_err(
                |unavailable| match crate::Unreached::unavailable(unavailable) {
                    Ok(unreached) => NotOpened::Unavailable(unreached),
                    Err(refused) => NotOpened::NoFreeSession(refused.message),
                },
            )
    }

    /// A session channel on `connection`'s server for an agent (ADR-011, ADR-021): its secrets
    /// read as for the person (from the keychain, `env:`, the person's own programs), and
    /// nothing asked: an unknown key or a password not kept is a refusal, and a server that
    /// takes no more sessions refuses at once, never opening a second connection.
    pub(crate) async fn agent_channel(
        &self,
        connection: &spelaionssh_config::ResolvedConnection,
    ) -> Result<(spelaion_transport::SessionChannel, crate::routes::Lease), String> {
        let (owned, personal, keychain, programs) = (
            connection.clone(),
            self.personal(),
            self.shared.keychain.clone(),
            self.shared.programs.clone(),
        );
        let read = tokio::task::spawn_blocking(move || {
            crate::saved_secrets::read_theirs(
                &owned,
                &personal,
                keychain.as_ref(),
                programs.as_ref(),
            )
        })
        .await
        .map_err(|_| "reading the route's passwords stopped".to_owned())?
        // `to_string`, never `for_person`: an agent's refusal, and the audit that records it,
        // never carry what a password program wrote to its error output.
        .map_err(|error| error.to_string())?;
        let crate::route::Plan::Connection { route } = crate::route::plan(connection, read.secrets)
        else {
            return Err("it is not an SSH server: agents run commands over SSH only".into());
        };
        let opened = self
            .shared
            .routes
            .session(
                connection,
                route,
                self.agent_asker(),
                crate::routes::BeforeRun::Never,
                Arc::new(spelaion_transport::NonInteractive),
                crate::routes::Watch::default(),
            )
            .await
            .map_err(|unavailable| match unavailable {
                crate::routes::Unavailable::Failed(error) => agent_says(&error),
                crate::routes::Unavailable::BeforeConnect(stopped) => stopped.described(),
                crate::routes::Unavailable::Closing => "the core is closing".to_owned(),
                crate::routes::Unavailable::Refused(refused) => format!(
                    "{}; the server takes no more sessions now, held by other calls or \
                     sessions: call again when one ends",
                    refused.message
                ),
            })?;
        Ok((opened.channel, opened.lease))
    }

    /// The external tools started (SSH-127, ADR-018), for every window.
    pub fn tools(&self) -> &crate::tools::Tools {
        &self.shared.tools
    }

    /// Opens `key`'s server in its tool `name` (ADR-018). Only the person calls this: never an
    /// agent, the MCP server or a reconnect.
    ///
    /// Refused before anything starts, saying why: the server does not resolve, names no such
    /// tool, the person's machine has no tool of that name (not set up) or not its program. A
    /// server behind hops or a proxy gets a forward on `127.0.0.1`, on a free port, through
    /// its route to the tool's port, listed with the other forwards; the route's questions go
    /// through `interaction`. Then the program starts, from its list of arguments.
    pub async fn start_tool(
        &self,
        key: &ConnectionKey,
        name: &str,
        interaction: Arc<dyn Interaction>,
    ) -> Result<crate::tools::ToolId, crate::tools::StartToolError> {
        use crate::tools::StartToolError;
        let connection = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve(key)
            .map_err(StartToolError::Resolve)?;
        let tool = connection
            .tools
            .iter()
            .find(|tool| tool.name == name)
            .cloned()
            .ok_or_else(|| StartToolError::NoTool {
                server: connection.name.clone(),
                name: name.to_owned(),
            })?;
        let definition = tool
            .definition
            .clone()
            .ok_or_else(|| StartToolError::NotSetUp {
                name: name.to_owned(),
            })?;
        let program =
            crate::tools::find_program(&definition.program).map_err(StartToolError::Program)?;
        let way = if connection.route.hops.is_empty() && connection.route.proxy.is_none() {
            crate::tools::Way::Direct
        } else {
            let port = tool.port.ok_or_else(|| StartToolError::NoPort {
                name: name.to_owned(),
            })?;
            let (owned, personal, keychain, programs) = (
                connection.clone(),
                self.personal(),
                self.shared.keychain.clone(),
                self.shared.programs.clone(),
            );
            let read = tokio::task::spawn_blocking(move || {
                read_secrets_with(
                    &owned,
                    &personal,
                    keychain.as_ref(),
                    &|name| std::env::var(name).ok(),
                    programs.as_ref(),
                )
            })
            .await
            .map_err(|_| StartToolError::SecretsStopped)?
            .map_err(StartToolError::Secrets)?;
            // The route's jump servers, and the server's port as the stream's target: the
            // server itself needs no SSH (ADR-018).
            let (spec, host) = match crate::route::plan(&connection, read.secrets) {
                crate::route::Plan::Connection { mut route } => {
                    let server = route.hops.pop().ok_or(StartToolError::NoHops)?;
                    // The server's own switch is not for its jump servers (ADR-019).
                    route.legacy_algorithms = false;
                    (route, server.host)
                }
                crate::route::Plan::Stream { route, target } => (route, target.host),
            };
            crate::tools::Way::Route {
                spec: Box::new(spec),
                target: spelaion_transport::Target { host, port },
                known_hosts: crate::route::known_hosts_for(
                    self.shared.routes.known_hosts(),
                    &connection,
                ),
            }
        };
        Ok(crate::tools::start(
            &self.shared.tools,
            &self.shared.forwards,
            crate::tools::Launch {
                key: key.clone(),
                connection,
                tool,
                definition,
                program,
                way,
                interaction,
                personal: self.shared.personal_folder(),
                profile_programs: self.shared.routes.profile_programs().clone(),
            },
        ))
    }

    /// The port forwards (SSH-67), for every window.
    pub fn forwards(&self) -> &crate::forwards::Forwards {
        &self.shared.forwards
    }

    /// Starts `forward` on `key`'s server (FWD-1 to FWD-3, SSH-67): on the connection its
    /// sessions use, or one held open for it with no terminal, connecting as a session would
    /// (asking through `interaction`) when there is none. Returns the forward at once; it is
    /// `Opening`, then `Listening` or `Failed`. Refused before anything starts when the
    /// connection does not resolve or is not SSH.
    pub async fn open_forward(
        &self,
        key: &ConnectionKey,
        forward: crate::forwards::Forward,
        interaction: Arc<dyn Interaction>,
    ) -> Result<crate::forwards::ForwardId, crate::forwards::OpenForwardError> {
        self.start_forward(key, forward, StartedBy::Itself, interaction)
            .await
    }

    /// [`Core::open_forward`], for what started it.
    async fn start_forward(
        &self,
        key: &ConnectionKey,
        forward: crate::forwards::Forward,
        by: StartedBy,
        interaction: Arc<dyn Interaction>,
    ) -> Result<crate::forwards::ForwardId, crate::forwards::OpenForwardError> {
        use crate::forwards::OpenForwardError;
        if matches!(forward, crate::forwards::Forward::Kubernetes { .. }) {
            // Before any secret is read or any connection made.
            return Err(OpenForwardError::Kubernetes);
        }
        let connection = self
            .shared
            .config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resolve(key)
            .map_err(OpenForwardError::Resolve)?;
        let (owned, personal, keychain, programs) = (
            connection.clone(),
            self.personal(),
            self.shared.keychain.clone(),
            self.shared.programs.clone(),
        );
        let read = tokio::task::spawn_blocking(move || {
            read_secrets_with(
                &owned,
                &personal,
                keychain.as_ref(),
                &|name| std::env::var(name).ok(),
                programs.as_ref(),
            )
        })
        .await
        .map_err(|_| OpenForwardError::SecretsStopped)?
        .map_err(OpenForwardError::Secrets)?;
        let crate::route::Plan::Connection { route } =
            crate::route::plan(&connection, read.secrets)
        else {
            return Err(OpenForwardError::Telnet);
        };
        let forwards = self.shared.forwards.clone();
        let id = forwards.opening(
            crate::forwards::ForwardOwner::Connection(key.clone()),
            forward.clone(),
            by,
        )?;
        // One that starts with a session goes on the connection its session has: it never makes a
        // program run to open another.
        let before = match by {
            StartedBy::Itself => self.person_before(),
            StartedBy::Session(_) => crate::routes::BeforeRun::Never,
        };
        match self
            .shared
            .routes
            .hold(
                &connection,
                route,
                crate::routes::Asker::Person,
                before,
                interaction,
            )
            .await
        {
            Ok(held) => forwards.start(id, forward, held),
            Err(crate::routes::Unavailable::Failed(error)) => forwards.set(
                id,
                crate::forwards::ForwardState::Failed {
                    message: error.to_string(),
                },
            ),
            Err(crate::routes::Unavailable::Refused(refused)) => {
                forwards.set(
                    id,
                    crate::forwards::ForwardState::Failed {
                        message: refused.message,
                    },
                );
            }
            Err(crate::routes::Unavailable::Closing) => forwards.set(
                id,
                crate::forwards::ForwardState::Failed {
                    message: crate::Unreached::closing().to_string(),
                },
            ),
            // With the tool's output: the forward's row shows it.
            Err(crate::routes::Unavailable::BeforeConnect(stopped)) => forwards.set(
                id,
                crate::forwards::ForwardState::Failed {
                    message: stopped.described(),
                },
            ),
        }
        Ok(id)
    }

    /// Starts, on `server`'s connection, the forwards of its files that start with its
    /// sessions (`with_session`, SSH-174), for the turn `turn`; nothing is asked, since a
    /// session of it has just connected, in its life `life`. What the turn no longer needs is
    /// stopped at once.
    async fn start_session_forwards(&self, server: ConnectionKey, life: LifeId, turn: u64) {
        let forwards: Vec<crate::forwards::Forward> = self
            .shared
            .config()
            .resolve(&server)
            .map(|connection| {
                connection
                    .forwards
                    .iter()
                    .filter(|entry| entry.starts_with_session())
                    .filter_map(crate::forwards::Forward::of_entry)
                    .collect()
            })
            .unwrap_or_default();
        let mut ids = Vec::new();
        for forward in forwards {
            // Refused before it starts only when the server no longer resolves or its
            // passwords cannot be read: its session shows why already.
            if let Ok(id) = self
                .start_forward(
                    &server,
                    forward,
                    StartedBy::Session(life),
                    Arc::new(spelaion_transport::NonInteractive),
                )
                .await
            {
                ids.push(id);
            }
        }
        for id in self.shared.session_forwards.started(&server, turn, ids) {
            self.shared.forwards.stop(id);
        }
    }

    /// A server's files for an agent (SSH-63): the connection resolved and checked by
    /// [`Core::agent_call`], its secrets read as for the person, nothing asked.
    pub(crate) async fn agent_files(
        &self,
        connection: &spelaionssh_config::ResolvedConnection,
    ) -> Result<crate::files::Files, String> {
        let (owned, personal, keychain, programs) = (
            connection.clone(),
            self.personal(),
            self.shared.keychain.clone(),
            self.shared.programs.clone(),
        );
        let read = tokio::task::spawn_blocking(move || {
            crate::saved_secrets::read_theirs(
                &owned,
                &personal,
                keychain.as_ref(),
                programs.as_ref(),
            )
        })
        .await
        .map_err(|_| "reading the route's passwords stopped".to_owned())?
        // `to_string`, never `for_person`: an agent's refusal, and the audit that records it,
        // never carry what a password program wrote to its error output.
        .map_err(|error| error.to_string())?;
        let crate::route::Plan::Connection { route } = crate::route::plan(connection, read.secrets)
        else {
            return Err("it is not an SSH server: a Telnet device has no files".into());
        };
        crate::files::Files::open(
            self.shared.routes.clone(),
            connection.clone(),
            route,
            Arc::new(spelaion_transport::NonInteractive),
            None,
            self.agent_asker(),
            crate::routes::BeforeRun::Never,
        )
        .await
        .map(|files| files.told_in(self.shared.starts.clone()))
        .map_err(crate::agents::files_say)
    }

    /// For something the person started: the server's tool that runs before connecting runs
    /// when its route must connect (ADR-018, SSH-180), their answers to team folders kept in
    /// their own folder.
    pub(crate) fn person_before(&self) -> crate::routes::BeforeRun {
        crate::routes::BeforeRun::Runs {
            personal: self.shared.personal_folder(),
        }
    }

    /// An agent's call as the route actor sees it: never asks for a second connection, and
    /// keeps the connection for the idle time set (ADR-011, ADR-021).
    fn agent_asker(&self) -> crate::routes::Asker {
        crate::routes::Asker::Agent {
            keep: std::time::Duration::from_millis(
                self.shared.agent_idle_ms.load(Ordering::Relaxed),
            ),
        }
    }

    /// The passwords typed at a hop's prompt and kept while a connection they logged in is up
    /// (ADR-025): the keys page counts them by server, and "Lock keys" forgets them
    /// ([`TypedPasswords::forget_all`](crate::TypedPasswords::forget_all)). Nothing reads one
    /// out.
    pub fn typed_passwords(&self) -> &crate::TypedPasswords {
        self.shared.routes.typed_passwords()
    }

    /// The transfer queue (SSH-52): uploads and downloads of files and folders, for every
    /// window, each on an SFTP channel of its own.
    pub fn transfers(&self) -> &crate::transfers::Transfers {
        &self.shared.transfers
    }

    /// The person's own X server (SSH-133): its settings, its state, and its start and stop.
    /// An adapter stops it when the app closes.
    pub fn x_server(&self) -> &crate::x_server::XServer {
        &self.shared.x_server
    }

    /// The session's connection log so far (TERM-12): every line, in order. Empty for a session
    /// that does not exist.
    pub fn session_log(&self, session: SessionId) -> Vec<LogLine> {
        self.shared
            .directory()
            .sessions
            .get(&session)
            .map(|entry| {
                entry
                    .log
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone()
            })
            .unwrap_or_default()
    }

    /// The edits of servers' files in the person's own editor (FILE-5, SSH-56), shared by every
    /// window.
    pub fn edits(&self) -> &crate::edits::Edits {
        &self.shared.edits
    }

    /// The command runner's runs (WORK-11, SSH-139), shared by every window.
    pub fn runs(&self) -> &crate::runner::Runs {
        &self.shared.runs
    }

    /// The configuration as last loaded, read under its lock: never held across an `.await`.
    pub(crate) fn config_now(&self) -> RwLockReadGuard<'_, Config> {
        self.shared.config()
    }

    /// Closes every session with a shell in a container or a pod and waits for those shells to
    /// end there, for at most `limit` in all (SSH-349): the app is quitting, and a shell not
    /// ended by then goes on in its container. With none open it returns at once.
    pub async fn end_container_shells(&self, limit: std::time::Duration) {
        self.shared.container_shells.end_all(self, limit).await;
    }

    /// Ends the session, whatever its state, and removes it. Its views are detached.
    pub fn close(&self, session: SessionId) {
        self.shared.send(session, Command::Close);
    }

    /// Attaches a view to the session: it gets the session's state, then the output the core
    /// still holds, then the live stream. It becomes the session's speaking view. `None` if
    /// there is no such session.
    pub fn attach(&self, session: SessionId, sink: Arc<dyn ViewSink>) -> Option<ViewId> {
        let view = ViewId(self.shared.next_view.fetch_add(1, Ordering::Relaxed));
        let mut directory = self.shared.directory();
        let entry = directory.sessions.get(&session)?;
        entry.commands.send(Command::Attach { view, sink }).ok()?;
        directory.views.insert(view, session);
        Some(view)
    }

    /// Detaches the view. The session goes on.
    pub fn detach(&self, view: ViewId) {
        let session = self.shared.directory().views.remove(&view);
        if let Some(session) = session {
            self.shared.send(session, Command::Detach { view });
        }
    }

    /// The view has drawn the session's output up to `offset`.
    pub fn acknowledge(&self, view: ViewId, offset: u64) {
        self.shared
            .send_to_view(view, Command::Acknowledge { view, offset });
    }

    /// The person is in this view now: it becomes its session's speaking view (ADR-020).
    pub fn focus(&self, view: ViewId) {
        self.shared.send_to_view(view, Command::Focus { view });
    }

    /// The view is this size now; the session takes it, as the view the person last used.
    pub fn resize(&self, view: ViewId, size: TerminalSize) {
        self.shared
            .send_to_view(view, Command::Resize { view, size });
    }

    /// Input for the session, in the order of these calls. A view's reaches the program only
    /// as ADR-020's rule of the speaking view allows; the rest is dropped, never sent later.
    /// A view's input to a member of an input group goes to every member of the group, in the
    /// same order to each (ADR-009); an agent's and the command bar's go to this session only
    /// ([`InputOrigin::reaches_group`]).
    pub fn write(&self, session: SessionId, bytes: Vec<u8>, origin: InputOrigin) {
        self.shared.send(session, Command::Write { bytes, origin });
    }

    /// Puts `session` in the input group `group`, or in a new group of its own when `group` is
    /// `None` (ADR-009). It leaves the group it was in first: a session is in at most one.
    /// A session whose connection asks first (a production server) joins only with
    /// [`Joining::PersonAgreed`], once the window asked and the person said yes. Every group
    /// whose members changed is announced ([`CoreEvent::GroupChanged`]). A session that is not
    /// connected may join: the group skips it while it is not.
    pub fn join(
        &self,
        group: Option<GroupId>,
        session: SessionId,
        joining: Joining,
    ) -> Result<GroupId, GroupError> {
        let mut directory = self.shared.directory();
        let entry = directory
            .sessions
            .get(&session)
            .ok_or(GroupError::NoSession(session.0))?;
        if let Some(group) = group
            && directory.groups.already_in(Some(group), session)
        {
            return Ok(group);
        }
        match joining {
            Joining::PersonAgreed => {}
            Joining::NotAsked => {
                if entry.guarded {
                    return Err(GroupError::MustAsk {
                        name: entry.summary.name.clone(),
                    });
                }
            }
        }
        let (joined, changed) = directory.groups.join(group, session)?;
        for group in changed {
            directory.announce_group(group);
        }
        Ok(joined)
    }

    /// Takes `session` out of its input group, if it is in one: one action (WORK-4). A group
    /// left with no members is gone.
    pub fn leave(&self, session: SessionId) {
        let mut directory = self.shared.directory();
        if let Some(group) = directory.groups.leave(session) {
            directory.announce_group(group);
        }
    }

    /// Every input group, in the order they were made. Subscribe, then ask this, then follow
    /// [`CoreEvent::GroupChanged`].
    pub fn groups(&self) -> Vec<InputGroup> {
        let directory = self.shared.directory();
        directory
            .groups
            .all()
            .map(|(group, _)| directory.group(group))
            .collect()
    }

    /// The command bar (WORK-5, ADR-009): `line`, then Enter, written to each of `sessions`
    /// (each once, in the order given) as [`InputOrigin::CommandBar`], which never reaches an
    /// input group: only the chosen sessions get it. Everything is checked before anything is
    /// sent: the line has no control character but a tab, every session exists, and one whose
    /// connection asks first (a production server) was agreed to with
    /// [`Sending::PersonAgreed`]; otherwise no session gets it. A chosen session that is not
    /// connected is skipped and never gets the line later. The line is kept in the history.
    pub fn send_line(
        &self,
        sessions: &[SessionId],
        line: &str,
        sending: Sending,
    ) -> Result<LineSent, LineError> {
        if !command_bar::is_one_line(line) {
            return Err(LineError::NotOneLine);
        }
        let mut chosen: Vec<SessionId> = Vec::with_capacity(sessions.len());
        for session in sessions {
            if !chosen.contains(session) {
                chosen.push(*session);
            }
        }
        let mut directory = self.shared.directory();
        let mut asks = Vec::new();
        let mut sent = Vec::new();
        let mut not_connected = Vec::new();
        for session in &chosen {
            let entry = directory
                .sessions
                .get(session)
                .ok_or(LineError::NoSession(session.0))?;
            if entry.guarded {
                asks.push(entry.summary.name.clone());
            }
            if entry.summary.state == SessionState::Connected {
                sent.push(*session);
            } else {
                not_connected.push(*session);
            }
        }
        match sending {
            Sending::PersonAgreed => {}
            Sending::NotAsked => {
                if !asks.is_empty() {
                    return Err(LineError::MustAsk { names: asks });
                }
            }
        }
        directory.command_history.keep(line);
        let bytes = format!("{line}\r").into_bytes();
        for session in &sent {
            if let Some(entry) = directory.sessions.get(session) {
                // An actor that has ended has removed its entry already, or is about to.
                let _ = entry.commands.send(Command::Write {
                    bytes: bytes.clone(),
                    origin: InputOrigin::CommandBar,
                });
            }
        }
        Ok(LineSent {
            sent,
            not_connected,
        })
    }

    /// The lines a snippet's `line` (WORK-9, SSH-73) would send to each of `sessions` (each
    /// once, in the order given), `${server.…}` replaced by that session's own values, for the
    /// window to show before it sends. Nothing is sent. Refused, as [`Core::send_snippet`]
    /// would be, when the line is not a snippet's, a session is not there, one has no value the
    /// line uses, or a value someone else wrote cannot go into a line (SSH-238, SSH-245: every
    /// such session named, with the variable and why).
    pub fn preview_snippet(
        &self,
        sessions: &[SessionId],
        line: &str,
    ) -> Result<Vec<crate::snippets::SnippetLine>, crate::snippets::SnippetSendError> {
        let directory = self.shared.directory();
        Ok(Self::snippet_lines(&directory, sessions, line)?.0)
    }

    /// Sends a snippet's `line` (WORK-9, SSH-73) as [`Core::send_line`] sends the command bar's,
    /// with `${server.…}` replaced by each session's own values: to each of `sessions`, each
    /// once, as [`InputOrigin::CommandBar`], never to an input group. Everything is checked and
    /// every line made before anything is sent; a session that is not connected is skipped and
    /// never gets it later. When a chosen session's value cannot go into a line (SSH-238,
    /// SSH-245), no session gets it, now or later. Not kept in the command bar's history.
    pub fn send_snippet(
        &self,
        sessions: &[SessionId],
        line: &str,
        sending: Sending,
    ) -> Result<LineSent, crate::snippets::SnippetSendError> {
        use crate::snippets::SnippetSendError;
        let directory = self.shared.directory();
        let (lines, asks) = Self::snippet_lines(&directory, sessions, line)?;
        match sending {
            Sending::PersonAgreed => {}
            Sending::NotAsked => {
                if !asks.is_empty() {
                    return Err(SnippetSendError::MustAsk { names: asks });
                }
            }
        }
        let mut sent = Vec::new();
        let mut not_connected = Vec::new();
        for line in lines {
            if !line.connected {
                not_connected.push(line.session);
                continue;
            }
            if let Some(entry) = directory.sessions.get(&line.session) {
                // An actor that has ended has removed its entry already, or is about to.
                let _ = entry.commands.send(Command::Write {
                    bytes: format!("{}\r", line.line).into_bytes(),
                    origin: InputOrigin::CommandBar,
                });
            }
            sent.push(line.session);
        }
        Ok(LineSent {
            sent,
            not_connected,
        })
    }

    /// The line of the team snippet `key` (ADR-031) each of `sessions` would get, as
    /// [`Core::preview_snippet`] makes it. The line is the configuration's, never the window's:
    /// the snippet's folder must be trusted and the snippet as it was trusted, or nothing is made
    /// ([`SnippetSendError::Team`](crate::snippets::SnippetSendError::Team)).
    pub fn preview_team_snippet(
        &self,
        sessions: &[SessionId],
        key: &spelaionssh_config::TeamSnippetKey,
    ) -> Result<Vec<crate::snippets::SnippetLine>, crate::snippets::SnippetSendError> {
        let line = self.team_snippet_line(key)?;
        self.preview_snippet(sessions, &line)
    }

    /// Sends the team snippet `key` (ADR-031) as [`Core::send_snippet`] sends a line: its line
    /// is the one the person reviewed, read from the configuration now, and only while its
    /// folder is trusted and it is as it was trusted. Otherwise no session gets anything.
    pub fn send_team_snippet(
        &self,
        sessions: &[SessionId],
        key: &spelaionssh_config::TeamSnippetKey,
        sending: Sending,
    ) -> Result<LineSent, crate::snippets::SnippetSendError> {
        let line = self.team_snippet_line(key)?;
        self.send_snippet(sessions, &line, sending)
    }

    /// The reviewed line of the team snippet `key`, or why it may not be used.
    fn team_snippet_line(
        &self,
        key: &spelaionssh_config::TeamSnippetKey,
    ) -> Result<String, crate::snippets::SnippetSendError> {
        self.shared
            .config()
            .team_snippet(key)
            .map(|snippet| snippet.line)
            .map_err(crate::snippets::SnippetSendError::Team)
    }

    /// Each chosen session's line, and the names of those whose connection asks first; or why
    /// none gets one (every session whose value is refused, named).
    fn snippet_lines(
        directory: &Directory,
        sessions: &[SessionId],
        line: &str,
    ) -> Result<(Vec<crate::snippets::SnippetLine>, Vec<String>), crate::snippets::SnippetSendError>
    {
        use crate::snippets::{RefusedValue, SnippetFor, SnippetLine, SnippetSendError};
        spelaionssh_config::check_snippet_line(line).map_err(SnippetSendError::Invalid)?;
        let mut lines: Vec<SnippetLine> = Vec::with_capacity(sessions.len());
        let mut refused: Vec<RefusedValue> = Vec::new();
        let mut asks = Vec::new();
        for session in sessions {
            if lines.iter().any(|line| line.session == *session)
                || refused.iter().any(|one| one.session == *session)
            {
                continue;
            }
            let entry = directory
                .sessions
                .get(session)
                .ok_or(SnippetSendError::NoSession(session.0))?;
            match crate::snippets::snippet_for(line, &entry.values)? {
                SnippetFor::Line(made) => {
                    if entry.guarded {
                        asks.push(entry.summary.name.clone());
                    }
                    lines.push(SnippetLine {
                        session: *session,
                        name: entry.summary.name.clone(),
                        line: made,
                        connected: entry.summary.state == SessionState::Connected,
                    });
                }
                SnippetFor::Refused { field, reason } => refused.push(RefusedValue {
                    session: *session,
                    name: entry.summary.name.clone(),
                    field,
                    reason,
                }),
            }
        }
        if !refused.is_empty() {
            return Err(SnippetSendError::Refused { refused });
        }
        Ok((lines, asks))
    }

    /// The command bar's lines, the newest last ([`command_bar::HISTORY_LINES`] at most), for
    /// the window to offer again: never sent again on their own, and never written anywhere.
    pub fn command_history(&self) -> Vec<String> {
        self.shared.directory().command_history.lines()
    }
}

impl Shared {
    /// The person's X server, for a session with X11 forwarding.
    pub(crate) fn x_server(&self) -> crate::x_server::XServer {
        self.x_server.clone()
    }

    /// The person's own folder, where their answers are kept.
    pub(crate) fn personal_folder(&self) -> std::path::PathBuf {
        self.config().personal_folder().to_path_buf()
    }

    /// The files as last loaded. Held only while reading them, never across an `.await`.
    pub(crate) fn config(&self) -> RwLockReadGuard<'_, Config> {
        self.config
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn directory(&self) -> MutexGuard<'_, Directory> {
        // A panic while holding it leaves the directory as it was before the change that
        // panicked: every change is a single insert, remove or push.
        self.directory
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A view's input that its session `from` let through (ADR-020) and that reaches its group
    /// (ADR-009): when `from` is in a group, it is queued for every member, `from` included,
    /// under the directory's lock, so every member gets the group's inputs in one order,
    /// whoever typed them, and `None` is returned. Each member's actor writes it if it is
    /// connected and drops it otherwise, never to send it later. When `from` is in no group,
    /// the input comes back for `from` to write itself.
    pub(crate) fn repeat(&self, from: SessionId, bytes: Vec<u8>) -> Option<Vec<u8>> {
        let directory = self.directory();
        let Some(group) = directory.groups.group_of(from) else {
            return Some(bytes);
        };
        let bytes: Arc<[u8]> = bytes.into();
        for member in directory.groups.members(group) {
            if let Some(entry) = directory.sessions.get(member) {
                let _ = entry.commands.send(Command::FromGroup {
                    bytes: bytes.clone(),
                });
            }
        }
        None
    }

    /// The shells open in containers and pods.
    pub(crate) fn container_shells(&self) -> &crate::container_shell::ContainerShells {
        &self.container_shells
    }

    pub(crate) fn panes(&self) -> &crate::server_figures::panes::Panes {
        &self.panes
    }

    /// Holds back, or lets start again, all but the sessions, which the directory holds.
    fn hold(&self, held: bool) {
        self.transfers.hold(held);
        self.forwards.hold(held);
        self.runs.hold(held);
        self.edits.hold(held);
        self.starts.hold(held);
    }

    /// What is under way now, with the sessions `live`.
    fn under_way(&self, live: Vec<LifeId>) -> Vec<Work> {
        let edits = self.edits.list().into_iter().map(|edit| edit.id);
        self.x_server.forget_ended();
        live.into_iter()
            .map(Work::Session)
            .chain(
                self.transfers
                    .unfinished()
                    .into_iter()
                    .map(|(id, start)| Work::Transfer(id, start)),
            )
            .chain(
                self.forwards
                    .live()
                    .into_iter()
                    .map(|(id, life)| Work::Forward(id, life)),
            )
            .chain(
                self.runs
                    .unfinished()
                    .into_iter()
                    .map(|(id, start)| Work::Run(id, start)),
            )
            .chain(edits.map(Work::Edit))
            .chain(self.starts.going())
            .collect()
    }

    /// The life `session` is in, or was in last.
    pub(crate) fn life(&self, session: SessionId) -> Option<LifeId> {
        let directory = self.directory();
        directory.sessions.get(&session).map(|entry| entry.life)
    }

    /// Whether the life `session` is in started while new ones are held.
    pub(crate) fn refuses_life(&self, session: SessionId) -> bool {
        let directory = self.directory();
        directory.held_after.is_some_and(|last| {
            directory
                .sessions
                .get(&session)
                .is_some_and(|entry| entry.life > last)
        })
    }

    fn send(&self, session: SessionId, command: Command) {
        if let Some(entry) = self.directory().sessions.get(&session) {
            // An actor that has ended has removed its entry already, or is about to.
            let _ = entry.commands.send(command);
        }
    }

    fn send_to_view(&self, view: ViewId, command: Command) {
        let directory = self.directory();
        if let Some(entry) = directory
            .views
            .get(&view)
            .and_then(|session| directory.sessions.get(session))
        {
            let _ = entry.commands.send(command);
        }
    }

    /// The session's state changed: every subscriber is told, and the list shows it.
    pub(crate) fn changed(self: &Arc<Self>, event: CoreEvent) {
        let mut directory = self.directory();
        // A group whose member connected or stopped being connected says so after the session.
        let mut group_changed = None;
        // The server whose session connected, or whose last session closed (SSH-174).
        let mut with_session = None;
        match &event {
            CoreEvent::SessionChanged { session, state } => {
                // Connecting again is another life.
                let starts = state.is_live()
                    && directory
                        .sessions
                        .get(session)
                        .is_some_and(|entry| !entry.summary.state.is_live());
                let life = starts.then(|| directory.new_life());
                if let Some(entry) = directory.sessions.get_mut(session) {
                    entry.life = life.unwrap_or(entry.life);
                    let was = entry.summary.state == SessionState::Connected;
                    let is = *state == SessionState::Connected;
                    entry.summary.state = state.clone();
                    if is && !was {
                        with_session = server_session(&entry.summary)
                            .map(|server| WithSession::Connected(server, entry.life));
                    }
                    if was != is {
                        group_changed = directory.groups.group_of(*session);
                    }
                }
            }
            CoreEvent::SessionOnConnection { session, number } => {
                if let Some(entry) = directory.sessions.get_mut(session) {
                    entry.summary.connection_number = Some(*number);
                }
            }
            CoreEvent::LegacyAlgorithms {
                session,
                algorithms,
            } => {
                if let Some(entry) = directory.sessions.get_mut(session) {
                    entry.summary.legacy_algorithms.clone_from(algorithms);
                }
            }
            CoreEvent::SessionNotices { session, notices } => {
                if let Some(entry) = directory.sessions.get_mut(session) {
                    entry.summary.notices.clone_from(notices);
                }
            }
            CoreEvent::KeyExchanges { session, exchanges } => {
                if let Some(entry) = directory.sessions.get_mut(session) {
                    entry.summary.key_exchanges.clone_from(exchanges);
                }
            }
            CoreEvent::ServerFigures { session, figures } => {
                if let Some(entry) = directory.sessions.get_mut(session) {
                    entry.summary.server_figures = *figures;
                }
            }
            CoreEvent::SessionRemoved { session } => {
                let server = directory
                    .sessions
                    .remove(session)
                    .and_then(|entry| server_session(&entry.summary));
                directory.views.retain(|_, owner| owner != session);
                group_changed = directory.groups.leave(*session);
                with_session = server
                    .filter(|server| {
                        !directory
                            .sessions
                            .values()
                            .any(|entry| server_session(&entry.summary).as_ref() == Some(server))
                    })
                    .map(WithSession::LastClosed);
            }
            CoreEvent::SessionOpened { .. }
            | CoreEvent::GroupChanged { .. }
            | CoreEvent::SecretNotSaved { .. }
            | CoreEvent::SessionLogFailed { .. }
            | CoreEvent::HostKeyOffers { .. }
            | CoreEvent::SessionLog { .. } => {}
        }
        directory.announce(event);
        if let Some(group) = group_changed {
            directory.announce_group(group);
        }
        drop(directory);
        match with_session {
            Some(WithSession::Connected(server, life)) => {
                if let Some(turn) = self.session_forwards.connected(&server, &self.forwards) {
                    let core = Core {
                        shared: self.clone(),
                    };
                    tokio::spawn(
                        async move { core.start_session_forwards(server, life, turn).await },
                    );
                }
            }
            Some(WithSession::LastClosed(server)) => {
                for id in self.session_forwards.closed(&server) {
                    self.forwards.stop(id);
                }
            }
            None => {}
        }
    }

    /// The proven host keys session `session` offers now (ADR-029), announced when they change.
    pub(crate) fn offer_host_keys(
        &self,
        session: SessionId,
        proven: Vec<spelaion_transport::ProvenHostKey>,
    ) {
        self.directory().offer_host_keys(session, proven);
    }

    /// Views the session found gone, and detached.
    pub(crate) fn forget_views(&self, views: &[ViewId]) {
        if views.is_empty() {
            return;
        }
        let mut directory = self.directory();
        for view in views {
            directory.views.remove(view);
        }
    }
}

impl Directory {
    fn offer_host_keys(
        &mut self,
        session: SessionId,
        proven: Vec<spelaion_transport::ProvenHostKey>,
    ) {
        let Some(entry) = self.sessions.get_mut(&session) else {
            return;
        };
        let offers: Vec<crate::HostKeyOffer> = proven.iter().map(Into::into).collect();
        entry.proven = proven;
        if entry.summary.host_key_offers != offers {
            entry.summary.host_key_offers.clone_from(&offers);
            self.announce(CoreEvent::HostKeyOffers { session, offers });
        }
    }

    fn announce(&mut self, event: CoreEvent) {
        self.subscribers
            .retain(|subscriber| subscriber.send(event.clone()).is_ok());
    }

    /// `group` as it is now: its members, and those not connected.
    fn group(&self, group: GroupId) -> InputGroup {
        let members = self.groups.members(group).to_vec();
        let not_connected = members
            .iter()
            .copied()
            .filter(|member| {
                self.sessions
                    .get(member)
                    .is_none_or(|entry| entry.summary.state != SessionState::Connected)
            })
            .collect();
        InputGroup {
            group,
            members,
            not_connected,
        }
    }

    /// Tells every subscriber what `group` is now (no members: it is gone).
    fn announce_group(&mut self, group: GroupId) {
        let InputGroup {
            group,
            members,
            not_connected,
        } = self.group(group);
        self.announce(CoreEvent::GroupChanged {
            group,
            members,
            not_connected,
        });
    }
}

/// What an actor holds of the core: nothing that keeps it alive.
pub(crate) type CoreRef = Weak<Shared>;

/// `connection`, its host's, made a container or pod session's (SSH-94, SSH-104): its program
/// is the command for `target`, with nothing of the host's own session options (no environment
/// variables, no agent or X11 forwarding: they are for the host's shell). Or why it cannot be.
/// The session makes it again as it starts, with the mark of that life of its shell.
pub(crate) fn in_container(
    mut connection: ResolvedConnection,
    target: &InContainer,
    mark: ShellMark,
) -> Result<ResolvedConnection, crate::containers::InContainerError> {
    if !matches!(connection.endpoint, ResolvedEndpoint::Ssh { .. }) {
        return Err(crate::containers::InContainerError::NotSsh);
    }
    connection.session = spelaionssh_config::SessionOptions {
        command: Some(target.command(mark)?),
        ..spelaionssh_config::SessionOptions::default()
    };
    connection.name = target.name();
    Ok(connection)
}

/// What a local session starts with ([`Core::spawn_local`]).
struct LocalStart {
    name: String,
    /// Who wrote `name`: a snippet's line takes it as written only when it is the person.
    name_from: spelaionssh_config::ValuesFrom,
    /// Its saved local shell, if it is one.
    key: Option<ConnectionKey>,
    /// Its environment type asks before it joins an input group or takes a paste of lines.
    guarded: bool,
    /// The program's full path, found already.
    program: std::path::PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
    /// What it opens in a container or a pod, when it is an engine's client.
    container: Option<crate::local::LocalContainer>,
    directory: Option<std::path::PathBuf>,
    size: TerminalSize,
}
