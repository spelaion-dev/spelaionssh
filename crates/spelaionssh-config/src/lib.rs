//! The connections' files: model, folders and inheritance, team folders and the personal layer,
//! trust and its snapshots, per-person variables, secret references, validation and `check`,
//! imports and exports. No network.
//!
//! # What is here today
//!
//! The crate's contract with the core (`docs/contracts.md`): what identifies a connection
//! ([`ConnectionKey`]), what resolving one gives ([`ResolvedConnection`]) and how it can be
//! refused ([`ResolveError`]). The files are described in `docs/configuration.md` and decided
//! in ADR-017.
//!
//! The server file ([`ServerFile`]), read from and written to `servers/` of the personal
//! folder ([`personal_folder`]); folder files ([`FolderFile`], `_folder.toml`), whose defaults
//! a server inherits ([`Config::inherited`], which also says which file each value came
//! from); [`Config::load`], [`Config::list`], [`Config::folders`] and [`Config::resolve`] for a
//! personal server with its folders' defaults; [`Config::create_server`], the one way a new
//! one is saved; and the files' JSON
//! Schemas ([`server_schema`], [`folder_schema`]). Per-person variables are replaced by
//! `resolve`, from the `[vars]` of `user.toml`, which [`set_user_variables`] edits; a
//! server's `env` is resolved from the built-in types and the personal
//! `connection-types.toml`. Network profiles, secret references, agent access and team
//! folders' trust arrive with their own items: until then `resolve` refuses what needs them,
//! saying what.
//!
//! [`check_team_folder`] is `spelaionssh check`: a team folder validated for its repository's
//! CI, reading nothing outside the repository.
//!
//! # Rules this crate guarantees
//!
//! - It never holds a secret's value: a password is a [`SecretRef`], read by the core when
//!   connecting. So `spelaionssh check`, which uses only this crate, cannot read one.
//! - Nothing of a team folder is resolved until the folder is trusted and the item is as it was
//!   when trusted ([`ResolveError::Untrusted`], [`ResolveError::NeedsReview`]): no variable is
//!   replaced and no secret reference is given out.
//! - It does not depend on the transport: the core translates a [`ResolvedRoute`] into what the
//!   transport takes.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

mod added_keys;
mod agents;
mod atomic;
mod before_connect;
mod check;
mod clusters;
mod config;
mod folder;
mod folders;
mod highlight;
mod import;
mod import_openssh;
mod import_putty;
mod import_winsshterm;
mod inherit;
mod invalid;
mod left;
mod log;
mod mcp_clients;
mod model;
mod naming;
mod old_entries;
mod open_folders;
mod problem;
mod profiles;
mod proposals;
mod quick;
mod references;
mod save;
mod schema;
mod schemes;
mod server_figures;
mod settings;
mod snippets;
mod team_snippets;
mod tools;
mod transfer;
mod tree;
mod trust;
mod types;
mod vars;

