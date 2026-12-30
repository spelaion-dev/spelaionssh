//! Why a command did not save, delete, open, test, trust, export or load something, as the page
//! words it (SSH-206): a typed reason with its values (the file and its line, the host, the
//! name), never a sentence in English. What the system, a server or another program said comes
//! as their words (`detail`), shown as given. Since SSH-236 no reason carries this program's
//! English: a connection's or a profile's validation, a route's failure, a password not read
//! all come typed (`invalid.rs`, `failures.rs`, and a session's failure kind).
//!
//! Each source error maps through one exhaustive function: what has a variant of its own (a team
//! folder to trust, a connection that is not there, a question to ask) becomes it; every other
//! reason becomes a [`ReasonItem`] for the command's own variant.

use serde::Serialize;
use specta::Type;
use spelaionssh_config::{
    AddedKeysError, ClientFileError, ClientFileShape, ClusterError, FolderRoot, OpenFolderError,
    PasswordPlace, ProfileError, ProfileResolveError, QuickError, ResolveError, SchemeError,
    SettingProblem, SettingsError, ShortcutProblem, ToolsWriteError, TransferFileError, TrustError,
    UserFileError,
};
use spelaionssh_core::agents::AgentAccessError;
use spelaionssh_core::containers::{ContainerError, ContainerNameProblem};
use spelaionssh_core::files::FilesError;
use spelaionssh_core::forwards::OpenForwardError;
use spelaionssh_core::kube::{KubeError, KubeName, KubectlMissing, OpenAllError};
use spelaionssh_core::local_files::LocalFilesError;
use spelaionssh_core::onboarding::OnboardingError;
use spelaionssh_core::saved_secrets::ProfileChangeError;
use spelaionssh_core::secrets::KeychainError;
use spelaionssh_core::tools::{ProgramMissing, StartToolError};
use spelaionssh_core::transfer::{SealError, TransferError};
use spelaionssh_core::{
    AgentError, AuthorityKeyProblem, CheckError, GroupError, HostsProblem, KdfSetting,
    KeyFileError, KnownHostsError, PersonAction, Said, StoreError,
};

use crate::connections::EnvironmentNameItem;
use crate::error::CommandError;
use crate::failures::{KeyFailureItem, ProgramMissingItem, SecretFailureItem};
use crate::import_from::ImportProblemItem;
use crate::invalid::{
    InvalidClusterItem, InvalidConnectionItem, InvalidProfileItem, ProfileProblemItem,
    SchemeProblemItem, SnippetProblemItem, ToolsProblemItem,
};
use crate::keys::AgentKindItem;
use crate::problems::FileProblemItem;
use crate::refusals::IdProblemItem;
use crate::sessions::FailureKindItem;

/// Why the hosts given for an authority are not host patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HostsProblemItem {
    Empty,
    Space,
    NotPatterns,
}

/// Why the key given for an authority is not its public key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthorityKeyProblemItem {
    NotAKeyLine,
    Certificate,
    TypeMismatch,
    Unreadable,
}

/// Why a name is not one a container can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContainerNameProblemItem {
    Empty,
    TooLong,
    FirstCharacter,
    Characters,
}

/// What a name refused before `kubectl` runs was to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum KubeNameItem {
    Context,
    Namespace,
    Pod,
    Container,
    Port,
    Service,
    Label,
    LabelValue,
    SentToHost,
}

/// What the person settles in the app for a server's files to be reached (MCP-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PersonActionItem {
    AcceptKey,
    GiveSecret,
    CheckKey,
}

/// Why a shortcut is not one the app takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ShortcutProblemItem {
    NoKey,
    Modifiers { keys: String },
    NotAKey { key: String },
    NeedsCtrlOrAlt { keys: String },
}

/// Why a setting cannot have its value; the setting itself is named beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SettingProblemItem {
    InterfaceSize {
        found: u32,
    },
    FontName,
    FontSize {
        found: u32,
    },
    Scrollback {
        found: u32,
    },
    TermType,
    SchemeName,
    HighlightRules {
        max: u32,
    },
    HighlightId {
        id: String,
    },
    HighlightText {
        id: String,
        max: u32,
    },
    WindowTitle,
    UnknownPlaceholder {
        placeholder: String,
    },
    OpenAskAbove {
        found: u32,
    },
    KeepaliveInterval {
        found: u32,
    },
    X11Display {
        display: String,
    },
    LockUnusedKeys {
        found: u32,
    },
    ControlCharacter,
    ArgumentsWithoutProgram,
    NotFullPath {
        path: String,
    },
    LogFolderNotFullPath,
    LogFileNameLength {
        max: u32,
    },
    LogFileNameSeparator,
    UnclosedPlaceholder,
    UnknownLogPlaceholder {
        placeholder: String,
        known: Vec<String>,
    },
    NotCommandId {
        command: String,
    },
    Shortcut {
        command: String,
        problem: ShortcutProblemItem,
    },
}

/// Why `kubectl` could not be run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KubectlMissingItem {
    /// The settings name something that cannot be a program.
    NotAProgram { program: String },
    /// It is not on this machine.
    Missing { missing: ProgramMissingItem },
    /// The host that runs it has no `kubectl` on its `PATH`.
    NotOnHost,
    /// The system did not start it: its words.
    DidNotStart { program: String, detail: String },
}