pub use added_keys::{
    AddedKeysError, KEYS_FILE, add_key_file, added_keys, expand_home, remove_key_file,
};
pub use agents::{
    AGENTS_FILE, APPROVAL_WAIT_SECONDS, AgentRule, AgentRules, AgentTarget, AgentsWriteError,
    change_agent_access, set_agent_rule, set_propose_connections,
};
pub use atomic::replace as replace_file;
pub use before_connect::{
    BEFORE_CONNECT_FILE, BeforeConnectError, allow_before_connect, before_connect_allowed,
};
pub use check::{CheckError, CheckReport, Finding, Severity, check_team_folder};
pub use clusters::{
    CLUSTER_SCHEMA_URL, CLUSTERS_DIR, ClusterError, ClusterFile, ClusterKey, ClusterListing,
    ClusterOverview, ClusterPods, ClusterSummary, ResolvedCluster, WorkloadKindName,
    WorkloadSection, cluster_schema, parse_cluster,
};
pub use config::{
    Config, ConnectionSummary, FolderListing, FolderSummary, FolderTrust, ItemReview, LayerError,
    Listing, NamedSecret, Needs, ProfileResolveError, ProfileSummary, ReviewItem, ServerOverview,
};
pub use folder::{
    IdProblem, SERVERS_DIR, TEAM_DIR, USER_DIR_VARIABLE, default_personal_folder,
    invalid_folder_path, invalid_id, invalid_id_reason, personal_folder,
};
pub use folders::{FolderContents, FolderError, FolderMoved, ServersMoved, TreeFolder};
pub use highlight::{
    HighlightKind, HighlightRule, MAX_HIGHLIGHT_RULES, MAX_HIGHLIGHT_TEXT, ready_highlight_rules,
};
pub use import::{
    ConnectionImport, ForwardProblem, ImportNote, ImportWriteError, ImportWritten, ImportedProfile,
    ImportedServer, JumpProblem, NoteReason, OpensshBlock, PathProblem, ProxyProblem, PuttySetting,
    save_import,
};
pub use import_openssh::import_openssh;
pub use import_putty::{
    PUTTY_REGISTRY_KEY, PuttySession, PuttySessionsError, PuttyValue, RegistryExportProblem,
    import_putty, putty_sessions_from_dir, putty_sessions_from_reg,
};
pub use import_winsshterm::{WinSshTermError, import_winsshterm};
pub use inherit::{Field, InheritedServer};
pub use invalid::{
    ArgumentProblem, ClusterProblem, ConnectionProblem, InvalidCluster, InvalidConnection,
    InvalidProfile, ProfileProblem, ProfileText, ProfileValue, RouteProblem, SchemeProblem,
    SecretReferenceProblem, Section, ServerProblem, SnippetProblem, ToolsProblem, TunnelProblem,
    VariableError, VariableLabel, VariableProblem, WebPathProblem,
};
pub use left::{
    Accepted, Cleared, ClearedAt, Created, ItemPath, LeftAccess, LeftAccessError, LeftPassword,
    LeftPlace, SavedPasswords,
};
pub use log::{
    DEFAULT_LOG_DIR, LOG_FILE_PLACEHOLDERS, LogFormat, MAX_LOG_FILE_NAME, SessionLog,
    SessionLogSettings,
};
pub use mcp_clients::{
    AiClient, CLIENTS_HOME_ENV, ChangeLine, ClientChange, ClientFileError, ClientFileShape,
    ClientHomes, ClientState, ClientSystem, MCP_ENTRY, ServerCommand, claude_code_command,
    client_change, client_state, lasting_program, manual_configuration, set_up_client,
};
pub use model::{
    ContainerEngineName, ContainerSection, ContainerSessionKind, FOLDER_FILE, FOLDER_SCHEMA_URL,
    FilesProtocol, FilesSection, FolderFile, ForwardEntry, ForwardKind, KnockStep, PasswordRef,
    Protocol, SCHEMA_VERSION, SERVER_SCHEMA_URL, ServerFile, SessionSection, TerminalSection,
    ToolScheme, ToolUse, parse_folder, parse_server,
};
pub use old_entries::old_entries;
pub use open_folders::{
    OPEN_FOLDERS_FILE, OpenFolderError, OpenTeamFolder, UnreadFiles, close_team_folder,
    files_fingerprint, open_team_folder, open_team_folder_entries, open_team_folders,
    set_team_folder_read_only, team_folder_root,
};
pub use problem::{FileProblem, ProblemKind, ProblemReason};
pub use profiles::{
    ProfileError, ProfileFile, ProfileHop, ProfileKubernetes, ProfileProxy, ProfileProxyKind,
    ProfileSsm, TUNNELS_DIR, parse_profile, save_personal_profile,
};
pub use proposals::{
    DestinationProblem, Inherited, ItemProblem, ItemRefusal, MAX_DESCRIPTION, MAX_FOLDER_DEPTH,
    MAX_HOST, MAX_NAME, MAX_PROPOSED_PER_CALL, MAX_TAG, MAX_TAGS, MAX_WAITING, MAX_WORD,
    PROPOSABLE_FIELDS, ProposalCheck, ProposalReview, ProposalRule, ProposedConnection,
    ProposedUser, ReviewEnvironment, ReviewFlag, ReviewedConnection, check_destination,
    check_proposal, check_proposed, default_destination,
};
pub use quick::{QuickError, QuickTarget, RemoteProtocol};
pub use references::{SecretOwner, secret_reference};
pub use save::SaveError;
pub use schema::{folder_schema, server_schema};
pub use schemes::{
    AnsiColors, SCHEMES_DIR, SYSTEM_SCHEME, Scheme, SchemeChoice, SchemeError, SchemeFile,
    builtin_schemes, choose_scheme, delete_scheme, is_color, load_schemes, parse_scheme,
    save_scheme,
};
pub use server_figures::{
    FiguresTarget, FiguresWriteError, SERVER_FIGURES_FILE, set_server_figures,
};
pub use settings::{
    Appearance, Bell, CloseQuestion, Closing, ConnectionDefaults, CursorShape, FONT_SIZES,
    FileSettings, INTERFACE_SIZES, InvalidSetting, KubernetesSettings, LanguageChoice,
    LocalShellSettings, MAX_KEEPALIVE_INTERVAL, MAX_LOCK_UNUSED_KEYS_AFTER, MAX_SCROLLBACK,
    MAX_WINDOW_TITLE, MiddleButton, Mouse, NoticeSettings, OPEN_ASK_ABOVE, OnOutput, Opening,
    Renderer, RightButton, SETTINGS_FILE, SETTINGS_SCHEMA_URL, SETTINGS_SCHEMA_VERSION, Scrolling,
    SettingProblem, Settings, SettingsError, ShortcutProblem, SidebarSide, TabSettings,
    TerminalSettings, Theme, TreeSettings, UpdateSettings, WINDOW_TITLE_PLACEHOLDERS,
    XServerSettings, XServerStart, load_settings, parse_settings, save_settings, settings_path,
    settings_schema,
};
pub use snippets::{
    ExportedSnippet, SNIPPET_SCHEMA_URL, SNIPPETS_DIR, SNIPPETS_EXPORT_SCHEMA_URL, ServerField,
    ServerValues, Snippet, SnippetError, SnippetFile, SnippetFileError, SnippetImport,
    SnippetsExport, ValueRefusal, ValuesFrom, check_snippet_line, delete_snippet, expand_snippet,
    export_snippets, import_snippets, load_snippets, parse_snippet, save_snippet, snippet_fields,
    snippet_schema, snippets_export_schema, value_refusal,
};
pub use team_snippets::{
    TEAM_SNIPPET_SCHEMA_URL, TEAM_SNIPPETS_DIR, TeamSnippet, TeamSnippetError, TeamSnippetFile,
    TeamSnippetKey, parse_team_snippet, team_snippet_schema,
};
pub use tools::{
    DEFAULT_TIME_LIMIT, MAX_TIME_LIMIT, OwnTool, PLACEHOLDERS, TOOLS_FILE, ToolDefinition,
    ToolsWriteError, argument_problem, built_in as built_in_tools, read_own_tools, save_own_tools,
    valid_tool_name, web_path_problem,
};
pub use transfer::{
    CheckedItem, ItemKind, ItemText, PersonalItems, TransferFileError, UsedItem, check_item,
    create_server_item, personal_item_exists, personal_item_path, used_item, write_item,
};
pub use tree::EnvironmentBadge;
pub use trust::{TRUST_FILE, TrustError};
pub use types::CONNECTION_TYPES_FILE;
pub use vars::{
    USER_FILE, UserFileError, remove_user_variable, set_user_variables, valid_variable_name,
};

/// A connection's id inside its layer: its path under `servers/` without the extension, with
/// `/` between folders (`prod/web-1`). It never holds the team folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConnectionId(String);

impl ConnectionId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConnectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The canonical path of a team folder's root (the directory that holds `.spelaion/`). A
/// repository's files cannot choose it, so it is safe to name trust and keychain entries by it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FolderRoot(PathBuf);

impl FolderRoot {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self(root.into())
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl fmt::Display for FolderRoot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.display())
    }
}

/// What identifies a connection: its team folder (none for a personal one) and its id. Every
/// call that takes a connection takes this pair; two folders may hold the same id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ConnectionKey {
    pub folder: Option<FolderRoot>,
    pub id: ConnectionId,
}

impl ConnectionKey {
    pub fn personal(id: ConnectionId) -> Self {
        Self { folder: None, id }
    }

    pub fn in_folder(folder: FolderRoot, id: ConnectionId) -> Self {
        Self {
            folder: Some(folder),
            id,
        }
    }
}

impl fmt::Display for ConnectionKey {
    /// `~/id` for a personal connection, `id (in <folder>)` for a team's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.folder {
            None => write!(f, "~/{}", self.id),
            Some(folder) => write!(f, "{} (in {folder})", self.id),
        }
    }
}

/// The fixed palette of an environment type's badge. Only a color: what asks first is
/// [`Environment::guarded`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    #[default]
    Neutral,
    Green,
    Blue,
    Amber,
    Red,
}

/// One of the built-in environment types, which need no file (ADR-017).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltInType {
    Dev,
    Test,
    Prod,
}

impl BuiltInType {
    /// Every built-in type, in the order the interface lists them.
    pub const ALL: [BuiltInType; 3] = [BuiltInType::Dev, BuiltInType::Test, BuiltInType::Prod];