/// Why something was not saved, deleted, opened, tested, trusted, exported or loaded, with its
/// values. `detail` is what the system, a server or another program said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReasonItem {
    // Files and the system.
    /// The system refused to read or write a file: which, and its words.
    Io {
        file: String,
        detail: String,
    },
    /// The system refused, with no file to name: its words.
    System {
        detail: String,
    },
    /// What would be written does not read back as what was given: refused rather than written.
    WouldNotReadBack {
        file: String,
        detail: String,
    },
    /// The file as it is does not load, so it is not written over and nothing in it is lost.
    FileDoesNotLoad {
        problem: FileProblemItem,
    },

    // Team folders.
    /// The team folder is not open.
    FolderNotOpen {
        folder: String,
    },
    /// The folder has no `.spelaion` directory.
    NotTeamFolder {
        path: String,
    },
    /// The folder could not be reached: the system's words.
    FolderUnreachable {
        path: String,
        detail: String,
    },

    // Connections.
    /// Per-person values not given yet, by name.
    MissingVariables {
        names: Vec<String>,
    },
    /// The files do not make a usable connection: why, with its values.
    InvalidConnection {
        connection: String,
        problem: InvalidConnectionItem,
    },
    /// The file does not make a usable cluster entry (SSH-199): why, with its values (SSH-250).
    InvalidCluster {
        cluster: String,
        problem: InvalidClusterItem,
    },
    /// It is a shell of this computer, not a server.
    LocalShellNotServer {
        connection: String,
    },
    /// A Telnet device: what this needs is reached over SSH only.
    NotSsh,

    // Programs of this machine.
    /// A program named by its path, and there is no such file.
    ProgramNotFile {
        program: String,
    },
    /// A program named by its name, found in no folder of the `PATH`.
    ProgramNotOnPath {
        program: String,
    },
    /// The system did not start a program: its full path, and the system's words.
    ProgramDidNotStart {
        program: String,
        detail: String,
    },
    /// No editor is set, and this machine has none of the text editors looked for: their
    /// names. The person chooses a program in Settings.
    NoTextEditor {
        editors: Vec<String>,
    },

    // Passwords and the keychain.
    /// A password of the route could not be read: whose, and why.
    SecretsNotRead {
        problem: SecretFailureItem,
    },
    /// Reading the route's passwords stopped before it ended.
    SecretsStopped,
    /// There is no system keychain here.
    KeychainUnavailable,
    /// The keychain answered with an error: the entry, and its words.
    KeychainFailed {
        entry: String,
        detail: String,
    },
    /// The keychain accepted a value and does not hold it afterwards.
    KeychainNotKept {
        entry: String,
    },
    /// The server's file changed while it was being saved.
    ServerChanged,
    /// The hop `number` of a profile (from 1) would be given a password saved for another server,
    /// which the keychain did not remove: why.
    HopPasswordLeft {
        number: u32,
        why: Box<ReasonItem>,
    },
    /// The same, of a profile's proxy.
    ProxyPasswordLeft {
        why: Box<ReasonItem>,
    },
    /// The same, of a server.
    ServerPasswordLeft {
        why: Box<ReasonItem>,
    },

    // Keys.
    /// A key file's path is empty.
    KeyPathEmpty,
    /// A file is there already: nothing was written over it.
    KeyExists {
        path: String,
    },
    /// The passphrase does not open the key.
    KeyWrongPassphrase {
        path: String,
    },
    /// It is not a key this program reads, or it could not be written: the key library's
    /// words.
    NotAKey {
        path: String,
        detail: String,
    },
    /// Its public half is in no `.pub`, and the key has a passphrase.
    KeyNeedsPassphrase {
        path: String,
    },
    /// The text given is not a public key: the key library's words.
    NotAPublicKey {
        detail: String,
    },
    /// What was written does not read back, so nothing was replaced.
    KeyNotReadBack {
        path: String,
    },
    /// The key has a passphrase, and none was given.
    KeyPassphraseNeeded {
        path: String,
    },
    /// RSA keys are made of 2048, 3072 or 4096 bits.
    KeyRsaSize {
        bits: u32,
    },
    /// Neither private format was chosen.
    KeyNoPrivateFormat,
    /// A setting of the key's derivation from its passphrase is out of its range.
    KeyKdfOutOfRange {
        setting: KdfSettingItem,
        value: u32,
        min: u32,
        max: u32,
    },
    /// A PEM or PKCS#8 key holds no comment.
    KeyNoComment {
        path: String,
    },
    /// PuTTY's format holds no key of this type (a post-quantum hybrid key, ADR-029).
    KeyNotForPutty {
        algorithm: String,
    },
    /// Only a key the page lists is loaded into an agent.
    KeyNotListed {
        path: String,
    },
    /// The key file gave no key: why, with its path.
    KeyUnreadable {
        problem: KeyFailureItem,
    },
    /// The agent is not running: its own or the system's words.
    AgentNotRunning {
        agent: AgentKindItem,
        detail: String,
    },
    /// The agent refused the key: its words.
    AgentRefused {
        agent: AgentKindItem,
        detail: String,
    },
    /// The agent is not looked for on this system.
    AgentNotHere {
        agent: AgentKindItem,
    },
    /// The agent cannot hold a post-quantum hybrid key (ADR-029): it was not sent.
    AgentCannotHoldHybrid {
        agent: AgentKindItem,
        algorithm: String,
    },

    // Known hosts.
    /// The line is not the one shown any more: the file changed. Its line counts from 1.
    HostLineGone {
        file: String,
        line: u32,
    },
    /// The hosts given for an authority are not host patterns.
    InvalidHosts {
        problem: HostsProblemItem,
    },
    /// The key given for an authority is not its public key.
    InvalidAuthorityKey {
        problem: AuthorityKeyProblemItem,
    },
    /// The file is the person's own `known_hosts`, which the app never writes.
    NotTheAppsFile {
        file: String,
    },
    /// A host key the server proved (ADR-029) is not offered any more.
    HostKeyNotOffered,

    // The app's state file (servers at hand, the audit).
    StateFolder {
        path: String,
        detail: String,
    },
    StateOpen {
        path: String,
        detail: String,
    },
    StateNewer {
        path: String,
        found: u32,
        supported: u32,
    },
    StateNotShared {
        path: String,
        mode: String,
    },
    StateMigration {
        path: String,
        version: u32,
        detail: String,
    },
    StateDatabase {
        path: String,
        detail: String,
    },
    StateFolderNotText {
        folder: String,
    },
    StateThread {
        path: String,
        detail: String,
    },
    StateStopped,

    // Network profiles.
    /// The name cannot be a profile's: which, and why.
    InvalidProfileName {
        name: String,
        problem: IdProblemItem,
    },
    /// The profile does not make a usable route: why, with its values.
    InvalidProfile {
        problem: InvalidProfileItem,
    },
    /// The profile is not one its file can hold.
    ProfileNotValid {
        problem: ProfileProblemItem,
    },
    /// Servers name the profile as their route.
    ProfileInUse {
        name: String,
        servers: Vec<String>,
    },
    /// There is a profile of that name already.
    ProfileExists {
        name: String,
    },
    /// The profile changed while it was being saved.
    ProfileChanged {
        name: String,
    },
    /// The profile's file does not load.
    ProfileDoesNotLoad {
        name: String,
    },
    /// There is no profile of that name in the personal folder.
    NoProfile {
        name: String,
    },

    // Color schemes.
    InvalidSchemeId {
        id: String,
    },
    BuiltInScheme {
        id: String,
    },
    /// The scheme is not one the file can hold.
    InvalidScheme {
        problem: SchemeProblemItem,
    },
    NoScheme {
        id: String,
    },
    /// A scheme has 16 colors: how many were given.
    SchemeColors {
        found: u32,
    },

    // The person's tools.
    /// The tools are not a list the file can hold.
    InvalidTools {
        problem: ToolsProblemItem,
    },

    // The person's snippets.
    /// The file is not what the import reads (a registry export, WinSSHTerm's connections
    /// file): which, and why.
    NotImportable {
        file: String,
        problem: ImportProblemItem,
    },
    /// On Windows PuTTY keeps its sessions in the registry, which is imported only through an
    /// export of it (`.reg`).
    PuttyNeedsExport,
    /// An imported server goes through the network profile `profile`, which was not written:
    /// the server is not written either.
    ImportProfileNotWritten {
        profile: String,
    },
    /// There is no such proposal of agents (ADR-035).
    NoProposal,
    /// The proposal was answered before: how.
    ProposalAnswered {
        state: crate::proposals::ProposalStateItem,
    },
    /// The destination typed in a proposal's review cannot hold its connections: which, and why.
    ProposalDestination {
        destination: String,
        rule: crate::proposals::DestinationRuleItem,
    },
    /// A snippet, or a file of snippets, is not one the app takes.
    InvalidSnippet {
        problem: SnippetProblemItem,
    },
    /// There is no snippet of that id.
    NoSnippet {
        id: String,
    },
    NoTool {
        server: String,
        name: String,
    },
    ToolNotSetUp {
        name: String,
    },
    ToolNoPort {
        name: String,
    },
    RouteNoHops,

    // Forwards.
    KubernetesForward,

    // Agent access.
    UnknownServer {
        server: String,
    },
    /// No cluster entry of that id (CONT-12).
    UnknownCluster {
        cluster: String,
    },
    NeedsSecondConfirmation {
        server: String,
        environment: Option<EnvironmentNameItem>,
    },
    /// Interactive shells asked for a server's containers or a cluster's pods (ADR-028).
    ShellsOnAServerOnly {
        target: String,
    },
    /// Approval in the app asked for a server's containers or a cluster's pods (ADR-034).
    ApprovalOnAServerOnly {
        target: String,
    },
    /// A wait for the person's answer out of the range `ssh/agents.toml` takes (ADR-039).
    WaitOutOfRange {
        seconds: u32,
        shortest: u32,
        longest: u32,
    },

    // Values a connection asks for.
    NotAsked {
        what: String,
    },
    NotNamedSecret {
        entry: String,
    },
    InvalidVariableName {
        name: String,
    },
    EmptyVariable {
        name: String,
    },

    // Containers.
    InvalidContainerName {
        name: String,
        problem: ContainerNameProblemItem,
    },
    /// The engine refused, or failed: its own words.
    EngineSaid {
        engine: String,
        detail: String,
    },
    /// The server takes no more sessions on its connection: its words.
    NoFreeSession {
        detail: String,
    },
    /// The host could not be reached: why, as a session's failure says it, and the last of what
    /// the tool that runs before connecting printed when it stopped it.
    HostUnavailable {
        failure: Box<FailureKindItem>,
        #[specta(type = Option<String>)]
        said: Option<Said>,
    },
    EngineNotHere {
        engine: String,
    },
    /// This machine's engine did not answer in time, and was stopped (SSH-284).
    EngineNoAnswer {
        engine: String,
        seconds: u32,
    },
    EngineDidNotStart {
        engine: String,
        detail: String,
    },

    // Kubernetes.
    /// `kubectl` could not be run on the machine that runs it.
    KubectlMissing {
        why: KubectlMissingItem,
    },
    KubeBadName {
        what: KubeNameItem,
        name: String,
    },
    /// The cluster refused the credentials: `kubectl`'s words.
    KubeUnauthorized {
        detail: String,
    },
    KubeForbidden {
        detail: String,
    },
    KubeUnreachable {
        detail: String,
    },
    KubectlTimedOut {
        seconds: u32,
    },
    KubectlFailed {
        detail: String,
    },
    /// `kubectl`'s answer is not the JSON it gives: the reader's words.
    KubectlUnreadable {
        detail: String,
    },
    NoWorkload {
        workload: String,
        name: String,
        namespace: String,
    },
    NoPods,
    PortForwardOnHost,

    /// It would end with the app, which an update being installed closes (SSH-424).
    UpdateInstalling,

    // Input groups.
    SessionGone {
        session: u32,
    },
    GroupGone {
        group: u32,
    },

    // Files of a server or of this machine.
    /// The server could not be reached for its files: why, as a session's failure says it, and
    /// the last of what the tool that runs before connecting printed when it stopped it.
    FilesUnavailable {
        failure: Box<FailureKindItem>,
        #[specta(type = Option<String>)]
        said: Option<Said>,
    },
    /// The server could not be reached, for a reason only the person settles in the app.
    FilesNeedPerson {
        action: PersonActionItem,
        failure: Box<FailureKindItem>,
    },
    /// The server has no SFTP subsystem: its words.
    NoSftp {
        detail: String,
    },
    /// The connection to `server` ended while SFTP was starting on it.
    SftpStartLost {
        server: String,
    },
    /// `server` closed the file channel while SFTP was starting on it, for a reason it did not
    /// say.
    SftpStartClosed {
        server: String,
    },
    NoSuchFile {
        path: String,
    },
    PermissionDenied {
        path: String,
    },
    /// The server refused: the path, and its words.
    FileFailed {
        path: String,
        detail: String,
    },
    NotARegularFile {
        path: String,
    },
    /// An upload's temporary file could not be kept to itself on the server; nothing was
    /// replaced.
    UploadNotProtected {
        path: String,
    },
    /// A shell's startup file (`~/.bashrc`) is written only as the server's login user: these
    /// files are a container's or another account's (SSH-279).
    StartupFileNotLogin {
        file: String,
    },
    /// A folder being downloaded lists a name that cannot be a file's name here.
    UnsafeName {
        folder: String,
        name: String,
    },
    FileTimedOut {
        path: String,
    },
    MayHaveRun {
        path: String,
    },
    ConnectionLost {
        path: String,
        server: String,
    },
    ChannelClosed {
        path: String,
        server: String,
    },
    UnknownNameEncoding {
        encoding: String,
    },
    NotInNameEncoding {
        name: String,
        encoding: String,
    },
    NotAFolder {
        path: String,
    },
    /// The home folder is not known: the system's words.
    HomeUnknown {
        detail: String,
    },
    /// The Downloads folder is not known: the system's words.
    DownloadsUnknown {
        detail: String,
    },
    /// A server's file whose name cannot be a file's on this computer.
    NameNotLocal {
        path: String,
    },
    /// A file of this computer with no name a server's file can take.
    NameNotRemote {
        path: String,
    },

    // Exporting and importing connections.
    WrongPassphraseOrChanged,
    NotOurs,
    TooLarge,
    PassphraseTooShort {
        min: u32,
    },
    /// The file could not be encrypted: the system's words.
    EncryptionFailed {
        detail: String,
    },
    PassphrasesDiffer,
    InvalidItemName {
        name: String,
        problem: IdProblemItem,
    },
    /// An item could not be written as a file: the TOML writer's words.
    ItemNotWritten {
        detail: String,
    },

    // Setting up AI clients (SSH-300). Of their files, only which one and where in it.
    /// The system does not say where the person's folders are.
    HomeFolderNotFound,
    /// The app runs from a copy that will not be there later, so no client can be told to
    /// start it.
    ProgramWillNotLast,
    ClientFileNotText {
        file: String,
    },
    /// The client's file does not load as it is: where its mistake is.
    ClientFileMistake {
        file: String,
        line: u32,
        column: u32,
    },
    ClientFileNotSettings {
        file: String,
    },
    ClientServersNotATable {
        file: String,
    },
    /// The entry under our name is not a program to start: another server's.
    ClientEntryNotOurs {
        file: String,
    },
    /// Its servers are written in a way the app does not add to.
    ClientFileOtherWay {
        file: String,
    },
    /// It changed since the person was shown the change: nothing was written.
    ClientFileChanged {
        file: String,
    },

    // Links.
    /// The text is not a link: the URL reader's words.
    NotALink {
        url: String,
        detail: String,
    },
    LinkHasNoHost {
        url: String,
    },
    LinkScheme {
        scheme: String,
    },

    // Quick connect.
    QuickEmpty,
    QuickScheme {
        scheme: String,
    },
    QuickNoUser {
        host: String,
    },
    QuickTelnetUser,
    QuickNoHost,
    QuickPort {
        port: String,
    },
    QuickHost,
}

/// What a source error becomes: a reason for the command's own variant, or a variant of its
/// own the page tells apart (a team folder to trust, a connection not there…).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reasoned {
    Reason(ReasonItem),
    Own(CommandError),
}

impl Reasoned {
    /// The command's error: `wrap` gives a reason its variant.
    pub fn into_error(self, wrap: impl FnOnce(ReasonItem) -> CommandError) -> CommandError {
        match self {
            Reasoned::Reason(reason) => wrap(reason),
            Reasoned::Own(error) => error,
        }
    }
}

impl From<ReasonItem> for Reasoned {
    fn from(reason: ReasonItem) -> Self {
        Reasoned::Reason(reason)
    }
}

/// The command's own variants, as `wrap` for [`Reasoned::into_error`].
pub fn not_saved(reason: ReasonItem) -> CommandError {
    CommandError::NotSaved { reason }
}

pub fn not_deleted(reason: ReasonItem) -> CommandError {
    CommandError::NotDeleted { reason }
}

pub fn not_opened(reason: ReasonItem) -> CommandError {
    CommandError::NotOpened { reason }
}

pub fn not_tested(reason: ReasonItem) -> CommandError {
    CommandError::NotTested { reason }
}

pub fn unreadable(reason: ReasonItem) -> CommandError {
    CommandError::Unreadable { reason }
}

pub fn folder_not_opened(reason: ReasonItem) -> CommandError {
    CommandError::FolderNotOpened { reason }
}

pub fn trust_not_recorded(reason: ReasonItem) -> CommandError {
    CommandError::TrustNotRecorded { reason }
}

pub fn transfer_not_done(reason: ReasonItem) -> CommandError {
    CommandError::TransferNotDone { reason }
}

pub fn files_failed(reason: ReasonItem) -> CommandError {
    CommandError::FilesFailed { reason }
}

pub fn key_not_loaded(reason: ReasonItem) -> CommandError {
    CommandError::KeyNotLoaded { reason }
}

pub fn path_text(path: &std::path::Path) -> String {
    path.display().to_string()
}

fn root_text(root: &FolderRoot) -> String {
    root.as_path().to_string_lossy().into_owned()
}