    /// Its id, as a server's `env` names it.
    pub fn id(self) -> &'static str {
        match self {
            BuiltInType::Dev => "dev",
            BuiltInType::Test => "test",
            BuiltInType::Prod => "prod",
        }
    }

    /// Its name in English, as SpelaionDB's `types.rs` writes it: what the CLI and the MCP
    /// server show, and the name a file may repeat without making it its own (ADR-027).
    pub fn english_name(self) -> &'static str {
        match self {
            BuiltInType::Dev => "Development",
            BuiltInType::Test => "Test",
            BuiltInType::Prod => "Production",
        }
    }
}

/// An environment type's name as the core gives it (ADR-027): a built-in type's, which each
/// interface words in its own language, or one a file writes, shown as written in every
/// language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EnvironmentName {
    /// No layer names the built-in type, or a layer repeats exactly its English name.
    BuiltIn { id: BuiltInType },
    /// Any other name a layer gives (or, for a type no layer names, its id): the team's or the
    /// person's own word.
    Written { text: String },
}

impl EnvironmentName {
    /// The name in English: a built-in type's English name, or the text as written.
    pub fn english(&self) -> &str {
        match self {
            EnvironmentName::BuiltIn { id } => id.english_name(),
            EnvironmentName::Written { text } => text,
        }
    }
}

/// The name in English ([`EnvironmentName::english`]), for the CLI, the MCP server and errors.
impl fmt::Display for EnvironmentName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.english())
    }
}

/// A connection's environment type, from the shared `connection-types.toml` (ADR-017).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    /// The type's id in the file: `dev`, `test`, `prod` or the team's own.
    pub id: String,
    /// The name shown to the person: built-in, or as a file writes it (ADR-027).
    pub name: EnvironmentName,
    pub tone: Tone,
    /// The type asks before running or changing data. Here it asks before the session joins
    /// an input group, before a paste of several lines, and twice before agents get access.
    pub guarded: bool,
}

/// The terminal a session asks the server for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalOptions {
    /// The terminal type announced to the server (`TERM`).
    pub term_type: String,
    /// The name of the character encoding of what the server sends.
    pub encoding: String,
    /// The color scheme the files name (SSH-49); `None` for the person's default.
    pub scheme: Option<String>,
}

impl Default for TerminalOptions {
    fn default() -> Self {
        Self {
            term_type: "xterm-256color".into(),
            encoding: "utf-8".into(),
            scheme: None,
        }
    }
}

/// How the file explorer and transfers reach a server (`[files]`, FILE-9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOptions {
    /// SFTP or SCP, forced; `None` lets the app choose (SFTP, then commands with SCP where the
    /// server has no SFTP).
    pub protocol: Option<FilesProtocol>,
    /// The server's port for files when it is not the shell's: they then go on a connection
    /// of their own, through the same route. `None` for the shell's.
    pub port: Option<u16>,
    /// The name of the character encoding of the server's file names, for showing and typing
    /// them; a name stays the server's bytes.
    pub name_encoding: String,
}

impl Default for FileOptions {
    fn default() -> Self {
        Self {
            protocol: None,
            port: None,
            name_encoding: "utf-8".into(),
        }
    }
}

/// The person's tool a server runs to its end before its session connects (ADR-018).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBeforeConnect {
    pub name: String,
    /// The person's own definition, from their `ssh/tools.toml`; `None` when it has no tool of
    /// that name. One the app brings never runs this way.
    pub definition: Option<ToolDefinition>,
}

/// A tool a server opens in (ADR-018), with what the person's machine has for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTool {
    pub name: String,
    /// The server's port it reaches: the server's file's, else the tool's own; `None` for one
    /// that reaches no port.
    pub port: Option<u16>,
    /// It opens when the server is opened, instead of a terminal.
    pub opens: bool,
    /// The `{scheme}` its arguments take: `http` unless the server says `https`.
    pub scheme: crate::model::ToolScheme,
    /// The `{path}` its arguments take: checked, `/` unless the server says one.
    pub path: String,
    /// Its definition; `None` when the person's machine has no tool of that name: a state to
    /// show ("not set up"), never an error that hides the server.
    pub definition: Option<ToolDefinition>,
}

impl ResolvedConnection {
    /// The tool that opens when the server is opened, instead of a terminal.
    pub fn opening_tool(&self) -> Option<&ResolvedTool> {
        self.tools.iter().find(|tool| tool.opens)
    }
}

/// What a session starts with. Everything is off or empty unless the files say otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionOptions {
    /// A command to run instead of the shell.
    pub command: Option<String>,
    /// The directory the shell starts in and the file explorer opens in (TERM-10, SSH-120), as
    /// written: absolute, or relative to the home directory (`~` is the home directory, and `~/`
    /// at its start stands for it). `None`: the home directory. Not used by `command`.
    pub start_directory: Option<String>,
    /// Environment variables to ask the server to set, in the files' order.
    pub env: Vec<(String, String)>,
    pub agent_forwarding: bool,
    pub x11: bool,
    /// The X display to forward to, from the person's settings (SSH-72); `None`: the app's
    /// `DISPLAY`. Only read when `x11` is on.
    pub x11_display: Option<String>,
    /// Lines to send after each login the person asked for (TERM-11, SSH-73), in order, each
    /// one line: the session sends each with Enter once the shell waits for input.
    pub login_commands: Vec<String>,
}

/// How the connection behaves on the network, in seconds, for a server with no network
/// profile; a profile's own values apply to its hops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkOptions {
    /// `None` sends no keep-alive.
    pub keepalive_interval: Option<u32>,
    /// Unanswered keep-alives before the connection is closed as down. 0 never gives up.
    pub keepalive_count: u32,
    pub connect_timeout: u32,
}

impl Default for NetworkOptions {
    fn default() -> Self {
        Self {
            keepalive_interval: Some(15),
            keepalive_count: 3,
            connect_timeout: 15,
        }
    }
}

/// What an agent may do on a connection (ADR-011). Everything is off unless the personal
/// layer turns it on; a team folder cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentAccess {
    pub run_commands: bool,
    pub read_files: bool,
    pub write_files: bool,
    /// Shells of the agent's own on the server, typed into and read as a screen (ADR-028): SSH
    /// servers only, never a server's containers or a cluster's pods. Run commands does not
    /// imply it, and it does not imply run commands.
    #[serde(default)]
    pub interactive_shells: bool,
    /// Every `run_command`, `write_file` and `send_input` on the server waits for the person to
    /// approve it in a running SpelaionSSH (ADR-034): a server itself only, never its
    /// containers or a cluster's pods. Not a capability: it gives agents nothing, and a server
    /// with only this is invisible to them.
    #[serde(default)]
    pub approve_in_app: bool,
}

impl AgentAccess {
    /// Whether agents see the connection at all. Approval in the app is no capability, so it
    /// does not count.
    pub fn any(self) -> bool {
        self.run_commands || self.read_files || self.write_files || self.interactive_shells
    }
}

/// One thing of [`AgentAccess`] the person turns on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSwitch {
    RunCommands,
    ReadFiles,
    WriteFiles,
    InteractiveShells,
    ApproveInApp,
}

/// One change to what agents may do somewhere. The person's choices reach the file one by one,
/// never as a whole [`AgentAccess`]: whoever sends one may have read the others long ago
/// (SSH-368).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentChange {
    pub switch: AgentSwitch,
    pub on: bool,
}

impl AgentChange {
    /// `access` with this change and nothing else.
    pub fn applied(self, mut access: AgentAccess) -> AgentAccess {
        let switch = match self.switch {
            AgentSwitch::RunCommands => &mut access.run_commands,
            AgentSwitch::ReadFiles => &mut access.read_files,
            AgentSwitch::WriteFiles => &mut access.write_files,
            AgentSwitch::InteractiveShells => &mut access.interactive_shells,
            AgentSwitch::ApproveInApp => &mut access.approve_in_app,
        };
        *switch = self.on;
        access
    }

    /// Whether it lets agents do more than `before`: a capability turned on, or the person's
    /// approval turned off (ADR-034).
    pub fn loosens(self, before: AgentAccess) -> bool {
        self.applied(before) != before
            && match self.switch {
                AgentSwitch::RunCommands
                | AgentSwitch::ReadFiles
                | AgentSwitch::WriteFiles
                | AgentSwitch::InteractiveShells => self.on,
                AgentSwitch::ApproveInApp => !self.on,
            }
    }
}

/// A server as the agents page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentServer {
    pub key: ConnectionKey,
    pub access: AgentAccess,
    /// What agents may do in its containers (CONT-12): turned on apart from `access`.
    pub containers: AgentAccess,
    /// Turning agent access on asks twice (MCP-8): its environment type is guarded, or it
    /// cannot be told now.
    pub guarded: bool,
    /// Its environment type's name, when it resolves to one.
    pub environment: Option<EnvironmentName>,
}