fn small(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn small64(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The system refused a file: which, and its words.
pub fn io(file: &std::path::Path, error: &std::io::Error) -> ReasonItem {
    ReasonItem::Io {
        file: path_text(file),
        detail: error.to_string(),
    }
}

fn file_does_not_load(problem: &spelaionssh_config::FileProblem) -> ReasonItem {
    ReasonItem::FileDoesNotLoad {
        problem: FileProblemItem::from(problem),
    }
}

/// A connection that does not resolve. A team folder to trust, to review or to reach, and a
/// connection not there, are variants of their own, so the page says where to act.
pub fn resolve(error: ResolveError) -> Reasoned {
    match error {
        ResolveError::NotFound { .. } => Reasoned::Own(CommandError::NotFound),
        ResolveError::Untrusted { folder } => Reasoned::Own(CommandError::TeamFolderUntrusted {
            folder: root_text(&folder),
        }),
        ResolveError::Unreachable { folder } => {
            Reasoned::Own(CommandError::TeamFolderUnreachable {
                folder: root_text(&folder),
            })
        }
        ResolveError::NeedsReview { key, .. } => Reasoned::Own(CommandError::TeamFolderChanged {
            folder: key.folder.as_ref().map(root_text).unwrap_or_default(),
        }),
        ResolveError::MissingVariables { names } => ReasonItem::MissingVariables { names }.into(),
        ResolveError::Invalid { key, problem } => ReasonItem::InvalidConnection {
            connection: key.id.to_string(),
            problem: problem.into(),
        }
        .into(),
        ResolveError::LocalShell { key } => ReasonItem::LocalShellNotServer {
            connection: key.id.to_string(),
        }
        .into(),
    }
}

/// A cluster entry that does not resolve (SSH-199), as [`resolve`] words a connection: a team
/// folder to trust, to review or to reach, and an entry not there, are variants of their own.
pub fn cluster(error: ClusterError) -> Reasoned {
    match error {
        ClusterError::NotFound { .. } => Reasoned::Own(CommandError::NotFound),
        ClusterError::Untrusted { folder } => Reasoned::Own(CommandError::TeamFolderUntrusted {
            folder: root_text(&folder),
        }),
        ClusterError::Unreachable { folder } => {
            Reasoned::Own(CommandError::TeamFolderUnreachable {
                folder: root_text(&folder),
            })
        }
        ClusterError::NeedsReview { key, .. } => Reasoned::Own(CommandError::TeamFolderChanged {
            folder: key.folder.as_ref().map(root_text).unwrap_or_default(),
        }),
        ClusterError::MissingVariables { names } => ReasonItem::MissingVariables { names }.into(),
        ClusterError::Invalid { key, problem } => ReasonItem::InvalidCluster {
            cluster: key.id,
            problem: problem.into(),
        }
        .into(),
    }
}

/// A profile that does not make a route.
pub fn profile_resolve(error: ProfileResolveError) -> ReasonItem {
    match error {
        ProfileResolveError::NotFound { name } => ReasonItem::NoProfile { name },
        ProfileResolveError::MissingVariables { names } => ReasonItem::MissingVariables { names },
        ProfileResolveError::Invalid { problem } => ReasonItem::InvalidProfile {
            problem: problem.into(),
        },
    }
}

/// A connection test that could not start.
pub fn check(error: CheckError) -> Reasoned {
    match error {
        CheckError::Resolve(error) => resolve(error),
        CheckError::Profile(error) => profile_resolve(error).into(),
        CheckError::Secrets(error) => ReasonItem::SecretsNotRead {
            problem: error.failure().into(),
        }
        .into(),
        CheckError::SecretsStopped => ReasonItem::SecretsStopped.into(),
    }
}

/// A team folder not opened or closed.
pub fn open_folder(error: OpenFolderError) -> ReasonItem {
    match error {
        OpenFolderError::NotTeamFolder { path } => ReasonItem::NotTeamFolder {
            path: path_text(&path),
        },
        OpenFolderError::Unreachable { path, source } => ReasonItem::FolderUnreachable {
            path: path_text(&path),
            detail: source.to_string(),
        },
        OpenFolderError::Refused(problem) => file_does_not_load(&problem),
        OpenFolderError::NotOpen { root } => ReasonItem::FolderNotOpen {
            folder: root_text(&root),
        },
        OpenFolderError::Io { file, source } => io(&file, &source),
    }
}

/// Trust not recorded. A folder not trusted yet, and an item changed since it was shown, are
/// variants of their own.
pub fn trust(error: TrustError) -> Reasoned {
    match error {
        TrustError::Refused(problem) => file_does_not_load(&problem).into(),
        TrustError::NotOpen(root) => ReasonItem::FolderNotOpen {
            folder: root_text(&root),
        }
        .into(),
        TrustError::NotTrusted(root) => Reasoned::Own(CommandError::TeamFolderUntrusted {
            folder: root_text(&root),
        }),
        TrustError::ChangedSinceShown { item } => {
            Reasoned::Own(CommandError::ChangedSinceShown { item })
        }
        TrustError::Agents(error) => agents_write(error).into(),
        TrustError::Io { file, source } => io(&file, &source).into(),
    }
}

/// A network profile not saved or deleted. One that is not there is a variant of its own.
pub fn profile(error: ProfileError) -> Reasoned {
    match error {
        ProfileError::InvalidName { name, reason } => ReasonItem::InvalidProfileName {
            name,
            problem: reason.into(),
        }
        .into(),
        ProfileError::Invalid(problem) => ReasonItem::ProfileNotValid {
            problem: problem.into(),
        }
        .into(),
        ProfileError::Refused(problem) => file_does_not_load(&problem).into(),
        ProfileError::InUse { name, servers } => ReasonItem::ProfileInUse { name, servers }.into(),
        ProfileError::NotFound { .. } => Reasoned::Own(CommandError::NotFound),
        ProfileError::Io { file, source } => io(&file, &source).into(),
        ProfileError::WouldNotReadBack { file, detail } => ReasonItem::WouldNotReadBack {
            file: path_text(&file),
            detail,
        }
        .into(),
    }
}

/// A network profile not saved or deleted by the core, with its passwords.
pub fn profile_change(error: ProfileChangeError) -> Reasoned {
    match error {
        ProfileChangeError::Profile(error) => profile(error),
        ProfileChangeError::Exists { name } => ReasonItem::ProfileExists { name }.into(),
        ProfileChangeError::Changed { name } => ReasonItem::ProfileChanged { name }.into(),
        ProfileChangeError::PasswordLeft { place, source, .. } => {
            let why = Box::new(keychain(source));
            match place {
                PasswordPlace::Proxy => ReasonItem::ProxyPasswordLeft { why },
                PasswordPlace::Hop(hop) => ReasonItem::HopPasswordLeft {
                    number: small(hop + 1),
                    why,
                },
            }
            .into()
        }
    }
}

pub(crate) fn shortcut_problem(problem: ShortcutProblem) -> ShortcutProblemItem {
    match problem {
        ShortcutProblem::NoKey => ShortcutProblemItem::NoKey,
        ShortcutProblem::Modifiers { keys } => ShortcutProblemItem::Modifiers { keys },
        ShortcutProblem::NotAKey { key } => ShortcutProblemItem::NotAKey { key },
        ShortcutProblem::NeedsCtrlOrAlt { keys } => ShortcutProblemItem::NeedsCtrlOrAlt { keys },
    }
}

/// Why a setting cannot have its value.
pub fn setting_problem(problem: SettingProblem) -> SettingProblemItem {
    match problem {
        SettingProblem::InterfaceSize { found } => SettingProblemItem::InterfaceSize {
            found: u32::from(found),
        },
        SettingProblem::FontName => SettingProblemItem::FontName,
        SettingProblem::FontSize { found } => SettingProblemItem::FontSize {
            found: u32::from(found),
        },
        SettingProblem::Scrollback { found } => SettingProblemItem::Scrollback { found },
        SettingProblem::TermType => SettingProblemItem::TermType,
        SettingProblem::SchemeName => SettingProblemItem::SchemeName,
        SettingProblem::HighlightRules { max } => SettingProblemItem::HighlightRules { max },
        SettingProblem::HighlightId { id } => SettingProblemItem::HighlightId { id },
        SettingProblem::HighlightText { id, max } => SettingProblemItem::HighlightText { id, max },
        SettingProblem::WindowTitle => SettingProblemItem::WindowTitle,
        SettingProblem::UnknownPlaceholder { placeholder } => {
            SettingProblemItem::UnknownPlaceholder { placeholder }
        }
        SettingProblem::OpenAskAbove { found } => SettingProblemItem::OpenAskAbove { found },
        SettingProblem::KeepaliveInterval { found } => {
            SettingProblemItem::KeepaliveInterval { found }
        }
        SettingProblem::X11Display { display } => SettingProblemItem::X11Display { display },
        SettingProblem::LockUnusedKeys { found } => SettingProblemItem::LockUnusedKeys { found },
        SettingProblem::ControlCharacter => SettingProblemItem::ControlCharacter,
        SettingProblem::ArgumentsWithoutProgram => SettingProblemItem::ArgumentsWithoutProgram,
        SettingProblem::NotFullPath { path } => SettingProblemItem::NotFullPath { path },
        SettingProblem::LogFolderNotFullPath => SettingProblemItem::LogFolderNotFullPath,
        SettingProblem::LogFileNameLength { max } => SettingProblemItem::LogFileNameLength { max },
        SettingProblem::LogFileNameSeparator => SettingProblemItem::LogFileNameSeparator,
        SettingProblem::UnclosedPlaceholder => SettingProblemItem::UnclosedPlaceholder,
        SettingProblem::UnknownLogPlaceholder { placeholder, known } => {
            SettingProblemItem::UnknownLogPlaceholder { placeholder, known }
        }
        SettingProblem::NotCommandId { command } => SettingProblemItem::NotCommandId { command },
        SettingProblem::Shortcut { command, problem } => SettingProblemItem::Shortcut {
            command,
            problem: shortcut_problem(problem),
        },
    }
}

/// Settings not saved. A value they cannot have is a variant of its own, naming the setting.
pub fn settings(error: SettingsError) -> Reasoned {
    match error {
        SettingsError::Invalid(invalid) => Reasoned::Own(CommandError::InvalidSetting {
            field: invalid.field.to_owned(),
            reason: setting_problem(invalid.problem),
        }),
        SettingsError::Refused(problem) => file_does_not_load(&problem).into(),
        SettingsError::Io { file, source } => io(&file, &source).into(),
        SettingsError::WouldNotReadBack { file, detail } => ReasonItem::WouldNotReadBack {
            file: path_text(&file),
            detail,
        }
        .into(),
    }
}

/// The person's tools not saved.
pub fn tools_write(error: ToolsWriteError) -> ReasonItem {
    match error {
        ToolsWriteError::Invalid(problem) => ReasonItem::InvalidTools {
            problem: problem.into(),
        },
        ToolsWriteError::Broken(problem) => file_does_not_load(&problem),
        ToolsWriteError::Io { file, source } => io(&file, &source),
    }
}

/// A snippet, or the snippets' file, not saved, deleted, exported or imported.
pub fn snippet_file(error: spelaionssh_config::SnippetFileError) -> ReasonItem {
    use spelaionssh_config::SnippetFileError;
    match error {
        SnippetFileError::Invalid(problem) => ReasonItem::InvalidSnippet {
            problem: problem.into(),
        },
        SnippetFileError::NotFound(id) => ReasonItem::NoSnippet { id },
        SnippetFileError::Io { path, source } => io(&path, &source),
        SnippetFileError::Problem(problem) => file_does_not_load(&problem),
    }
}

/// A scheme not saved or deleted.
pub fn scheme(error: SchemeError) -> ReasonItem {
    match error {
        SchemeError::InvalidId(id) => ReasonItem::InvalidSchemeId { id },
        SchemeError::Builtin(id) => ReasonItem::BuiltInScheme { id },
        SchemeError::Invalid(problem) => ReasonItem::InvalidScheme {
            problem: problem.into(),
        },
        SchemeError::NotFound(id) => ReasonItem::NoScheme { id },
        SchemeError::Io { file, source } => io(&file, &source),
    }
}

/// A key file not added to or removed from the page's list.
pub fn added_keys(error: AddedKeysError) -> ReasonItem {
    match error {
        AddedKeysError::Refused(problem) => file_does_not_load(&problem),
        AddedKeysError::Empty => ReasonItem::KeyPathEmpty,
        AddedKeysError::Io { file, source } => io(&file, &source),
    }
}

/// A key file not made or changed.
pub fn key_file(error: KeyFileError) -> ReasonItem {
    match error {
        KeyFileError::Exists { path } => ReasonItem::KeyExists { path },
        KeyFileError::Io { path, message } => ReasonItem::Io {
            file: path,
            detail: message,
        },
        KeyFileError::WrongPassphrase { path } => ReasonItem::KeyWrongPassphrase { path },
        KeyFileError::NotAKey { path, detail } => ReasonItem::NotAKey { path, detail },
        KeyFileError::NeedsPassphrase { path } => ReasonItem::KeyNeedsPassphrase { path },
        KeyFileError::NotAPublicKey { detail } => ReasonItem::NotAPublicKey { detail },
        KeyFileError::NotReadBack { path } => ReasonItem::KeyNotReadBack { path },
        KeyFileError::PassphraseNeeded { path } => ReasonItem::KeyPassphraseNeeded { path },
        KeyFileError::RsaSize { bits } => ReasonItem::KeyRsaSize { bits },
        KeyFileError::NoPrivateFormat => ReasonItem::KeyNoPrivateFormat,
        KeyFileError::OutOfRange {
            setting,
            value,
            min,
            max,
        } => ReasonItem::KeyKdfOutOfRange {
            setting: match setting {
                KdfSetting::BcryptRounds => KdfSettingItem::BcryptRounds,
                KdfSetting::Argon2Memory => KdfSettingItem::Argon2Memory,
                KdfSetting::Argon2Passes => KdfSettingItem::Argon2Passes,
                KdfSetting::Argon2Parallelism => KdfSettingItem::Argon2Parallelism,
            },
            value,
            min,
            max,
        },
        KeyFileError::NoComment { path } => ReasonItem::KeyNoComment { path },
        KeyFileError::NotForPutty { algorithm } => ReasonItem::KeyNotForPutty { algorithm },
    }
}

/// A setting of a key's derivation from its passphrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum KdfSettingItem {
    BcryptRounds,
    Argon2Memory,
    Argon2Passes,
    Argon2Parallelism,
}

/// A key not loaded into an agent. A passphrase not given is a variant of its own.
pub fn agent(error: AgentError) -> Reasoned {
    match error {
        AgentError::Key(problem) => ReasonItem::KeyUnreadable {
            problem: KeyFailureItem::from(spelaionssh_core::key_failure(&problem)),
        }
        .into(),
        AgentError::Cancelled => Reasoned::Own(CommandError::PromptCancelled),
        AgentError::NotRunning { agent, why } => ReasonItem::AgentNotRunning {
            agent: agent.into(),
            detail: why,
        }
        .into(),
        AgentError::Refused { agent, message } => ReasonItem::AgentRefused {
            agent: agent.into(),
            detail: message,
        }
        .into(),
        AgentError::NotHere { agent } => ReasonItem::AgentNotHere {
            agent: agent.into(),
        }
        .into(),
        AgentError::CannotHoldHybrid { agent, algorithm } => ReasonItem::AgentCannotHoldHybrid {
            agent: agent.into(),
            algorithm,
        }
        .into(),
    }
}

/// The system keychain did not keep or forget a value.
pub fn keychain(error: KeychainError) -> ReasonItem {
    match error {
        KeychainError::Unavailable => ReasonItem::KeychainUnavailable,
        KeychainError::Failed { entry, message } => ReasonItem::KeychainFailed {
            entry,
            detail: message,
        },
        KeychainError::NotKept { entry } => ReasonItem::KeychainNotKept { entry },
    }
}

/// The app's own `known_hosts` not changed.
pub fn known_hosts(error: KnownHostsError) -> ReasonItem {
    match error {
        KnownHostsError::NotThere { file, line } => ReasonItem::HostLineGone {
            file: path_text(&file),
            line: small(line),
        },
        KnownHostsError::InvalidHosts(problem) => ReasonItem::InvalidHosts {
            problem: match problem {
                HostsProblem::Empty => HostsProblemItem::Empty,
                HostsProblem::Space => HostsProblemItem::Space,
                HostsProblem::NotPatterns => HostsProblemItem::NotPatterns,
            },
        },
        KnownHostsError::InvalidKey(problem) => ReasonItem::InvalidAuthorityKey {
            problem: match problem {
                AuthorityKeyProblem::NotAKeyLine => AuthorityKeyProblemItem::NotAKeyLine,
                AuthorityKeyProblem::Certificate => AuthorityKeyProblemItem::Certificate,
                AuthorityKeyProblem::TypeMismatch => AuthorityKeyProblemItem::TypeMismatch,
                AuthorityKeyProblem::Unreadable => AuthorityKeyProblemItem::Unreadable,
            },
        },
        KnownHostsError::NotTheAppsFile { file } => ReasonItem::NotTheAppsFile {
            file: path_text(&file),
        },
        KnownHostsError::NotOffered => ReasonItem::HostKeyNotOffered,
        KnownHostsError::Io { file, source } => io(&file, &source),
    }
}

/// The app's state file (servers at hand, the audit) not read or written. The SQLite library's
/// words, and the system's, are the details.
pub fn store(error: StoreError) -> ReasonItem {
    let source_text = |error: &dyn std::error::Error| {
        error
            .source()
            .map_or_else(|| error.to_string(), ToString::to_string)
    };
    let detail = source_text(&error);
    match error {
        StoreError::Folder { path, .. } => ReasonItem::StateFolder {
            path: path_text(&path),
            detail,
        },
        StoreError::Open { path, .. } => ReasonItem::StateOpen {
            path: path_text(&path),
            detail,
        },
        StoreError::NewerVersion {
            path,
            found,
            supported,
        } => ReasonItem::StateNewer {
            path: path_text(&path),
            found,
            supported,
        },
        StoreError::WalUnavailable { path, mode } => ReasonItem::StateNotShared {
            path: path_text(&path),
            mode,
        },
        StoreError::Migration { path, version, .. } => ReasonItem::StateMigration {
            path: path_text(&path),
            version,
            detail,
        },
        StoreError::Database { path, .. } => ReasonItem::StateDatabase {
            path: path_text(&path),
            detail,
        },
        StoreError::FolderNotUtf8 { folder } => ReasonItem::StateFolderNotText {
            folder: path_text(&folder),
        },
        StoreError::Thread { path, .. } => ReasonItem::StateThread {
            path: path_text(&path),
            detail,
        },
        StoreError::Stopped => ReasonItem::StateStopped,
    }
}

/// Per-person values not saved.
pub fn user_file(error: UserFileError) -> ReasonItem {
    match error {
        UserFileError::InvalidName { name } => ReasonItem::InvalidVariableName { name },
        UserFileError::EmptyValue { name } => ReasonItem::EmptyVariable { name },
        UserFileError::Refused(problem) => file_does_not_load(&problem),
        UserFileError::Io { file, source } => io(&file, &source),
        UserFileError::WouldNotReadBack { file, detail } => ReasonItem::WouldNotReadBack {
            file: path_text(&file),
            detail,
        },
    }
}

/// The values a connection asked for not saved.
pub fn onboarding(error: OnboardingError) -> Reasoned {
    match error {
        OnboardingError::Resolve(error) => resolve(error),
        OnboardingError::Cluster(error) => cluster(error),
        OnboardingError::NotAsked { what } => ReasonItem::NotAsked { what }.into(),
        OnboardingError::Variables(error) => user_file(error).into(),
        OnboardingError::Keychain { source, .. } => keychain(source).into(),
        OnboardingError::NotNamed { entry } => ReasonItem::NotNamedSecret { entry }.into(),
    }
}

/// Agent access not changed.
pub fn agent_access(error: AgentAccessError) -> ReasonItem {
    match error {
        AgentAccessError::UnknownServer(server) => ReasonItem::UnknownServer { server },
        AgentAccessError::UnknownCluster(cluster) => ReasonItem::UnknownCluster { cluster },
        AgentAccessError::NeedsSecondConfirmation {
            server,
            environment,
        } => ReasonItem::NeedsSecondConfirmation {
            server,
            environment: environment.map(Into::into),
        },
        AgentAccessError::ShellsOnAServerOnly { target } => {
            ReasonItem::ShellsOnAServerOnly { target }
        }
        AgentAccessError::ApprovalOnAServerOnly { target } => {
            ReasonItem::ApprovalOnAServerOnly { target }
        }
        AgentAccessError::Write(error) => agents_write(error),
    }
}

/// The person's `ssh/agents.toml` was not written: it does not load, or the system refused it.
/// An AI client's file not read or not written (SSH-300).
pub fn client_file(error: ClientFileError) -> ReasonItem {
    match error {
        ClientFileError::Read { file, source } | ClientFileError::Write { file, source } => {
            io(&file, &source)
        }
        ClientFileError::NotText { file } => ReasonItem::ClientFileNotText {
            file: path_text(&file),
        },
        ClientFileError::DoesNotParse { file, line, column } => ReasonItem::ClientFileMistake {
            file: path_text(&file),
            line: small(line),
            column: small(column),
        },
        ClientFileError::Shape { file, shape } => {
            let file = path_text(&file);
            match shape {
                ClientFileShape::NotSettings => ReasonItem::ClientFileNotSettings { file },
                ClientFileShape::ServersNotATable => ReasonItem::ClientServersNotATable { file },
                ClientFileShape::AnotherEntry => ReasonItem::ClientEntryNotOurs { file },
                ClientFileShape::WrittenAnotherWay => ReasonItem::ClientFileOtherWay { file },
            }
        }
        ClientFileError::Changed { file } => ReasonItem::ClientFileChanged {
            file: path_text(&file),
        },
    }
}

pub fn agents_write(error: spelaionssh_config::AgentsWriteError) -> ReasonItem {
    match error {
        spelaionssh_config::AgentsWriteError::Broken(problem) => file_does_not_load(&problem),
        spelaionssh_config::AgentsWriteError::Io { file, source } => io(&file, &source),
        spelaionssh_config::AgentsWriteError::WaitOutOfRange { seconds } => {
            ReasonItem::WaitOutOfRange {
                seconds,
                shortest: *spelaionssh_config::APPROVAL_WAIT_SECONDS.start(),
                longest: *spelaionssh_config::APPROVAL_WAIT_SECONDS.end(),
            }
        }
    }
}

pub fn figures_write(error: spelaionssh_config::FiguresWriteError) -> ReasonItem {
    match error {
        spelaionssh_config::FiguresWriteError::Broken(problem) => file_does_not_load(&problem),
        spelaionssh_config::FiguresWriteError::Io { file, source } => io(&file, &source),
    }
}

fn container_name_problem(problem: ContainerNameProblem) -> ContainerNameProblemItem {
    match problem {
        ContainerNameProblem::Empty => ContainerNameProblemItem::Empty,
        ContainerNameProblem::TooLong => ContainerNameProblemItem::TooLong,
        ContainerNameProblem::FirstCharacter => ContainerNameProblemItem::FirstCharacter,
        ContainerNameProblem::Characters => ContainerNameProblemItem::Characters,
    }
}

/// A host's containers not listed, changed or opened.
pub fn container(error: ContainerError) -> Reasoned {
    match error {
        ContainerError::Unavailable(unreached) => ReasonItem::HostUnavailable {
            failure: Box::new(unreached.kind().clone().into()),
            said: unreached.said().cloned(),
        }
        .into(),
        ContainerError::Kube(error) => kube(*error),
        ContainerError::NotSsh => ReasonItem::NotSsh.into(),
        ContainerError::UpdateInstalling(_) => ReasonItem::UpdateInstalling.into(),
        ContainerError::NotHere { engine } => ReasonItem::EngineNotHere {
            engine: engine.program().to_owned(),
        }
        .into(),
        ContainerError::MayHaveRun { name } => ReasonItem::MayHaveRun { path: name }.into(),
        ContainerError::NoAnswer { engine } => ReasonItem::EngineNoAnswer {
            engine: engine.program().to_owned(),
            seconds: small64(spelaionssh_core::containers::LOCAL_LIMIT.as_secs()),
        }
        .into(),
        ContainerError::EngineDidNotStart { engine, detail } => ReasonItem::EngineDidNotStart {
            engine: engine.program().to_owned(),
            detail,
        }
        .into(),
        ContainerError::Unresolved(error) => resolve(error),
        ContainerError::NoFreeSession(detail) => ReasonItem::NoFreeSession { detail }.into(),
        ContainerError::InvalidName { name, reason } => ReasonItem::InvalidContainerName {
            name,
            problem: container_name_problem(reason),
        }
        .into(),
        ContainerError::Failed { engine, message } => ReasonItem::EngineSaid {
            engine: engine.program().to_owned(),
            detail: message,
        }
        .into(),
    }
}

fn kube_name(name: KubeName) -> KubeNameItem {
    match name {
        KubeName::Context => KubeNameItem::Context,
        KubeName::Namespace => KubeNameItem::Namespace,
        KubeName::Pod => KubeNameItem::Pod,
        KubeName::Container => KubeNameItem::Container,
        KubeName::Port => KubeNameItem::Port,
        KubeName::Service => KubeNameItem::Service,
        KubeName::Label => KubeNameItem::Label,
        KubeName::LabelValue => KubeNameItem::LabelValue,
        KubeName::SentToHost => KubeNameItem::SentToHost,
    }
}

/// A cluster's listing, or a pod's session, not given.
pub fn kube(error: KubeError) -> Reasoned {
    match error {
        KubeError::NotInstalled { why } => ReasonItem::KubectlMissing {
            why: match why {
                KubectlMissing::NotAProgram { program } => {
                    KubectlMissingItem::NotAProgram { program }
                }
                KubectlMissing::Missing(missing) => KubectlMissingItem::Missing {
                    missing: missing.into(),
                },
                KubectlMissing::NotOnHost => KubectlMissingItem::NotOnHost,
                KubectlMissing::DidNotStart { program, detail } => {
                    KubectlMissingItem::DidNotStart { program, detail }
                }
            },
        }
        .into(),
        KubeError::BadName { what, name } => ReasonItem::KubeBadName {
            what: kube_name(what),
            name,
        }
        .into(),
        KubeError::NotSsh => ReasonItem::NotSsh.into(),
        KubeError::Unresolved(error) => resolve(error),
        KubeError::Unauthorized { message } => {
            ReasonItem::KubeUnauthorized { detail: message }.into()
        }
        KubeError::Forbidden { message } => ReasonItem::KubeForbidden { detail: message }.into(),
        KubeError::Unreachable { message } => {
            ReasonItem::KubeUnreachable { detail: message }.into()
        }
        KubeError::TimedOut => ReasonItem::KubectlTimedOut {
            seconds: small64(spelaionssh_core::kube::LIMIT.as_secs()),
        }
        .into(),
        KubeError::HostUnavailable { unreached } => ReasonItem::HostUnavailable {
            failure: Box::new(unreached.kind().clone().into()),
            said: unreached.said().cloned(),
        }
        .into(),
        KubeError::HostFull { message } => ReasonItem::NoFreeSession { detail: message }.into(),
        KubeError::Container(error) => container(*error),
        KubeError::Failed { message } => ReasonItem::KubectlFailed { detail: message }.into(),
        KubeError::PortForwardOnHost => ReasonItem::PortForwardOnHost.into(),
        KubeError::UpdateInstalling(_) => ReasonItem::UpdateInstalling.into(),
        KubeError::Unreadable { why } => ReasonItem::KubectlUnreadable { detail: why }.into(),
        KubeError::NoWorkload {
            kind,
            name,
            namespace,
        } => ReasonItem::NoWorkload {
            workload: kind.to_string(),
            name,
            namespace,
        }
        .into(),
    }
}

/// A session not put in an input group. A server that asks first is a variant of its own.
pub fn group(error: GroupError) -> Reasoned {
    match error {
        GroupError::NoSession(session) => ReasonItem::SessionGone {
            session: small64(session),
        }
        .into(),
        GroupError::NoGroup(group) => ReasonItem::GroupGone {
            group: small64(group),
        }
        .into(),
        GroupError::MustAsk { name } => Reasoned::Own(CommandError::GroupMustAsk { name }),
    }
}

/// A workload's pods not opened together.
pub fn open_all(error: OpenAllError) -> Reasoned {
    match error {
        OpenAllError::NoPods => ReasonItem::NoPods.into(),
        OpenAllError::Kube(error) => kube(error),
        OpenAllError::Group(error) => group(error),
    }
}

fn person_action(action: PersonAction) -> PersonActionItem {
    match action {
        PersonAction::AcceptKey => PersonActionItem::AcceptKey,
        PersonAction::GiveSecret => PersonActionItem::GiveSecret,
        PersonAction::CheckKey => PersonActionItem::CheckKey,
    }
}

/// A file operation that did not happen. A container without a shell, or without a program
/// this needs, is a variant of its own.
pub fn files(error: FilesError) -> Reasoned {
    match error {
        FilesError::NoShellInContainer { container } => {
            Reasoned::Own(CommandError::ContainerNoShell { container })
        }
        FilesError::ContainerLacks { container, program } => {
            Reasoned::Own(CommandError::ContainerLacks {
                container,
                program: program.to_owned(),
            })
        }
        FilesError::NotSsh => ReasonItem::NotSsh.into(),
        FilesError::UpdateInstalling(_) => ReasonItem::UpdateInstalling.into(),
        FilesError::Unavailable(unreached) => ReasonItem::FilesUnavailable {
            failure: Box::new(unreached.kind().clone().into()),
            said: unreached.said().cloned(),
        }
        .into(),
        FilesError::Unresolved(error) => resolve(error),
        FilesError::NeedsPerson { unreached, action } => ReasonItem::FilesNeedPerson {
            action: person_action(action),
            failure: Box::new(unreached.kind().clone().into()),
        }
        .into(),
        FilesError::NoFreeSession(detail) => ReasonItem::NoFreeSession { detail }.into(),
        FilesError::NoSftp(detail) => ReasonItem::NoSftp { detail }.into(),
        FilesError::StartLost { server } => ReasonItem::SftpStartLost { server }.into(),
        FilesError::StartClosed { server } => ReasonItem::SftpStartClosed { server }.into(),
        FilesError::NoSuchFile { path } => ReasonItem::NoSuchFile { path }.into(),
        FilesError::PermissionDenied { path } => ReasonItem::PermissionDenied { path }.into(),
        FilesError::Failed { path, message } => ReasonItem::FileFailed {
            path,
            detail: message,
        }
        .into(),
        FilesError::NotARegularFile { path, .. } => ReasonItem::NotARegularFile { path }.into(),
        FilesError::UploadNotProtected { path } => ReasonItem::UploadNotProtected { path }.into(),
        FilesError::StartupFileNotLogin { file } => ReasonItem::StartupFileNotLogin { file }.into(),
        FilesError::UnsafeName { folder, name } => ReasonItem::UnsafeName { folder, name }.into(),
        FilesError::TimedOut { path } => ReasonItem::FileTimedOut { path }.into(),
        FilesError::MayHaveRun { path } => ReasonItem::MayHaveRun { path }.into(),
        FilesError::Local { path, message } => ReasonItem::Io {
            file: path,
            detail: message,
        }
        .into(),
        FilesError::ConnectionLost { path, server } => {
            ReasonItem::ConnectionLost { path, server }.into()
        }
        FilesError::ChannelClosed { path, server } => {
            ReasonItem::ChannelClosed { path, server }.into()
        }
        FilesError::UnknownNameEncoding(encoding) => {
            ReasonItem::UnknownNameEncoding { encoding }.into()
        }
        FilesError::NotInNameEncoding { name, encoding } => {
            ReasonItem::NotInNameEncoding { name, encoding }.into()
        }
    }
}

/// A folder of this computer not listed.
pub fn local_files(error: LocalFilesError) -> ReasonItem {
    match error {
        LocalFilesError::NotAFolder { path } => ReasonItem::NotAFolder { path },
        LocalFilesError::Unreadable { path, message } => ReasonItem::Io {
            file: path,
            detail: message,
        },
    }
}

/// A personal item's file, or why it cannot be one.
fn transfer_file(error: TransferFileError) -> ReasonItem {
    match error {
        TransferFileError::InvalidName { name, reason } => ReasonItem::InvalidItemName {
            name,
            problem: reason.into(),
        },
        TransferFileError::DoesNotLoad(problem) => file_does_not_load(&problem),
        TransferFileError::Unserializable { detail } | TransferFileError::Step { detail } => {
            ReasonItem::ItemNotWritten { detail }
        }
        // Of one item of an import, which says it in its own outcome.
        error @ (TransferFileError::Taken { .. } | TransferFileError::NotThere { .. }) => {
            ReasonItem::ItemNotWritten {
                detail: error.to_string(),
            }
        }
        TransferFileError::Agents(error) => agents_write(error),
        TransferFileError::Io { file, source } => io(&file, &source),
    }
}

/// An export or an import that did not happen.
pub fn transfer(error: TransferError) -> ReasonItem {
    match error {
        TransferError::Sealed(error) => match error {
            SealError::WrongPassphraseOrChanged => ReasonItem::WrongPassphraseOrChanged,
            SealError::NotOurs => ReasonItem::NotOurs,
            SealError::TooLarge => ReasonItem::TooLarge,
            SealError::PassphraseTooShort => ReasonItem::PassphraseTooShort {
                min: small(spelaionssh_core::transfer::MIN_PASSPHRASE_CHARS),
            },
            SealError::Crypto(detail) => ReasonItem::EncryptionFailed { detail },
        },
        TransferError::PassphrasesDiffer => ReasonItem::PassphrasesDiffer,
        TransferError::Files(error) => transfer_file(error),
        TransferError::Keychain(error) => keychain(error),
        TransferError::Io { file, source } => io(&file, &source),
    }
}

/// A program of this machine that is not on it.
pub fn program_missing(missing: ProgramMissing) -> ReasonItem {
    match missing {
        ProgramMissing::NoFile { program } => ReasonItem::ProgramNotFile { program },
        ProgramMissing::NotOnPath { program } => ReasonItem::ProgramNotOnPath { program },
    }
}

/// The person's editor that did not open an edit's copy.
pub fn editor(error: spelaionssh_core::edits::EditorError) -> ReasonItem {
    match error {
        spelaionssh_core::edits::EditorError::Missing(missing) => program_missing(missing),
        spelaionssh_core::edits::EditorError::DidNotStart { program, detail } => {
            ReasonItem::ProgramDidNotStart { program, detail }
        }
        spelaionssh_core::edits::EditorError::NoTextEditor { looked_for } => {
            ReasonItem::NoTextEditor {
                editors: looked_for,
            }
        }
    }
}

/// A tool that did not start.
pub fn start_tool(error: StartToolError) -> Reasoned {
    match error {
        StartToolError::Resolve(error) => resolve(error),
        StartToolError::NoTool { server, name } => ReasonItem::NoTool { server, name }.into(),
        StartToolError::NotSetUp { name } => ReasonItem::ToolNotSetUp { name }.into(),
        StartToolError::Program(missing) => program_missing(missing).into(),
        StartToolError::NoPort { name } => ReasonItem::ToolNoPort { name }.into(),
        StartToolError::Secrets(error) => ReasonItem::SecretsNotRead {
            problem: error.failure().into(),
        }
        .into(),
        StartToolError::SecretsStopped => ReasonItem::SecretsStopped.into(),
        StartToolError::NoHops => ReasonItem::RouteNoHops.into(),
    }
}

/// A forward refused before it started.
pub fn open_forward(error: OpenForwardError) -> Reasoned {
    match error {
        OpenForwardError::Kubernetes => ReasonItem::KubernetesForward.into(),
        OpenForwardError::Resolve(error) => resolve(error),
        OpenForwardError::Secrets(error) => ReasonItem::SecretsNotRead {
            problem: error.failure().into(),
        }
        .into(),
        OpenForwardError::SecretsStopped => ReasonItem::SecretsStopped.into(),
        OpenForwardError::Telnet => ReasonItem::NotSsh.into(),
        OpenForwardError::UpdateInstalling(_) => ReasonItem::UpdateInstalling.into(),
    }
}

/// What was typed in quick connect, that is not a server.
pub fn quick(error: QuickError) -> ReasonItem {
    match error {
        QuickError::Empty => ReasonItem::QuickEmpty,
        QuickError::Scheme(scheme) => ReasonItem::QuickScheme { scheme },
        QuickError::NoUser(host) => ReasonItem::QuickNoUser { host },
        QuickError::TelnetUser => ReasonItem::QuickTelnetUser,
        QuickError::NoHost => ReasonItem::QuickNoHost,
        QuickError::Port(port) => ReasonItem::QuickPort { port },
        QuickError::Host => ReasonItem::QuickHost,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use spelaionssh_config::{ConnectionId, ConnectionKey, IdProblem};
    use spelaionssh_core::containers::ContainerEngine;
    use spelaionssh_core::under_way::UpdateInstalling;

    use super::*;

    const SYSTEM: &str = "Access is denied. (os error 5)";

    fn io_error() -> std::io::Error {
        std::io::Error::other(SYSTEM)
    }

    fn file() -> PathBuf {
        PathBuf::from("/p/ssh/settings.toml")
    }

    fn root() -> FolderRoot {
        FolderRoot::new(PathBuf::from("/teams/ops"))
    }

    fn key(id: &str) -> ConnectionKey {
        ConnectionKey {
            folder: None,
            id: ConnectionId::new(id),
        }
    }

    fn problem() -> spelaionssh_config::FileProblem {
        spelaionssh_config::FileProblem {
            file: file(),
            line: Some(3),
            column: Some(1),
            message: "unknown field `colour`".into(),
            kind: spelaionssh_config::ProblemKind::Invalid,
            reason: Box::new(spelaionssh_config::ProblemReason::UnknownField {
                field: "colour".into(),
            }),
        }
    }

    fn reason(reasoned: Reasoned) -> ReasonItem {
        match reasoned {
            Reasoned::Reason(reason) => reason,
            Reasoned::Own(error) => panic!("a variant of its own: {error:?}"),
        }
    }

    fn own(reasoned: Reasoned) -> CommandError {
        match reasoned {
            Reasoned::Own(error) => error,
            Reasoned::Reason(reason) => panic!("a reason: {reason:?}"),
        }
    }

    /// Every text the page receives in `reason`.
    fn texts(reason: &ReasonItem) -> Vec<String> {
        fn walk(value: &serde_json::Value, into: &mut Vec<String>) {
            match value {
                serde_json::Value::String(text) => into.push(text.clone()),
                serde_json::Value::Array(items) => items.iter().for_each(|item| walk(item, into)),
                serde_json::Value::Object(fields) => fields.values().for_each(|v| walk(v, into)),
                serde_json::Value::Null
                | serde_json::Value::Bool(_)
                | serde_json::Value::Number(_) => {}
            }
        }
        let mut into = Vec::new();
        walk(&serde_json::to_value(reason).unwrap(), &mut into);
        into
    }

    /// `reason` holds none of `english`, the source's sentence: only values, and what the
    /// system said.
    fn no_sentence(reason: &ReasonItem, english: &str) {
        for text in texts(reason) {
            assert_ne!(text, english, "{reason:?} carries the English sentence");
            assert!(
                text == SYSTEM || !text.contains(' ') || text.contains('/'),
                "{reason:?} carries a sentence: {text:?}"
            );
        }
    }

    #[test]
    fn a_connection_that_does_not_resolve_is_a_reason_or_its_own_variant() {
        let english = ResolveError::MissingVariables {
            names: vec!["user.name".into()],
        }
        .to_string();
        let missing = reason(resolve(ResolveError::MissingVariables {
            names: vec!["user.name".into()],
        }));
        assert_eq!(
            missing,
            ReasonItem::MissingVariables {
                names: vec!["user.name".into()]
            }
        );
        no_sentence(&missing, &english);
        assert_eq!(
            reason(resolve(ResolveError::LocalShell {
                key: key("shells/pwsh")
            })),
            ReasonItem::LocalShellNotServer {
                connection: "shells/pwsh".into()
            }
        );
        assert_eq!(
            own(resolve(ResolveError::NotFound { key: key("web") })),
            CommandError::NotFound
        );
        assert_eq!(
            own(resolve(ResolveError::Untrusted { folder: root() })),
            CommandError::TeamFolderUntrusted {
                folder: root_text(&root())
            }
        );
        assert_eq!(
            own(resolve(ResolveError::Unreachable { folder: root() })),
            CommandError::TeamFolderUnreachable {
                folder: root_text(&root())
            }
        );
        assert_eq!(
            own(resolve(ResolveError::NeedsReview {
                key: ConnectionKey {
                    folder: Some(root()),
                    id: ConnectionId::new("web")
                },
                changes: Vec::new()
            })),
            CommandError::TeamFolderChanged {
                folder: root_text(&root())
            }
        );
    }

    /// A connection's validation (SSH-236): its file, each problem with its field and the
    /// folder file a value came from, never the configuration's sentence.
    #[test]
    fn an_invalid_connection_is_its_problems_with_their_values() {
        use spelaionssh_config::{
            ConnectionProblem, Field, InvalidConnection, SecretReferenceProblem, ServerProblem,
        };
        let error = ResolveError::Invalid {
            key: key("web"),
            problem: InvalidConnection::Problems {
                file: PathBuf::from("/p/servers/web.toml"),
                problems: vec![
                    ConnectionProblem {
                        field: Some(Field::Port),
                        from: None,
                        problem: ServerProblem::Zero { field: Field::Port },
                    },
                    ConnectionProblem {
                        field: Some(Field::Password),
                        from: Some(PathBuf::from("/p/servers/_defaults.toml")),
                        problem: ServerProblem::Password(SecretReferenceProblem::Vault),
                    },
                ],
            },
        };
        let english = error.to_string();
        let got = reason(resolve(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::InvalidConnection {
                connection: "web".into(),
                problem: InvalidConnectionItem::Problems {
                    file: "/p/servers/web.toml".into(),
                    problems: vec![
                        crate::invalid::ConnectionProblemItem {
                            problem: crate::invalid::ServerProblemItem::Zero {
                                field: "port".into()
                            },
                            from: None,
                        },
                        crate::invalid::ConnectionProblemItem {
                            problem: crate::invalid::ServerProblemItem::Password {
                                problem: crate::invalid::SecretReferenceProblemItem::Vault
                            },
                            from: Some("/p/servers/_defaults.toml".into()),
                        },
                    ],
                },
            }
        );

        // A local shell's program that is not on this machine: the program, as written.
        let error = ResolveError::Invalid {
            key: key("pwsh"),
            problem: InvalidConnection::ProgramNotOnPath {
                program: "pwsh".into(),
            },
        };
        let english = error.to_string();
        let got = reason(resolve(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::InvalidConnection {
                connection: "pwsh".into(),
                problem: InvalidConnectionItem::ProgramNotOnPath {
                    program: "pwsh".into()
                },
            }
        );
    }

    /// A cluster entry that is not valid (SSH-250): each problem typed, with its values, and
    /// no sentence of the configuration's.
    #[test]
    fn an_invalid_cluster_entry_is_its_problems() {
        use crate::invalid::{ClusterProblemItem, InvalidClusterItem};
        use spelaionssh_config::{ClusterKey, ClusterProblem, IdProblem, InvalidCluster};
        let error = ClusterError::Invalid {
            key: ClusterKey::personal("panes"),
            problem: InvalidCluster::Problems {
                file: PathBuf::from("/p/clusters/panes.toml"),
                problems: vec![
                    ClusterProblem::Namespace {
                        namespace: "--all-namespaces".into(),
                    },
                    ClusterProblem::ServerId {
                        id: "../servers/kubehost".into(),
                        reason: IdProblem::DotName,
                    },
                    ClusterProblem::NoSuchServer {
                        id: "elsewhere".into(),
                        team: true,
                    },
                    ClusterProblem::EnvUnknown {
                        label: "staging-ish".into(),
                        id: "staging-ish".into(),
                        known: vec!["prod".into(), "test".into()],
                    },
                ],
            },
        };
        let english = error.to_string();
        let got = reason(cluster(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::InvalidCluster {
                cluster: "panes".into(),
                problem: InvalidClusterItem::Problems {
                    file: "/p/clusters/panes.toml".into(),
                    problems: vec![
                        ClusterProblemItem::Namespace {
                            namespace: "--all-namespaces".into()
                        },
                        ClusterProblemItem::ServerId {
                            id: "../servers/kubehost".into(),
                            reason: IdProblemItem::DotName,
                        },
                        ClusterProblemItem::NoSuchServer {
                            id: "elsewhere".into(),
                            team: true,
                        },
                        ClusterProblemItem::EnvUnknown {
                            label: "staging-ish".into(),
                            id: "staging-ish".into(),
                            known: vec!["prod".into(), "test".into()],
                        },
                    ],
                },
            }
        );
    }

    /// A network profile's route, its validation, the tools, a scheme and a snippet: typed
    /// problems with their values.
    #[test]
    fn profiles_tools_schemes_and_snippets_are_their_problems() {
        use spelaionssh_config::{
            BeforeProblem, BeforeText, InvalidProfile, ProfileProblem, RouteProblem, SchemeProblem,
            SnippetFileError, SnippetProblem, ToolsProblem,
        };
        let error = ProfileResolveError::Invalid {
            problem: InvalidProfile::Route {
                file: PathBuf::from("/p/ssh/networks/vpn.toml"),
                problems: vec![
                    RouteProblem::ProgramBeforeInTeamFolder {
                        program: "tailscale".into(),
                    },
                    RouteProblem::HopNoHost { hop: 2 },
                ],
            },
        };
        let english = error.to_string();
        let got = profile_resolve(error);
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::InvalidProfile {
                problem: InvalidProfileItem::Route {
                    file: "/p/ssh/networks/vpn.toml".into(),
                    problems: vec![
                        crate::invalid::RouteProblemItem::ProgramBeforeInTeamFolder {
                            program: "tailscale".into(),
                        },
                        crate::invalid::RouteProblemItem::HopNoHost { hop: 2 },
                    ],
                }
            }
        );

        let error = ProfileError::Invalid(ProfileProblem::KeepaliveCount { max: 100 });
        let english = error.to_string();
        let got = reason(profile(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::ProfileNotValid {
                problem: ProfileProblemItem::KeepaliveCount { max: 100 }
            }
        );

        let error =
            ProfileError::Invalid(ProfileProblem::Before(BeforeProblem::HiddenCharacters {
                text: BeforeText::Args,
            }));
        let english = error.to_string();
        let got = reason(profile(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::ProfileNotValid {
                problem: ProfileProblemItem::Before {
                    problem: crate::invalid::BeforeProblemItem::HiddenCharacters {
                        text: crate::invalid::BeforeTextItem::Args
                    }
                }
            }
        );

        let error = ToolsWriteError::Invalid(ToolsProblem::DefinedTwice {
            name: "winscp".into(),
        });
        let english = error.to_string();
        let got = tools_write(error);
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::InvalidTools {
                problem: ToolsProblemItem::DefinedTwice {
                    name: "winscp".into()
                }
            }
        );

        let error = SchemeError::Invalid(SchemeProblem::NotAColor {
            field: "background".into(),
            color: "#12345".into(),
        });
        let english = error.to_string();
        let got = scheme(error);
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::InvalidScheme {
                problem: SchemeProblemItem::NotAColor {
                    field: "background".into(),
                    color: "#12345".into()
                }
            }
        );

        let error = SnippetFileError::Invalid(SnippetProblem::LineNotAVariable {
            name: "HOME".into(),
        });
        let english = error.to_string();
        let got = snippet_file(error);
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::InvalidSnippet {
                problem: SnippetProblemItem::LineNotAVariable {
                    name: "HOME".into()
                }
            }
        );
    }

    /// A password not read: whose, which program, how it failed in the system's words, and
    /// what it wrote to its error output; never the core's sentence nor a value.
    #[test]
    fn a_password_not_read_is_whose_and_how() {
        use spelaionssh_core::secrets::{
            ProgramFailure, ProgramHow, SecretError, SecretProgram, SecretWhose,
        };
        let error = SecretError::Program {
            whose: SecretWhose::Hop {
                number: 2,
                host: "bastion".into(),
            },
            place: SecretProgram::Command,
            failure: ProgramFailure {
                how: ProgramHow::Exited {
                    program: "sh".into(),
                    status: SYSTEM.into(),
                },
                error_output: Some(SYSTEM.into()),
            },
        };
        let expected = ReasonItem::SecretsNotRead {
            problem: SecretFailureItem::Program {
                whose: crate::failures::SecretWhoseItem::Hop {
                    number: 2,
                    host: "bastion".into(),
                },
                program: crate::failures::SecretProgramItem::Command,
                how: crate::failures::ProgramHowItem::Exited {
                    program: "sh".into(),
                    status: SYSTEM.into(),
                },
                output: Some(SYSTEM.into()),
            },
        };
        let english = error.for_person();
        let got = reason(check(CheckError::Secrets(error.clone())));
        no_sentence(&got, &english);
        assert_eq!(got, expected);
        assert_eq!(
            reason(start_tool(StartToolError::Secrets(error.clone()))),
            expected
        );
        assert_eq!(
            reason(open_forward(OpenForwardError::Secrets(error))),
            expected
        );
        assert_eq!(
            reason(check(CheckError::SecretsStopped)),
            ReasonItem::SecretsStopped
        );
    }

    /// A key file: its path, and the key library's or the system's words.
    #[test]
    fn a_key_that_gives_no_key_is_its_path_and_why() {
        let error = KeyFileError::NeedsPassphrase {
            path: "/p/.ssh/id_ed25519".into(),
        };
        let english = error.to_string();
        let got = key_file(error);
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::KeyNeedsPassphrase {
                path: "/p/.ssh/id_ed25519".into()
            }
        );
        let error = KeyFileError::NotAPublicKey {
            detail: SYSTEM.into(),
        };
        let english = error.to_string();
        let got = key_file(error);
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::NotAPublicKey {
                detail: SYSTEM.into()
            }
        );

        let error = AgentError::Key(spelaionssh_core::KeyProblem::WrongPassphrase {
            path: PathBuf::from("/p/.ssh/id_rsa"),
            asked: 3,
        });
        let english = error.to_string();
        let got = reason(agent(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::KeyUnreadable {
                problem: KeyFailureItem::WrongPassphrase {
                    path: "/p/.ssh/id_rsa".into(),
                    asked: 3
                }
            }
        );
    }

    /// A host or a server not reached for its containers, its pods or its files: why, as a
    /// session's failure kind, never the core's sentence.
    #[test]
    fn a_host_not_reached_is_its_failure_kind() {
        let closing = spelaionssh_core::Unreached::closing();
        let english = closing.to_string();
        let cases = [
            reason(container(ContainerError::Unavailable(closing.clone()))),
            reason(kube(KubeError::HostUnavailable {
                unreached: closing.clone(),
            })),
        ];
        for got in cases {
            no_sentence(&got, &english);
            assert_eq!(
                got,
                ReasonItem::HostUnavailable {
                    failure: Box::new(FailureKindItem::CoreClosing),
                    said: None
                }
            );
        }
        let got = reason(files(FilesError::Unavailable(closing.clone())));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::FilesUnavailable {
                failure: Box::new(FailureKindItem::CoreClosing),
                said: None
            }
        );
        let got = reason(files(FilesError::NeedsPerson {
            unreached: closing,
            action: PersonAction::CheckKey,
        }));
        assert_eq!(
            got,
            ReasonItem::FilesNeedPerson {
                action: PersonActionItem::CheckKey,
                failure: Box::new(FailureKindItem::CoreClosing),
            }
        );
        assert_eq!(
            reason(files(FilesError::Unresolved(
                ResolveError::MissingVariables {
                    names: vec!["user.name".into()]
                }
            ))),
            ReasonItem::MissingVariables {
                names: vec!["user.name".into()]
            }
        );
        assert_eq!(
            reason(kube(KubeError::HostFull {
                message: SYSTEM.into()
            })),
            ReasonItem::NoFreeSession {
                detail: SYSTEM.into()
            }
        );
        assert_eq!(
            reason(kube(KubeError::Container(Box::new(ContainerError::NotSsh)))),
            ReasonItem::NotSsh
        );
    }

    /// `kubectl` not run: the program as written, or that the host has none.
    #[test]
    fn kubectl_missing_is_which_program_and_where() {
        use spelaionssh_core::kube::KubectlMissing;
        let error = KubeError::NotInstalled {
            why: KubectlMissing::Missing(ProgramMissing::NotOnPath {
                program: "kubectl".into(),
            }),
        };
        let english = error.to_string();
        let got = reason(kube(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::KubectlMissing {
                why: KubectlMissingItem::Missing {
                    missing: ProgramMissingItem::NotOnPath {
                        program: "kubectl".into()
                    }
                }
            }
        );
        let error = KubeError::NotInstalled {
            why: KubectlMissing::NotOnHost,
        };
        let english = error.to_string();
        let got = reason(kube(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::KubectlMissing {
                why: KubectlMissingItem::NotOnHost
            }
        );
        let error = KubeError::NotInstalled {
            why: KubectlMissing::NotAProgram {
                program: "C:/tools".into(),
            },
        };
        let english = error.to_string();
        let got = reason(kube(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::KubectlMissing {
                why: KubectlMissingItem::NotAProgram {
                    program: "C:/tools".into()
                }
            }
        );
        // Through a container's error, as the pods' files reach it: the same reason.
        let error = ContainerError::Kube(Box::new(KubeError::NotInstalled {
            why: KubectlMissing::DidNotStart {
                program: "/usr/bin/kubectl".into(),
                detail: SYSTEM.into(),
            },
        }));
        let english = error.to_string();
        let got = reason(container(error));
        no_sentence(&got, &english);
        assert_eq!(
            got,
            ReasonItem::KubectlMissing {
                why: KubectlMissingItem::DidNotStart {
                    program: "/usr/bin/kubectl".into(),
                    detail: SYSTEM.into()
                }
            }
        );
    }

    /// An exported item's file that does not load is the file's problem; one that cannot be
    /// written, the TOML writer's words.
    #[test]
    fn an_item_that_does_not_load_is_its_file_problem() {
        assert_eq!(
            transfer(TransferError::Files(TransferFileError::DoesNotLoad(
                Box::new(problem())
            ))),
            file_does_not_load(&problem())
        );
        assert_eq!(
            transfer(TransferError::Files(TransferFileError::Unserializable {
                detail: SYSTEM.into()
            })),
            ReasonItem::ItemNotWritten {
                detail: SYSTEM.into()
            }
        );
    }

    #[test]
    fn folders_and_trust_are_reasons_with_their_values() {
        let cases = [
            (
                open_folder(OpenFolderError::NotTeamFolder {
                    path: PathBuf::from("/repo"),
                }),
                ReasonItem::NotTeamFolder {
                    path: path_text(std::path::Path::new("/repo")),
                },
            ),
            (
                open_folder(OpenFolderError::Unreachable {
                    path: PathBuf::from("/share"),
                    source: io_error(),
                }),
                ReasonItem::FolderUnreachable {
                    path: path_text(std::path::Path::new("/share")),
                    detail: SYSTEM.into(),
                },
            ),
            (
                open_folder(OpenFolderError::Refused(problem())),
                ReasonItem::FileDoesNotLoad {
                    problem: FileProblemItem::from(&problem()),
                },
            ),
            (
                open_folder(OpenFolderError::NotOpen { root: root() }),
                ReasonItem::FolderNotOpen {
                    folder: root_text(&root()),
                },
            ),
            (
                open_folder(OpenFolderError::Io {
                    file: file(),
                    source: io_error(),
                }),
                ReasonItem::Io {
                    file: path_text(&file()),
                    detail: SYSTEM.into(),
                },
            ),
            (
                reason(trust(TrustError::NotOpen(root()))),
                ReasonItem::FolderNotOpen {
                    folder: root_text(&root()),
                },
            ),
            (
                reason(trust(TrustError::Refused(problem()))),
                ReasonItem::FileDoesNotLoad {
                    problem: FileProblemItem::from(&problem()),
                },
            ),
        ];
        for (got, expected) in cases {
            no_sentence(&got, "");
            assert_eq!(got, expected);
        }
        assert_eq!(
            own(trust(TrustError::NotTrusted(root()))),
            CommandError::TeamFolderUntrusted {
                folder: root_text(&root())
            }
        );
        assert_eq!(
            own(trust(TrustError::ChangedSinceShown {
                item: "servers/web.toml".into()
            })),
            CommandError::ChangedSinceShown {
                item: "servers/web.toml".into()
            }
        );
    }

    #[test]
    fn a_password_of_another_server_names_whose_it_is_and_why_it_is_there() {
        let left = |place| {
            reason(profile_change(ProfileChangeError::PasswordLeft {
                name: "bastion".into(),
                place,
                source: KeychainError::Unavailable,
            }))
        };
        let why = || Box::new(ReasonItem::KeychainUnavailable);
        assert_eq!(
            left(PasswordPlace::Hop(1)),
            ReasonItem::HopPasswordLeft {
                number: 2,
                why: why()
            }
        );
        assert_eq!(
            left(PasswordPlace::Proxy),
            ReasonItem::ProxyPasswordLeft { why: why() }
        );
        assert_eq!(
            reason(profile_change(ProfileChangeError::Changed {
                name: "bastion".into()
            })),
            ReasonItem::ProfileChanged {
                name: "bastion".into()
            }
        );
    }

    #[test]
    fn a_profile_not_saved_names_it_with_its_values() {
        let english = ProfileError::InUse {
            name: "bastion".into(),
            servers: vec!["web".into(), "db".into()],
        }
        .to_string();
        let in_use = reason(profile(ProfileError::InUse {
            name: "bastion".into(),
            servers: vec!["web".into(), "db".into()],
        }));
        assert_eq!(
            in_use,
            ReasonItem::ProfileInUse {
                name: "bastion".into(),
                servers: vec!["web".into(), "db".into()]
            }
        );
        no_sentence(&in_use, &english);
        assert_eq!(
            reason(profile(ProfileError::InvalidName {
                name: "con".into(),
                reason: IdProblem::Reserved
            })),
            ReasonItem::InvalidProfileName {
                name: "con".into(),
                problem: IdProblemItem::Reserved
            }
        );
        assert_eq!(
            reason(profile(ProfileError::WouldNotReadBack {
                file: file(),
                detail: "expected `=`".into()
            })),
            ReasonItem::WouldNotReadBack {
                file: path_text(&file()),
                detail: "expected `=`".into()
            }
        );
        assert_eq!(
            own(profile(ProfileError::NotFound {
                name: "bastion".into()
            })),
            CommandError::NotFound
        );
        assert_eq!(
            profile_resolve(ProfileResolveError::NotFound {
                name: "bastion".into()
            }),
            ReasonItem::NoProfile {
                name: "bastion".into()
            }
        );
        assert_eq!(
            reason(check(CheckError::Profile(
                ProfileResolveError::MissingVariables {
                    names: vec!["user.name".into()]
                }
            ))),
            ReasonItem::MissingVariables {
                names: vec!["user.name".into()]
            }
        );
    }

    #[test]
    fn a_setting_it_cannot_have_is_its_own_variant_with_the_value() {
        let invalid = spelaionssh_config::InvalidSetting {
            field: "terminal.font_size",
            problem: SettingProblem::FontSize { found: 99 },
        };
        assert_eq!(
            own(settings(SettingsError::Invalid(invalid))),
            CommandError::InvalidSetting {
                field: "terminal.font_size".into(),
                reason: SettingProblemItem::FontSize { found: 99 }
            }
        );
        assert_eq!(
            setting_problem(SettingProblem::Shortcut {
                command: "command_palette".into(),
                problem: ShortcutProblem::NeedsCtrlOrAlt { keys: "P".into() }
            }),
            SettingProblemItem::Shortcut {
                command: "command_palette".into(),
                problem: ShortcutProblemItem::NeedsCtrlOrAlt { keys: "P".into() }
            }
        );
        assert_eq!(
            setting_problem(SettingProblem::UnknownLogPlaceholder {
                placeholder: "{user}".into(),
                known: vec!["{name}".into(), "{host}".into()]
            }),
            SettingProblemItem::UnknownLogPlaceholder {
                placeholder: "{user}".into(),
                known: vec!["{name}".into(), "{host}".into()]
            }
        );
        assert_eq!(
            reason(settings(SettingsError::Io {
                file: file(),
                source: io_error()
            })),
            ReasonItem::Io {
                file: path_text(&file()),
                detail: SYSTEM.into()
            }
        );
    }

    #[test]
    fn keys_and_their_files_name_the_path() {
        let cases = [
            (added_keys(AddedKeysError::Empty), ReasonItem::KeyPathEmpty),
            (
                key_file(KeyFileError::Exists {
                    path: "/h/.ssh/id_ed25519".into(),
                }),
                ReasonItem::KeyExists {
                    path: "/h/.ssh/id_ed25519".into(),
                },
            ),
            (
                key_file(KeyFileError::NotForPutty {
                    algorithm: "ssh-mldsa44-ed25519".into(),
                }),
                ReasonItem::KeyNotForPutty {
                    algorithm: "ssh-mldsa44-ed25519".into(),
                },
            ),
            (
                key_file(KeyFileError::WrongPassphrase {
                    path: "/h/.ssh/id_ed25519".into(),
                }),
                ReasonItem::KeyWrongPassphrase {
                    path: "/h/.ssh/id_ed25519".into(),
                },
            ),
            (
                key_file(KeyFileError::NotReadBack {
                    path: "/h/.ssh/id_ed25519".into(),
                }),
                ReasonItem::KeyNotReadBack {
                    path: "/h/.ssh/id_ed25519".into(),
                },
            ),
            (
                key_file(KeyFileError::Io {
                    path: "/h/.ssh/id_ed25519".into(),
                    message: SYSTEM.into(),
                }),
                ReasonItem::Io {
                    file: "/h/.ssh/id_ed25519".into(),
                    detail: SYSTEM.into(),
                },
            ),
            (
                reason(agent(AgentError::NotHere {
                    agent: spelaionssh_core::AgentKind::Pageant,
                })),
                ReasonItem::AgentNotHere {
                    agent: AgentKindItem::Pageant,
                },
            ),
            (
                reason(agent(AgentError::CannotHoldHybrid {
                    agent: spelaionssh_core::AgentKind::Pageant,
                    algorithm: "ssh-mldsa44-ed25519".into(),
                })),
                ReasonItem::AgentCannotHoldHybrid {
                    agent: AgentKindItem::Pageant,
                    algorithm: "ssh-mldsa44-ed25519".into(),
                },
            ),
            (
                reason(agent(AgentError::Refused {
                    agent: spelaionssh_core::AgentKind::OpenSsh,
                    message: "agent refused operation".into(),
                })),
                ReasonItem::AgentRefused {
                    agent: AgentKindItem::OpenSsh,
                    detail: "agent refused operation".into(),
                },
            ),
            (
                keychain(KeychainError::Unavailable),
                ReasonItem::KeychainUnavailable,
            ),
            (
                keychain(KeychainError::NotKept {
                    entry: "spelaionssh/web".into(),
                }),
                ReasonItem::KeychainNotKept {
                    entry: "spelaionssh/web".into(),
                },
            ),
        ];
        for (got, expected) in cases {
            assert_eq!(got, expected);
        }
        assert_eq!(
            own(agent(AgentError::Cancelled)),
            CommandError::PromptCancelled
        );
    }

    #[test]
    fn known_hosts_problems_are_typed() {
        assert_eq!(
            known_hosts(KnownHostsError::NotThere {
                file: PathBuf::from("/p/known_hosts"),
                line: 7
            }),
            ReasonItem::HostLineGone {
                file: path_text(std::path::Path::new("/p/known_hosts")),
                line: 7
            }
        );
        assert_eq!(
            known_hosts(KnownHostsError::InvalidHosts(HostsProblem::Space)),
            ReasonItem::InvalidHosts {
                problem: HostsProblemItem::Space
            }
        );
        assert_eq!(
            known_hosts(KnownHostsError::InvalidKey(
                AuthorityKeyProblem::Certificate
            )),
            ReasonItem::InvalidAuthorityKey {
                problem: AuthorityKeyProblemItem::Certificate
            }
        );
    }

    #[test]
    fn schemes_tools_and_values_are_typed() {
        let cases = [
            (
                scheme(SchemeError::Builtin("dark".into())),
                ReasonItem::BuiltInScheme { id: "dark".into() },
            ),
            (
                scheme(SchemeError::InvalidId("a b".into())),
                ReasonItem::InvalidSchemeId { id: "a b".into() },
            ),
            (
                scheme(SchemeError::NotFound("mine".into())),
                ReasonItem::NoScheme { id: "mine".into() },
            ),
            (
                tools_write(ToolsWriteError::Broken(problem())),
                ReasonItem::FileDoesNotLoad {
                    problem: FileProblemItem::from(&problem()),
                },
            ),
            (
                user_file(UserFileError::EmptyValue {
                    name: "name".into(),
                }),
                ReasonItem::EmptyVariable {
                    name: "name".into(),
                },
            ),
            (
                reason(onboarding(OnboardingError::NotNamed {
                    entry: "spelaionssh/x".into(),
                })),
                ReasonItem::NotNamedSecret {
                    entry: "spelaionssh/x".into(),
                },
            ),
            (
                agent_access(AgentAccessError::UnknownServer("web".into())),
                ReasonItem::UnknownServer {
                    server: "web".into(),
                },
            ),
            (
                agent_access(AgentAccessError::UnknownCluster("shop".into())),
                ReasonItem::UnknownCluster {
                    cluster: "shop".into(),
                },
            ),
            (
                snippet_file(spelaionssh_config::SnippetFileError::NotFound(
                    "deploy".into(),
                )),
                ReasonItem::NoSnippet {
                    id: "deploy".into(),
                },
            ),
            (
                snippet_file(spelaionssh_config::SnippetFileError::Io {
                    path: std::path::PathBuf::from("/p/snippets/deploy.toml"),
                    source: std::io::Error::other("Access is denied. (os error 5)"),
                }),
                ReasonItem::Io {
                    file: std::path::Path::new("/p/snippets/deploy.toml")
                        .display()
                        .to_string(),
                    detail: "Access is denied. (os error 5)".into(),
                },
            ),
        ];
        for (got, expected) in cases {
            assert_eq!(got, expected);
        }
    }

    #[test]
    fn containers_pods_and_groups_are_typed() {
        assert_eq!(
            reason(container(ContainerError::InvalidName {
                name: "-x".into(),
                reason: ContainerNameProblem::FirstCharacter
            })),
            ReasonItem::InvalidContainerName {
                name: "-x".into(),
                problem: ContainerNameProblemItem::FirstCharacter
            }
        );
        assert_eq!(
            reason(container(ContainerError::NotHere {
                engine: ContainerEngine::Podman
            })),
            ReasonItem::EngineNotHere {
                engine: "podman".into()
            }
        );
        assert_eq!(
            reason(container(ContainerError::Failed {
                engine: ContainerEngine::Docker,
                message: "No such container: web".into()
            })),
            ReasonItem::EngineSaid {
                engine: "docker".into(),
                detail: "No such container: web".into()
            }
        );
        assert_eq!(
            own(container(ContainerError::Unresolved(
                ResolveError::NotFound { key: key("web") }
            ))),
            CommandError::NotFound
        );
        assert_eq!(
            reason(kube(KubeError::BadName {
                what: KubeName::Namespace,
                name: "a b".into()
            })),
            ReasonItem::KubeBadName {
                what: KubeNameItem::Namespace,
                name: "a b".into()
            }
        );
        assert_eq!(
            reason(kube(KubeError::TimedOut)),
            ReasonItem::KubectlTimedOut { seconds: 30 }
        );
        assert_eq!(
            reason(container(ContainerError::NoAnswer {
                engine: spelaionssh_core::containers::ContainerEngine::Docker
            })),
            ReasonItem::EngineNoAnswer {
                engine: "docker".into(),
                seconds: 20
            }
        );
        assert_eq!(reason(open_all(OpenAllError::NoPods)), ReasonItem::NoPods);
        assert_eq!(
            reason(group(GroupError::NoSession(4))),
            ReasonItem::SessionGone { session: 4 }
        );
        assert_eq!(
            own(open_all(OpenAllError::Group(GroupError::MustAsk {
                name: "prod-db".into()
            }))),
            CommandError::GroupMustAsk {
                name: "prod-db".into()
            }
        );
    }

    #[test]
    fn file_operations_name_the_path_and_the_server() {
        let cases = [
            (FilesError::NotSsh, ReasonItem::NotSsh),
            (
                FilesError::UpdateInstalling(UpdateInstalling),
                ReasonItem::UpdateInstalling,
            ),
            (
                FilesError::MayHaveRun {
                    path: "/srv/app.conf".into(),
                },
                ReasonItem::MayHaveRun {
                    path: "/srv/app.conf".into(),
                },
            ),
            (
                FilesError::NoSuchFile {
                    path: "/etc/x".into(),
                },
                ReasonItem::NoSuchFile {
                    path: "/etc/x".into(),
                },
            ),
            (
                FilesError::ConnectionLost {
                    path: "/etc/x".into(),
                    server: "web".into(),
                },
                ReasonItem::ConnectionLost {
                    path: "/etc/x".into(),
                    server: "web".into(),
                },
            ),
            (
                FilesError::StartLost {
                    server: "web".into(),
                },
                ReasonItem::SftpStartLost {
                    server: "web".into(),
                },
            ),
            (
                FilesError::StartClosed {
                    server: "web".into(),
                },
                ReasonItem::SftpStartClosed {
                    server: "web".into(),
                },
            ),
            (
                FilesError::NotInNameEncoding {
                    name: "año".into(),
                    encoding: "us-ascii".into(),
                },
                ReasonItem::NotInNameEncoding {
                    name: "año".into(),
                    encoding: "us-ascii".into(),
                },
            ),
            (
                FilesError::UploadNotProtected {
                    path: "/srv/team/plan.txt".into(),
                },
                ReasonItem::UploadNotProtected {
                    path: "/srv/team/plan.txt".into(),
                },
            ),
            (
                FilesError::UnsafeName {
                    folder: "/srv/shared".into(),
                    name: "NUL.txt".into(),
                },
                ReasonItem::UnsafeName {
                    folder: "/srv/shared".into(),
                    name: "NUL.txt".into(),
                },
            ),
            (
                FilesError::Failed {
                    path: "/etc/x".into(),
                    message: "Failure".into(),
                },
                ReasonItem::FileFailed {
                    path: "/etc/x".into(),
                    detail: "Failure".into(),
                },
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(reason(files(error)), expected);
        }
        assert_eq!(
            own(files(FilesError::NoShellInContainer {
                container: "web".into()
            })),
            CommandError::ContainerNoShell {
                container: "web".into()
            }
        );
        assert_eq!(
            local_files(LocalFilesError::NotAFolder {
                path: "/tmp/x".into()
            }),
            ReasonItem::NotAFolder {
                path: "/tmp/x".into()
            }
        );
    }

    #[test]
    fn an_export_or_import_says_why_with_no_sentence() {
        let cases = [
            (
                TransferError::Sealed(SealError::WrongPassphraseOrChanged),
                ReasonItem::WrongPassphraseOrChanged,
            ),
            (
                TransferError::Sealed(SealError::PassphraseTooShort),
                ReasonItem::PassphraseTooShort { min: 12 },
            ),
            (
                TransferError::PassphrasesDiffer,
                ReasonItem::PassphrasesDiffer,
            ),
            (
                TransferError::Files(TransferFileError::InvalidName {
                    name: "a:b".into(),
                    reason: IdProblem::BadCharacter,
                }),
                ReasonItem::InvalidItemName {
                    name: "a:b".into(),
                    problem: IdProblemItem::BadCharacter,
                },
            ),
        ];
        for (error, expected) in cases {
            let english = error.to_string();
            let got = transfer(error);
            no_sentence(&got, &english);
            assert_eq!(got, expected);
        }
    }

    #[test]
    fn programs_tools_forwards_and_quick_connect_are_typed() {
        assert_eq!(
            program_missing(ProgramMissing::NotOnPath {
                program: "pwsh".into()
            }),
            ReasonItem::ProgramNotOnPath {
                program: "pwsh".into()
            }
        );
        assert_eq!(
            reason(start_tool(StartToolError::NoTool {
                server: "web".into(),
                name: "vnc".into()
            })),
            ReasonItem::NoTool {
                server: "web".into(),
                name: "vnc".into()
            }
        );
        assert_eq!(
            reason(start_tool(StartToolError::NoPort { name: "vnc".into() })),
            ReasonItem::ToolNoPort { name: "vnc".into() }
        );
        assert_eq!(
            reason(open_forward(OpenForwardError::Telnet)),
            ReasonItem::NotSsh
        );
        assert_eq!(
            reason(open_forward(OpenForwardError::Kubernetes)),
            ReasonItem::KubernetesForward
        );
        assert_eq!(
            reason(open_forward(UpdateInstalling.into())),
            ReasonItem::UpdateInstalling
        );
        assert_eq!(
            own(open_forward(OpenForwardError::Resolve(
                ResolveError::Untrusted { folder: root() }
            ))),
            CommandError::TeamFolderUntrusted {
                folder: root_text(&root())
            }
        );
        assert_eq!(
            quick(QuickError::Port("99999".into())),
            ReasonItem::QuickPort {
                port: "99999".into()
            }
        );
        assert_eq!(
            quick(QuickError::NoUser("web".into())),
            ReasonItem::QuickNoUser { host: "web".into() }
        );
        let english = QuickError::Empty.to_string();
        no_sentence(&quick(QuickError::Empty), &english);
    }

    /// The state file's errors keep SQLite's words apart from the sentence.
    #[test]
    fn the_state_file_is_typed() {
        assert_eq!(
            store(StoreError::NewerVersion {
                path: PathBuf::from("/p/state.db"),
                found: 9,
                supported: 3
            }),
            ReasonItem::StateNewer {
                path: path_text(std::path::Path::new("/p/state.db")),
                found: 9,
                supported: 3
            }
        );
        assert_eq!(store(StoreError::Stopped), ReasonItem::StateStopped);
        let ReasonItem::StateFolder { path, detail } = store(StoreError::Folder {
            path: PathBuf::from("/p"),
            source: io_error(),
        }) else {
            panic!("not the state file's folder")
        };
        assert_eq!(path, path_text(std::path::Path::new("/p")));
        assert_eq!(detail, SYSTEM);
    }
}