/// A cluster entry as the agents page lists it (CONT-12): what agents may do in its pods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCluster {
    pub key: ClusterKey,
    pub access: AgentAccess,
    /// Turning agent access on asks twice (MCP-8): its environment type is guarded, or it
    /// cannot be told now.
    pub guarded: bool,
    /// Its environment type's name, when it resolves to one.
    pub environment: Option<EnvironmentName>,
}

/// The keychain service of every entry: the brand's, shared with SpelaionDB (ADR-017).
pub const KEYCHAIN_SERVICE: &str = "Spelaion";

/// The name of a server's own entry in the keychain ([`KEYCHAIN_SERVICE`]), for
/// `password = { secret = "keychain" }`: `ssh~/<id>/password` for a personal server and
/// `ssh-repo:<folder>//<id>/password` for a team folder's, apart from any SpelaionDB
/// connection's.
pub fn server_password_entry(key: &ConnectionKey) -> String {
    SecretOwner::Server(key.clone()).own_entry()
}

/// The keychain entry of a key file's remembered passphrase (SpelaionDB's ADR-090):
/// `key:<canonical path>`, shared with SpelaionDB. `canonical` is the path the transport
/// canonicalized, never text a file writes; no file can name a `key:` entry.
pub fn key_passphrase_entry(canonical: &std::path::Path) -> String {
    format!("key:{}", canonical.display())
}

/// Where a secret's value is, never the value (ADR-008).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SecretRef {
    /// An entry of the system's keychain. `entry` is its full name, already made unique: a
    /// team folder's entries carry that folder's path, so two repositories never share one.
    Keychain { entry: String },
    /// Asked every time, never stored.
    Prompt,
    /// An environment variable of the app's own process.
    Env { variable: String },
    /// A 1Password reference (`op://…`), read with its command.
    OnePassword { reference: String },
    /// A command whose output is the secret. Only from the personal layer or a trusted folder.
    Command { command: String },
}

/// A way to authenticate on a hop. The transport has the same list; the core translates one
/// into the other, so a method added to one fails to compile until the other has it. In a file
/// it is written `agent`, `key`, `password` or `keyboard-interactive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AuthMethod {
    Agent,
    Key,
    Password,
    KeyboardInteractive,
}

/// How a port is knocked (ROUTE-7). In a file it is written `tcp` or `udp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum KnockProtocol {
    Tcp,
    Udp,
}

/// One port of a knock sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Knock {
    pub port: u16,
    pub protocol: KnockProtocol,
}

/// Ports to knock, in order, at the first address the route reaches, before connecting to it,
/// and the pause after each one (the last included).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PortKnock {
    pub knocks: Vec<Knock>,
    pub pause_ms: u32,
}

impl PortKnock {
    /// The pause when the files give none.
    pub const DEFAULT_PAUSE_MS: u32 = 200;
    /// The longest pause a file may give.
    pub const MAX_PAUSE_MS: u32 = 10_000;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProxyKind {
    Socks5,
    /// SOCKS4, and SOCKS4a for a name: a user id and never a password.
    Socks4,
    Http,
}

/// One SSH login of a route, with everything inherited and every variable replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedHop {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Methods to try, in order.
    pub auth: Vec<AuthMethod>,
    /// A specific private key; with an agent, the only key of it to offer.
    pub identity_file: Option<PathBuf>,
    /// The key's OpenSSH certificate, when the server's file names one; else it is looked for
    /// beside the key.
    pub certificate: Option<PathBuf>,
    pub password: Option<SecretRef>,
    /// An external command whose input and output are the connection to this hop. First hop
    /// only, and only from the personal layer or a trusted folder.
    pub command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub password: Option<SecretRef>,
}

/// How to get near a connection's server: an optional proxy, then the jump servers in order
/// (ADR-006). The server itself is not here: it is the [`ResolvedEndpoint`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedRoute {
    pub proxy: Option<ResolvedProxy>,
    pub hops: Vec<ResolvedHop>,
}

/// What is at the end of the route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedEndpoint {
    /// An SSH server: the login there is one more hop for the transport, the last.
    Ssh { server: ResolvedHop },
    /// A Telnet server: a byte stream to it from the last jump server.
    Telnet { host: String, port: u16 },
}

/// A connection ready to open: what the core gets for a [`ConnectionKey`]. Every field of
/// the files' schema (ADR-017) that matters to a session is here, inherited and with its
/// variables replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConnection {
    pub key: ConnectionKey,
    /// The name shown to the person.
    pub name: String,
    pub endpoint: ResolvedEndpoint,
    pub route: ResolvedRoute,
    /// `None` when the files name no environment type.
    pub environment: Option<Environment>,
    pub terminal: TerminalOptions,
    pub session: SessionOptions,
    /// The forwards the window can start for it (SSH-68), checked: each local or remote one
    /// has where it goes, and a dynamic one has none. Empty for Telnet.
    pub forwards: Vec<ForwardEntry>,
    /// Always the default for Telnet.
    pub files: FileOptions,
    /// The tools it opens in (ADR-018), in its file's order.
    pub tools: Vec<ResolvedTool>,
    /// The person's tool that runs before its session connects (ADR-018); `None` for none.
    /// A team server's needs the person's yes first ([`before_connect_allowed`]).
    pub before_connect: Option<ResolvedBeforeConnect>,
    pub network: NetworkOptions,
    /// Ports to knock before connecting; `None` for none.
    pub knock: Option<PortKnock>,
    /// The server's `legacy_algorithms` switch (ADR-019): the server alone is also offered the
    /// legacy key exchanges and ciphers. Always `false` for Telnet.
    pub legacy_algorithms: bool,
    /// From the person's own `ssh/agents.toml`, never from a server's file.
    pub agent_access: AgentAccess,
    /// The team folders' `known_hosts` its keys are checked against before the person's own
    /// (ADR-014): a team server's own folder's, a personal server's every open folder's; only
    /// trusted folders, and only the entries the person trusted.
    pub team_known_hosts: Vec<TeamKnownHosts>,
    /// Where the session's output is written, when its log is on (TERM-8): the server's or a
    /// folder's `[session] log`, else the settings' `every_session`. The directory and the
    /// file's name are always the person's settings.
    pub log: Option<SessionLog>,
    /// The container its session opens instead of the host's shell (SSH-96): looked up when
    /// the session opens. `None` for a server.
    pub container: Option<SavedContainer>,
}

/// A shell of this computer ready to open (WORK-8, SSH-108): one of the person's local shells
/// in the tree, or the settings' own. It has no server, no route and no agent access, so
/// nothing that needs a server (files, forwards, agents) can be given one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLocal {
    /// Its saved entry in the personal folder; `None` for the settings' shell.
    pub key: Option<ConnectionKey>,
    /// The name shown; empty for the settings' shell, which the program names.
    pub name: String,
    /// What runs: a path or a name found on the `PATH`, from the entry or the settings;
    /// `None` for this computer's own shell.
    pub program: Option<String>,
    /// Each one argument: no shell reads them.
    pub args: Vec<String>,
    /// `None` when the files name no environment type.
    pub environment: Option<Environment>,
    pub terminal: TerminalOptions,
}

/// A container saved as a connection (CONT-6, SSH-96): which engine, how it is found, and what
/// of it opens. Every text in it was checked against what a container's name and a label may
/// hold, so none can reach a command line as anything but itself (ADR-022).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedContainer {
    /// `None`: the host's `docker`, else its `podman`.
    pub engine: Option<ContainerEngineName>,
    pub find: ContainerFind,
    pub session: ContainerSessionKind,
}

/// How a saved container is found among its host's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerFind {
    Name(String),
    /// The containers that carry `key=value`: one must.
    Label {
        key: String,
        value: String,
    },
}

/// A team folder's `known_hosts` as the person trusted it (ADR-014): read once, when the
/// connection was resolved, and never written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamKnownHosts {
    /// The file, for the messages that name it and a line of it.
    pub file: PathBuf,
    /// Its text with every entry the person has not trusted (new, or changed since) left out
    /// as an empty line, so every line keeps its number.
    pub text: String,
}

impl ResolvedConnection {
    /// Whether the connection's environment type asks first (ADR-017).
    pub fn guarded(&self) -> bool {
        self.environment
            .as_ref()
            .is_some_and(|environment| environment.guarded)
    }
}

/// One field of a team folder's item that is not as it was when the folder was trusted
/// (ADR-014). `before` is `None` for a new field or item, `after` for a removed one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl FieldChange {
    /// Whether this change turns on a field of a server or folder file that weakens the
    /// connection ([`Field::weakens_connection`], ADR-019): the review marks it as such.
    pub fn weakens_connection(&self) -> bool {
        let Some((item, name)) = self.field.split_once(": ") else {
            return false;
        };
        let turned_on =
            self.after.as_deref() == Some("true") && self.before.as_deref() != Some("true");
        turned_on
            && item.starts_with("servers/")
            && Field::named(name).is_some_and(|field| field.weakens_connection())
    }
}

/// Why a connection was not resolved. None of these is a failure of the program: each is
/// something the person, or the agent's user, has to do first.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("there is no connection {key}")]
    NotFound { key: ConnectionKey },

    /// The folder has never been trusted: its connections are listed, and cannot be used.
    #[error("the folder {folder} is not trusted yet")]
    Untrusted { folder: FolderRoot },

    /// Its team folder cannot be reached now (a share that is down): nothing of it is used.
    #[error("its team folder {folder} cannot be reached")]
    Unreachable { folder: FolderRoot },

    /// The item changed, or is new, since the folder was trusted: nothing of it was resolved.
    #[error("{key} changed since its folder was trusted: review the change before using it")]
    NeedsReview {
        key: ConnectionKey,
        changes: Vec<FieldChange>,
    },

    /// Per-person values this person has not given yet, all of them together: `${user.*}`
    /// variables by name. Nothing else was resolved before finding them.
    #[error("these values are missing: {}", names.join(", "))]
    MissingVariables { names: Vec<String> },

    /// The files do not make a usable connection (a route that names something missing, a
    /// value that cannot be…). `problem` names the file and the item.
    #[error("{key}: {problem}")]
    Invalid {
        key: ConnectionKey,
        problem: InvalidConnection,
    },

    /// It is a shell of this computer (`protocol = "local"`), not a server: it opens only as
    /// one ([`Config::resolve_local`]), and has no files, forwards or agent access.
    #[error("{key} is a shell of this computer, not a server")]
    LocalShell { key: ConnectionKey },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_reads_as_personal_or_as_its_folder() {
        let personal = ConnectionKey::personal(ConnectionId::new("lab/router"));
        assert_eq!(personal.to_string(), "~/lab/router");

        let team = ConnectionKey::in_folder(
            FolderRoot::new("/work/infra"),
            ConnectionId::new("prod/web-1"),
        );
        assert_eq!(
            team.to_string(),
            format!("prod/web-1 (in {})", Path::new("/work/infra").display())
        );
    }

    #[test]
    fn two_folders_may_hold_the_same_id() {
        let id = ConnectionId::new("prod/web-1");
        let one = ConnectionKey::in_folder(FolderRoot::new("/work/a"), id.clone());
        let other = ConnectionKey::in_folder(FolderRoot::new("/work/b"), id.clone());
        assert_ne!(one, other);
        assert_ne!(one, ConnectionKey::personal(id));
    }

    #[test]
    fn agents_see_nothing_by_default() {
        assert!(!AgentAccess::default().any());
        let read_only = AgentAccess {
            read_files: true,
            ..AgentAccess::default()
        };
        assert!(read_only.any());
    }

    #[test]
    fn only_a_guarded_environment_asks_first() {
        let environment = |guarded| Environment {
            id: "prod".into(),
            name: EnvironmentName::BuiltIn {
                id: BuiltInType::Prod,
            },
            tone: Tone::Red,
            guarded,
        };
        let connection = |environment| ResolvedConnection {
            key: ConnectionKey::personal(ConnectionId::new("web-1")),
            name: "Web 1".into(),
            endpoint: ResolvedEndpoint::Telnet {
                host: "10.0.0.1".into(),
                port: 23,
            },
            route: ResolvedRoute::default(),
            environment,
            terminal: TerminalOptions::default(),
            session: SessionOptions::default(),
            files: FileOptions::default(),
            tools: Vec::new(),
            before_connect: None,
            network: NetworkOptions::default(),
            knock: None,
            forwards: Vec::new(),
            legacy_algorithms: false,
            agent_access: AgentAccess::default(),
            team_known_hosts: Vec::new(),
            log: None,
            container: None,
        };
        assert!(connection(Some(environment(true))).guarded());
        // A red badge alone asks nothing: the tone is only a color.
        assert!(!connection(Some(environment(false))).guarded());
        assert!(!connection(None).guarded());
    }

    #[test]
    fn missing_values_are_named_together() {
        let error = ResolveError::MissingVariables {
            names: vec!["user.name".into(), "user.kube_context".into()],
        };
        assert_eq!(
            error.to_string(),
            "these values are missing: user.name, user.kube_context"
        );
    }
}
