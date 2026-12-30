//! The connections of the side panel (SSH-21, CONN-1, CONN-6): listed, added, edited,
//! duplicated and deleted through `spelaionssh-config`, which reads and writes every file. These
//! commands only translate between its types and the page's, generated to TypeScript: no file
//! is read or written here, and nothing is decided.
//!
//! The open team folders are loaded beside the personal one (SSH-84): each listed as a group
//! with where its trust stands, its connections never changed from here
//! ([`CommandError::NotPersonal`]). Opening, trusting and reviewing one are the configuration's:
//! these commands pass on what the person chose and what they were shown.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    AuthMethod, BuiltInType, ClusterKey, Config, ConnectionId, ConnectionKey, EnvironmentBadge,
    EnvironmentName, Field, FieldChange, FilesProtocol, FilesSection, FolderListing, FolderRoot,
    FolderTrust, InheritedServer, ItemPath, ItemReview, KnockProtocol, KnockStep, LeftPassword,
    Listing, OpenFolderError, PasswordRef, Protocol, ReviewItem, ServerFile, SessionSection,
    TerminalSection, Tone, TrustError, UnreadFiles, open_team_folder_entries, open_team_folders,
    personal_folder, server_password_entry,
};
use spelaionssh_desktop_macros::command;
use tauri::State;

use crate::error::{CmdResult, CommandError};
use crate::folders::sessions;
use crate::left::{ClearedItem, cleared_for, cleared_items};
use crate::problems::FileProblemItem;
use crate::refusals::{ids, layer_error, server_change_error, server_save_error};
use crate::sessions::Sessions;

/// What identifies a connection: its team folder (`null` for a personal one) and its id, the
/// path of its file under `servers/` without the extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ConnectionKeyItem {
    pub folder: Option<String>,
    pub id: String,
}

impl From<&ConnectionKey> for ConnectionKeyItem {
    fn from(key: &ConnectionKey) -> Self {
        Self {
            folder: key
                .folder
                .as_ref()
                .map(|folder| folder.as_path().to_string_lossy().into_owned()),
            id: key.id.as_str().to_owned(),
        }
    }
}

impl From<ConnectionKeyItem> for ConnectionKey {
    fn from(key: ConnectionKeyItem) -> Self {
        ConnectionKey {
            folder: key
                .folder
                .map(|folder| FolderRoot::new(PathBuf::from(folder))),
            id: ConnectionId::new(key.id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProtocolItem {
    Ssh,
    Telnet,
    /// A shell of this computer (SSH-108): only the personal folder's.
    Local,
}

impl From<Protocol> for ProtocolItem {
    fn from(protocol: Protocol) -> Self {
        match protocol {
            Protocol::Ssh => Self::Ssh,
            Protocol::Telnet => Self::Telnet,
            Protocol::Local => Self::Local,
        }
    }
}

impl From<ProtocolItem> for Protocol {
    fn from(protocol: ProtocolItem) -> Self {
        match protocol {
            ProtocolItem::Ssh => Self::Ssh,
            ProtocolItem::Telnet => Self::Telnet,
            ProtocolItem::Local => Self::Local,
        }
    }
}

impl From<spelaionssh_config::RemoteProtocol> for ProtocolItem {
    fn from(protocol: spelaionssh_config::RemoteProtocol) -> Self {
        Protocol::from(protocol).into()
    }
}

/// `files.protocol`: SFTP or SCP, forced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum FilesProtocolItem {
    Sftp,
    Scp,
}

impl From<FilesProtocol> for FilesProtocolItem {
    fn from(protocol: FilesProtocol) -> Self {
        match protocol {
            FilesProtocol::Sftp => Self::Sftp,
            FilesProtocol::Scp => Self::Scp,
        }
    }
}

impl From<FilesProtocolItem> for FilesProtocol {
    fn from(protocol: FilesProtocolItem) -> Self {
        match protocol {
            FilesProtocolItem::Sftp => Self::Sftp,
            FilesProtocolItem::Scp => Self::Scp,
        }
    }
}

/// A way to authenticate, as a server's file writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthMethodItem {
    Agent,
    Key,
    Password,
    KeyboardInteractive,
}

impl From<AuthMethod> for AuthMethodItem {
    fn from(method: AuthMethod) -> Self {
        match method {
            AuthMethod::Agent => Self::Agent,
            AuthMethod::Key => Self::Key,
            AuthMethod::Password => Self::Password,
            AuthMethod::KeyboardInteractive => Self::KeyboardInteractive,
        }
    }
}

impl From<AuthMethodItem> for AuthMethod {
    fn from(method: AuthMethodItem) -> Self {
        match method {
            AuthMethodItem::Agent => Self::Agent,
            AuthMethodItem::Key => Self::Key,
            AuthMethodItem::Password => Self::Password,
            AuthMethodItem::KeyboardInteractive => Self::KeyboardInteractive,
        }
    }
}

/// Everything the connection tree shows: the servers, the folders that have a `_folder.toml`
/// (the others are only the directories the servers' ids name), and the open team folders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTree {
    pub connections: Vec<ConnectionItem>,
    pub folders: Vec<FolderItem>,
    /// Every layer's cluster entries, with where each stands (SSH-199).
    pub clusters: Vec<crate::clusters::ClusterItem>,
    /// In the order they were opened.
    pub teams: Vec<TeamFolderItem>,
    /// The list of open team folders does not load: none is open until it does. Why, with
    /// its file and line.
    pub teams_problem: Option<crate::problems::FileProblemItem>,
    /// Where the person turned on the servers' CPU, memory and disk (ADR-041).
    pub figures: crate::server_figures::FiguresShownItem,
}

/// An open team folder: a group of the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamFolderItem {
    /// Its root, as connections' keys name it.
    pub root: String,
    /// The person's choice: never a place to save, and nothing in it changed from here.
    pub read_only: bool,
    /// Its directory's name.
    pub name: String,
    pub trust: TeamTrustItem,
}

/// Where a team folder's trust stands (ADR-014): the configuration's, read as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TeamTrustItem {
    /// Nothing of it is used until the person trusts it.
    Untrusted,
    /// Trusted; `changes` items are not as they were and wait for review (0: none).
    Trusted { changes: u32 },
    /// Its `.spelaion/` cannot be reached (a share that is down): its servers are listed as
    /// last trusted, and none opens.
    Unreachable,
}

/// A directory of `servers/` with a `_folder.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FolderItem {
    /// Its team folder's root; `null` for a personal folder.
    pub team: Option<String>,
    /// Its directory under `servers/`, with `/` between folders.
    pub path: String,
    /// Its `name`, else its directory's.
    pub name: String,
    pub description: Option<String>,
    /// Its file does not load: no server below it opens until it does.
    pub problem: Option<crate::problems::FileProblemItem>,
}

/// The fixed palette of an environment type's badge; it moves with a tab to another window
/// (SSH-41).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ToneItem {
    Neutral,
    Green,
    Blue,
    Amber,
    Red,
}

impl From<ToneItem> for Tone {
    fn from(tone: ToneItem) -> Self {
        match tone {
            ToneItem::Neutral => Self::Neutral,
            ToneItem::Green => Self::Green,
            ToneItem::Blue => Self::Blue,
            ToneItem::Amber => Self::Amber,
            ToneItem::Red => Self::Red,
        }
    }
}

impl From<Tone> for ToneItem {
    fn from(tone: Tone) -> Self {
        match tone {
            Tone::Neutral => Self::Neutral,
            Tone::Green => Self::Green,
            Tone::Blue => Self::Blue,
            Tone::Amber => Self::Amber,
            Tone::Red => Self::Red,
        }
    }
}

/// A built-in environment type, whose name the page words in its language (ADR-027).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum BuiltInTypeItem {
    Dev,
    Test,
    Prod,
}

impl From<BuiltInType> for BuiltInTypeItem {
    fn from(kind: BuiltInType) -> Self {
        match kind {
            BuiltInType::Dev => Self::Dev,
            BuiltInType::Test => Self::Test,
            BuiltInType::Prod => Self::Prod,
        }
    }
}

/// An environment type's name as the core gives it (ADR-027): a built-in type's, worded from
/// the page's texts, or one a file writes, shown as written in every language. It moves with a
/// tab to another window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EnvironmentNameItem {
    BuiltIn { id: BuiltInTypeItem },
    Written { text: String },
}

impl From<EnvironmentName> for EnvironmentNameItem {
    fn from(name: EnvironmentName) -> Self {
        match name {
            EnvironmentName::BuiltIn { id } => Self::BuiltIn { id: id.into() },
            EnvironmentName::Written { text } => Self::Written { text },
        }
    }
}

/// A server's environment type as its badge: always its name as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EnvironmentItem {
    Type {
        id: String,
        name: EnvironmentNameItem,
        tone: ToneItem,
        /// It asks first before what reaches several sessions or agents.
        guarded: bool,
    },
    /// No type has this id.
    Unknown { label: String },
    /// A file of types does not load.
    Broken {
        label: String,
        problem: crate::problems::FileProblemItem,
    },
}

impl EnvironmentItem {
    pub(crate) fn of(label: &str, badge: EnvironmentBadge) -> Self {
        match badge {
            EnvironmentBadge::Type(environment) => Self::Type {
                id: environment.id,
                name: environment.name.into(),
                tone: environment.tone.into(),
                guarded: environment.guarded,
            },
            EnvironmentBadge::Unknown { label } => Self::Unknown { label },
            EnvironmentBadge::Broken(problem) => Self::Broken {
                label: label.to_owned(),
                problem: (&problem).into(),
            },
        }
    }
}

/// One connection of the list. Nothing in it is resolved: a host may name a variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ConnectionItem {
    pub key: ConnectionKeyItem,
    pub listing: ConnectionListing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConnectionListing {
    /// Its name (its file's when it has none); the rest with its folders' defaults applied.
    Server {
        name: String,
        description: Option<String>,
        tags: Vec<String>,
        protocol: ProtocolItem,
        host: String,
        /// As written: it may name a variable. `null` when neither it nor a folder says one.
        user: Option<String>,
        environment: Option<EnvironmentItem>,
        /// The tools it opens in (ADR-018), as its files and folders name them; one may open
        /// instead of a terminal.
        tools: Vec<crate::tools::ServerToolItem>,
    },
    /// Its file does not load: why, with its file and line.
    Broken {
        problem: crate::problems::FileProblemItem,
    },
    /// Its team folder cannot be reached: its host as last trusted, if it was.
    Unreachable { host: Option<String> },
}

/// One port of a server's knock sequence (ROUTE-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct KnockItem {
    pub port: u16,
    /// UDP rather than TCP.
    pub udp: bool,
}

/// What a forward does (SSH-68).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ForwardKindItem {
    Local,
    Remote,
    Dynamic,
}

impl From<spelaionssh_config::ForwardKind> for ForwardKindItem {
    fn from(kind: spelaionssh_config::ForwardKind) -> Self {
        match kind {
            spelaionssh_config::ForwardKind::Local => Self::Local,
            spelaionssh_config::ForwardKind::Remote => Self::Remote,
            spelaionssh_config::ForwardKind::Dynamic => Self::Dynamic,
        }
    }
}

impl From<ForwardKindItem> for spelaionssh_config::ForwardKind {
    fn from(kind: ForwardKindItem) -> Self {
        match kind {
            ForwardKindItem::Local => Self::Local,
            ForwardKindItem::Remote => Self::Remote,
            ForwardKindItem::Dynamic => Self::Dynamic,
        }
    }
}

/// One of a server's `[[forwards]]` (SSH-68): its kind, the port to listen on, and where each
/// connection goes (not for a dynamic one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ForwardItem {
    pub kind: ForwardKindItem,
    pub port: u16,
    pub to_host: Option<String>,
    pub to_port: Option<u16>,
    /// Its files say it starts with the server's sessions and stops with the last
    /// (`with_session`, SSH-174). A running forward's item leaves it `false`.
    pub with_session: bool,
}

impl From<&spelaionssh_config::ForwardEntry> for ForwardItem {
    fn from(entry: &spelaionssh_config::ForwardEntry) -> Self {
        Self {
            kind: entry.kind.into(),
            port: entry.port,
            to_host: entry.to_host.clone(),
            to_port: entry.to_port,
            with_session: entry.starts_with_session(),
        }
    }
}

/// `tools.scheme`: how a browser reaches the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ToolSchemeItem {
    Http,
    Https,
}

impl From<spelaionssh_config::ToolScheme> for ToolSchemeItem {
    fn from(scheme: spelaionssh_config::ToolScheme) -> Self {
        match scheme {
            spelaionssh_config::ToolScheme::Http => Self::Http,
            spelaionssh_config::ToolScheme::Https => Self::Https,
        }
    }
}

impl From<ToolSchemeItem> for spelaionssh_config::ToolScheme {
    fn from(scheme: ToolSchemeItem) -> Self {
        match scheme {
            ToolSchemeItem::Http => Self::Http,
            ToolSchemeItem::Https => Self::Https,
        }
    }
}

/// One of a server's `[[tools]]` (ADR-018, SSH-128): a tool by its name, never a program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ToolUseItem {
    pub name: String,
    /// The server's port it reaches; `null` for the tool's own.
    pub port: Option<u16>,
    /// It opens when the server is opened, instead of a terminal.
    pub open: bool,
    /// For a tool whose arguments say `{scheme}`; `null` is `http`.
    pub scheme: Option<ToolSchemeItem>,
    /// For a tool whose arguments say `{path}`; `null` is `/`.
    pub path: Option<String>,
}

impl From<&spelaionssh_config::ToolUse> for ToolUseItem {
    fn from(tool: &spelaionssh_config::ToolUse) -> Self {
        Self {
            name: tool.name.clone(),
            port: tool.port,
            open: tool.open.unwrap_or(false),
            scheme: tool.scheme.map(Into::into),
            path: tool.path.clone(),
        }
    }
}

impl From<ToolUseItem> for spelaionssh_config::ToolUse {
    fn from(tool: ToolUseItem) -> Self {
        Self {
            name: tool.name.trim().to_owned(),
            port: tool.port,
            open: tool.open.then_some(true),
            scheme: tool.scheme.map(Into::into),
            path: said(tool.path),
        }
    }
}

/// One environment variable of `[session] env`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct EnvVarItem {
    pub name: String,
    pub value: String,
}

/// What the connection editor shows and saves: the server's own values, as its file writes
/// them (not what it inherits). `null` or `""` is "not said": a folder's value or the default
/// applies. What the editor does not show (`legacy_algorithms`) is kept as the file says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionFields {
    pub name: String,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    /// An environment type's id or name, as written.
    pub env: Option<String>,
    pub protocol: ProtocolItem,
    pub host: String,
    pub port: Option<u16>,
    pub user: Option<String>,
    /// Tried in order; `null` for what a folder says, else the SSH agent.
    pub auth: Option<Vec<AuthMethodItem>>,
    pub identity_file: Option<String>,
    pub certificate: Option<String>,
    /// The password's reference (`keychain`, `prompt`, `env:…`), never a password.
    pub password: Option<String>,
    /// The network profile's name; `""` for none whatever a folder says.
    pub tunnel: Option<String>,
    /// `[]` knocks nothing whatever a folder says.
    pub knock: Option<Vec<KnockItem>>,
    pub knock_pause_ms: Option<u32>,
    /// The server's own `[[forwards]]` (SSH-68); `[]` is none whatever a folder says.
    #[serde(default)]
    pub forwards: Option<Vec<ForwardItem>>,
    /// The server's own `[[tools]]` (ADR-018, SSH-128); `[]` is none whatever a folder says.
    #[serde(default)]
    pub tools: Option<Vec<ToolUseItem>>,
    pub connect_timeout: Option<u32>,
    pub keepalive_interval: Option<u32>,
    pub keepalive_count: Option<u32>,
    pub terminal_type: Option<String>,
    pub terminal_encoding: Option<String>,
    /// The color scheme's id (SSH-49); `null` for a folder's, else the person's default.
    pub terminal_scheme: Option<String>,
    /// The highlighting rules it uses, by id (TERM-14); `[]` for none, `null` for a folder's,
    /// else the ones on in the settings.
    #[serde(default)]
    pub terminal_highlight: Option<Vec<String>>,
    pub session_command: Option<String>,
    /// `[session] start_directory` (SSH-120): where the shell starts and the explorer opens.
    pub session_start_directory: Option<String>,
    pub session_env: Option<Vec<EnvVarItem>>,
    /// `[session] login_commands` (TERM-11, SSH-73): the lines sent after each login the person
    /// asked for; `null` for a folder's.
    #[serde(default)]
    pub session_login_commands: Option<Vec<String>>,
    pub agent_forwarding: Option<bool>,
    pub x11: Option<bool>,
    /// `null` lets the app choose: SFTP, then commands with SCP.
    pub files_protocol: Option<FilesProtocolItem>,
    /// A port for files that is not the shell's: a connection of its own.
    pub files_port: Option<u16>,
    pub files_name_encoding: Option<String>,
    /// `[session] log`: the session's output written to a file, where the settings say.
    pub session_log: Option<bool>,
    /// The legacy key exchanges and ciphers, offered after the modern ones (ADR-019). It
    /// weakens the connection.
    pub legacy_algorithms: Option<bool>,
    /// A local shell's program (SSH-108); `null` for the settings' shell.
    #[serde(default)]
    pub program: Option<String>,
    /// Its arguments, each one.
    #[serde(default)]
    pub args: Option<Vec<String>>,
}

impl ConnectionFields {
    pub(crate) fn of(server: &ServerFile) -> Self {
        let terminal = server.terminal.clone().unwrap_or_default();
        let session = server.session.clone().unwrap_or_default();
        let files = server.files.clone().unwrap_or_default();
        Self {
            name: server.name.clone().unwrap_or_default(),
            description: server.description.clone(),
            tags: server.tags.clone(),
            env: server.env.clone(),
            protocol: server.protocol.unwrap_or_default().into(),
            host: server.host.clone(),
            port: server.port,
            user: server.user.clone(),
            auth: server
                .auth
                .as_ref()
                .map(|methods| methods.iter().copied().map(Into::into).collect()),
            identity_file: server.identity_file.clone(),
            certificate: server.certificate.clone(),
            password: server
                .password
                .as_ref()
                .map(|reference| reference.secret.clone()),
            tunnel: server.tunnel.clone(),
            knock: server.knock.as_ref().map(|steps| {
                steps
                    .iter()
                    .map(|step| KnockItem {
                        port: step.port,
                        udp: step.protocol == Some(KnockProtocol::Udp),
                    })
                    .collect()
            }),
            knock_pause_ms: server.knock_pause_ms,
            forwards: server
                .forwards
                .as_ref()
                .map(|forwards| forwards.iter().map(ForwardItem::from).collect()),
            tools: server
                .tools
                .as_ref()
                .map(|tools| tools.iter().map(ToolUseItem::from).collect()),
            connect_timeout: server.connect_timeout,
            keepalive_interval: server.keepalive_interval,
            keepalive_count: server.keepalive_count,
            terminal_type: terminal.term_type,
            terminal_encoding: terminal.encoding,
            terminal_scheme: terminal.scheme,
            terminal_highlight: terminal.highlight,
            session_command: session.command,
            session_start_directory: session.start_directory,
            session_env: session.env.map(|env| {
                env.into_iter()
                    .map(|(name, value)| EnvVarItem { name, value })
                    .collect()
            }),
            session_login_commands: session.login_commands,
            agent_forwarding: session.agent_forwarding,
            x11: session.x11,
            files_protocol: files.protocol.map(Into::into),
            files_port: files.port,
            files_name_encoding: files.name_encoding,
            session_log: session.log,
            legacy_algorithms: server.legacy_algorithms,
            program: server.program.clone(),
            args: server.args.clone(),
        }
    }

    /// Writes these values into `server`, keeping everything else it says. A protocol left at
    /// SSH that the file did not write stays unwritten. A Telnet server keeps none of the
    /// fields only SSH has: written in its file, they would be an error.
    pub(crate) fn apply_to(self, server: &mut ServerFile) {
        server.name = said(Some(self.name));
        server.description = said(self.description);
        server.tags = self
            .tags
            .map(|tags| tags.into_iter().filter_map(|tag| said(Some(tag))).collect());
        server.env = said(self.env);
        server.protocol = match (self.protocol, server.protocol) {
            (ProtocolItem::Ssh, None) => None,
            (protocol, _) => Some(protocol.into()),
        };
        server.host = self.host.trim().to_owned();
        server.port = self.port;
        server.user = said(self.user);
        server.auth = self
            .auth
            .filter(|methods| !methods.is_empty())
            .map(|methods| methods.into_iter().map(Into::into).collect());
        server.identity_file = said(self.identity_file);
        server.certificate = said(self.certificate);
        server.password = said(self.password).map(PasswordRef::new);
        // `""` is said: no profile, whatever a folder says.
        server.tunnel = self.tunnel.map(|name| name.trim().to_owned());
        server.knock = self.knock.map(|steps| {
            steps
                .into_iter()
                .map(|step| KnockStep {
                    port: step.port,
                    protocol: step.udp.then_some(KnockProtocol::Udp),
                })
                .collect()
        });
        server.knock_pause_ms = self.knock_pause_ms;
        server.forwards = self.forwards.map(|forwards| {
            forwards
                .into_iter()
                .map(|forward| spelaionssh_config::ForwardEntry {
                    kind: forward.kind.into(),
                    port: forward.port,
                    to_host: forward
                        .to_host
                        .map(|host| host.trim().to_owned())
                        .filter(|host| !host.is_empty()),
                    to_port: forward.to_port,
                    // Written only when on: absent is off.
                    with_session: forward.with_session.then_some(true),
                })
                .collect()
        });
        server.tools = self
            .tools
            .map(|tools| tools.into_iter().map(Into::into).collect());
        server.connect_timeout = self.connect_timeout;
        server.keepalive_interval = self.keepalive_interval;
        server.keepalive_count = self.keepalive_count;
        let terminal = TerminalSection {
            term_type: said(self.terminal_type),
            encoding: said(self.terminal_encoding),
            scheme: said(self.terminal_scheme),
            highlight: self.terminal_highlight,
        };
        server.terminal = (terminal != TerminalSection::default()).then_some(terminal);
        let session = SessionSection {
            command: said(self.session_command),
            start_directory: said(self.session_start_directory),
            env: self
                .session_env
                .filter(|env| env.iter().any(|var| !var.name.trim().is_empty()))
                .map(|env| {
                    env.into_iter()
                        .filter_map(|var| said(Some(var.name)).map(|name| (name, var.value)))
                        .collect()
                }),
            login_commands: self
                .session_login_commands
                .map(|lines| {
                    lines
                        .into_iter()
                        .filter(|line| !line.trim().is_empty())
                        .collect::<Vec<_>>()
                })
                .filter(|lines| !lines.is_empty()),
            agent_forwarding: self.agent_forwarding,
            x11: self.x11,
            log: self.session_log,
        };
        server.session = (session != SessionSection::default()).then_some(session);
        let files = FilesSection {
            protocol: self.files_protocol.map(Into::into),
            port: self.files_port,
            name_encoding: said(self.files_name_encoding),
        };
        server.files = (files != FilesSection::default()).then_some(files);
        server.legacy_algorithms = self.legacy_algorithms;
        // Only a local shell names a program (SSH-108), and it keeps nothing only a server has:
        // written in its file, those would be an error.
        let local = server.protocol == Some(Protocol::Local);
        server.program = if local { said(self.program) } else { None };
        server.args = match (local, &server.program) {
            (true, Some(_)) => self.args.filter(|args| !args.is_empty()),
            _ => None,
        };
        if local {
            server.host = String::new();
            server.port = None;
            server.tunnel = None;
            server.knock = None;
            server.knock_pause_ms = None;
            server.forwards = None;
            server.connect_timeout = None;
            server.keepalive_interval = None;
            server.keepalive_count = None;
            server.tools = None;
            server.before_connect = None;
            server.container = None;
        }
        if matches!(server.protocol, Some(Protocol::Telnet | Protocol::Local)) {
            server.user = None;
            server.auth = None;
            server.identity_file = None;
            server.certificate = None;
            server.password = None;
            server.legacy_algorithms = None;
            server.session = None;
            server.files = None;
        }
    }
}

/// A value a server takes from a folder above it, for the editor to show as inherited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct InheritedItem {
    /// The field as the files write it: `user`, `terminal.type`, `session.env.LANG`.
    pub field: String,
    /// Its value as written there (a variable is not replaced).
    pub value: String,
    /// The folder file it comes from, under the personal folder, with `/`.
    pub from: String,
}

/// The value of `field` in the merged `server`, as a text for the editor.
fn shown(server: &ServerFile, field: &Field) -> Option<String> {
    let number = |value: Option<u32>| value.map(|value| value.to_string());
    let flag = |value: Option<bool>| value.map(|value| value.to_string());
    let terminal = server.terminal.clone().unwrap_or_default();
    let session = server.session.clone().unwrap_or_default();
    let files = server.files.clone().unwrap_or_default();
    match field {
        Field::Name | Field::Description | Field::Host | Field::Certificate => None,
        Field::Tags => server.tags.as_ref().map(|tags| tags.join(", ")),
        Field::Protocol => server.protocol.map(|protocol| match protocol {
            Protocol::Ssh => "ssh".to_owned(),
            Protocol::Telnet => "telnet".to_owned(),
            Protocol::Local => "local".to_owned(),
        }),
        Field::Env => server.env.clone(),
        Field::Port => server.port.map(|port| port.to_string()),
        Field::User => server.user.clone(),
        Field::Auth => server.auth.as_ref().map(|methods| {
            methods
                .iter()
                .map(|method| match method {
                    AuthMethod::Agent => "agent",
                    AuthMethod::Key => "key",
                    AuthMethod::Password => "password",
                    AuthMethod::KeyboardInteractive => "keyboard-interactive",
                })
                .collect::<Vec<_>>()
                .join(", ")
        }),
        Field::IdentityFile => server.identity_file.clone(),
        Field::Password => server
            .password
            .as_ref()
            .map(|reference| reference.secret.clone()),
        Field::Tunnel => server.tunnel.clone(),
        Field::KeepaliveInterval => number(server.keepalive_interval),
        Field::KeepaliveCount => number(server.keepalive_count),
        Field::ConnectTimeout => number(server.connect_timeout),
        Field::Knock => server.knock.as_ref().map(|steps| {
            steps
                .iter()
                .map(|step| match step.protocol {
                    Some(KnockProtocol::Udp) => format!("{}/udp", step.port),
                    Some(KnockProtocol::Tcp) | None => step.port.to_string(),
                })
                .collect::<Vec<_>>()
                .join(", ")
        }),
        Field::KnockPauseMs => number(server.knock_pause_ms),
        Field::LegacyAlgorithms => flag(server.legacy_algorithms),
        Field::TerminalType => terminal.term_type,
        Field::TerminalEncoding => terminal.encoding,
        Field::TerminalScheme => terminal.scheme,
        Field::TerminalHighlight => terminal.highlight.map(|rules| rules.join(", ")),
        Field::SessionCommand => session.command,
        Field::SessionStartDirectory => session.start_directory,
        Field::SessionEnv(name) => session.env.and_then(|env| env.get(name).cloned()),
        Field::SessionAgentForwarding => flag(session.agent_forwarding),
        Field::SessionX11 => flag(session.x11),
        Field::SessionLoginCommands => session.login_commands.map(|lines| lines.join("; ")),
        Field::FilesProtocol => files.protocol.map(|protocol| match protocol {
            FilesProtocol::Sftp => "sftp".to_owned(),
            FilesProtocol::Scp => "scp".to_owned(),
        }),
        Field::FilesPort => files.port.map(|port| port.to_string()),
        Field::FilesNameEncoding => files.name_encoding,
        Field::SessionLog => flag(session.log),
        Field::BeforeConnect => server.before_connect.clone(),
        Field::Tools => server.tools.as_ref().map(|tools| {
            tools
                .iter()
                .map(|tool| {
                    let mut text = match tool.port {
                        Some(port) => format!("{}:{port}", tool.name),
                        None => tool.name.clone(),
                    };
                    if let Some(path) = &tool.path {
                        text.push_str(path);
                    }
                    if tool.open == Some(true) {
                        text.push_str(" (opens)");
                    }
                    text
                })
                .collect::<Vec<_>>()
                .join(", ")
        }),
        Field::Forwards => server.forwards.as_ref().map(|forwards| {
            forwards
                .iter()
                .map(forward_text)
                .collect::<Vec<_>>()
                .join(", ")
        }),
    }
}

/// A text the person left empty is not said.
/// A forward as the editor shows an inherited one: `local 8080 → db:5432`, `dynamic 1080`.
fn forward_text(forward: &spelaionssh_config::ForwardEntry) -> String {
    let kind = match forward.kind {
        spelaionssh_config::ForwardKind::Local => "local",
        spelaionssh_config::ForwardKind::Remote => "remote",
        spelaionssh_config::ForwardKind::Dynamic => "dynamic",
    };
    match (&forward.to_host, forward.to_port) {
        (Some(host), Some(port)) => format!("{kind} {} → {host}:{port}", forward.port),
        _ => format!("{kind} {}", forward.port),
    }
}

pub(crate) fn said(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// The team folders open now: none while their list does not load (its problem).
pub(crate) fn open_folders(personal: &Path) -> (Vec<FolderRoot>, Option<String>) {
    match open_team_folders(personal) {
        Ok(folders) => (folders, None),
        Err(problem) => (Vec::new(), Some(problem.to_string())),
    }
}

/// The personal folder and the open team folders, loaded.
pub(crate) fn load_all(personal: &Path) -> Config {
    Config::load(personal, &open_folders(personal).0)
}

pub(crate) fn load() -> CmdResult<Config> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    Ok(load_all(&personal))
}

/// The server's own file, read, in any layer: it must load.
fn own_server(config: &Config, key: &ConnectionKey) -> CmdResult<ServerFile> {
    if let Some(server) = config.server(key) {
        return Ok(server.clone());
    }
    let listed = config
        .list()
        .into_iter()
        .find(|summary| summary.key == *key);
    match listed.map(|summary| summary.listing) {
        Some(Listing::Broken(problem)) => Err(CommandError::DoesNotLoad {
            problem: FileProblemItem::from(&problem),
        }),
        Some(Listing::Unreachable { .. }) => Err(CommandError::TeamFolderUnreachable {
            folder: key.folder.as_ref().map(root_text).unwrap_or_default(),
        }),
        Some(Listing::Server(_)) | None => Err(CommandError::NotFound),
    }
}

/// A connection that was added, and what was removed from its path first (ADR-040).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AddedConnectionItem {
    pub key: ConnectionKeyItem,
    pub cleared: Vec<ClearedItem>,
}

/// Saves `server` as a new connection in `folder` (`None`: personal) named after `name` (its
/// host when it has no name), with a free id there.
fn save_new(
    sessions: &Sessions,
    config: &Config,
    folder: Option<FolderRoot>,
    name: &str,
    server: &ServerFile,
) -> CmdResult<AddedConnectionItem> {
    let id = config.new_id_in(folder.as_ref(), name);
    let key = ConnectionKey { folder, id };
    let created = sessions.reloaded_core()?.create_server(&key, server);
    sessions.reloaded_core()?;
    Ok(AddedConnectionItem {
        key: ConnectionKeyItem::from(&key),
        cleared: cleared_for(key.id.as_str(), created.map_err(layer_error)?.cleared),
    })
}

/// Every connection and named folder, personal and of every open team folder, sorted by key;
/// and the open team folders with where each one's trust stands.
#[command]
pub async fn list_connections() -> CmdResult<ConnectionTree> {
    connection_tree()
}

/// What a read of the tree left out because its file could not be read: `watch` has it read again
/// once it can be.
static UNREAD: UnreadFiles = UnreadFiles::new();

/// The tree, from the files as they are now.
pub(crate) fn connection_tree() -> CmdResult<ConnectionTree> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let (entries, teams_problem) = match open_team_folder_entries(&personal) {
        Ok(entries) => (entries, None),
        Err(problem) => {
            UNREAD.keep(std::slice::from_ref(&problem));
            (Vec::new(), Some((&problem).into()))
        }
    };
    let roots: Vec<FolderRoot> = entries.iter().map(|entry| entry.root.clone()).collect();
    let config = Config::load(&personal, &roots);
    UNREAD.keep(&config.problems());
    let teams = entries
        .iter()
        .map(|entry| (&entry.root, entry.read_only))
        .map(|(root, read_only)| TeamFolderItem {
            read_only,
            root: root_text(root),
            name: root.as_path().file_name().map_or_else(
                || root_text(root),
                |name| name.to_string_lossy().into_owned(),
            ),
            trust: match config.folder_trust(root) {
                FolderTrust::Trusted { review } => TeamTrustItem::Trusted {
                    changes: u32::try_from(review.len()).unwrap_or(u32::MAX),
                },
                FolderTrust::Unreachable => TeamTrustItem::Unreachable,
                FolderTrust::Untrusted | FolderTrust::NotOpen => TeamTrustItem::Untrusted,
            },
        })
        .collect();
    let lookup = crate::tools::ToolLookup::of(&config);
    let connections = config
        .list()
        .iter()
        .map(|summary| ConnectionItem {
            key: ConnectionKeyItem::from(&summary.key),
            listing: match &summary.listing {
                Listing::Server(server) => {
                    let inherited = config.inherited(&summary.key).ok();
                    let merged = inherited.as_ref().map(|inherited| inherited.server());
                    ConnectionListing::Server {
                        name: server.name.clone(),
                        description: server.description.clone(),
                        tags: server.tags.clone(),
                        protocol: server.protocol.into(),
                        host: server.host.clone(),
                        user: merged.and_then(|server| server.user.clone()),
                        tools: lookup.server_tools(
                            merged
                                .and_then(|server| server.tools.as_deref())
                                .unwrap_or_default(),
                        ),
                        environment: server.env.as_deref().and_then(|label| {
                            config
                                .environment_badge(label)
                                .map(|badge| EnvironmentItem::of(label, badge))
                        }),
                    }
                }
                Listing::Broken(problem) => ConnectionListing::Broken {
                    problem: problem.into(),
                },
                Listing::Unreachable { host } => {
                    ConnectionListing::Unreachable { host: host.clone() }
                }
            },
        })
        .collect();
    let folders = config
        .folders()
        .into_iter()
        .filter(|folder| !folder.path.is_empty())
        .map(|folder| match folder.listing {
            FolderListing::Folder { name, description } => FolderItem {
                team: folder.layer.as_ref().map(root_text),
                path: folder.path,
                name,
                description,
                problem: None,
            },
            FolderListing::Broken(problem) => FolderItem {
                team: folder.layer.as_ref().map(root_text),
                name: folder
                    .path
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                path: folder.path,
                description: None,
                problem: Some((&problem).into()),
            },
        })
        .collect();
    Ok(ConnectionTree {
        clusters: crate::clusters::tree_items(&config),
        connections,
        folders,
        teams,
        teams_problem,
        figures: crate::server_figures::FiguresShownItem::of(&config, &roots),
    })
}

/// Where a connection that moved is, and what the person must know did not follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionMovedItem {
    pub key: ConnectionKeyItem,
    /// It, by its new id, when agents had access to it and have no more.
    pub agents_off: Vec<String>,
    /// It, by its new id, when the keychain did not move its saved password.
    pub passwords_lost: Vec<String>,
    /// The ids where the keychain may still hold a password that is not of the server there.
    pub passwords_left: Vec<String>,
}

/// Moves a connection's file into `folder` (a directory of `servers/`, `""` for the top) of
/// the layer `team` (`null`: personal), keeping its file's name. A server already there is never
/// overwritten; into a team folder it is one new file there. What names it by its place follows
/// it, or the move is refused (SSH-314).
#[command]
pub async fn move_connection(
    key: ConnectionKeyItem,
    folder: String,
    team: Option<String>,
    app: tauri::AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ConnectionMovedItem> {
    let key = ConnectionKey::from(key);
    let file_name = key.id.as_str().rsplit('/').next().unwrap_or_default();
    let folder = folder.trim_matches('/');
    let to = ConnectionId::new(if folder.is_empty() {
        file_name.to_owned()
    } else {
        format!("{folder}/{file_name}")
    });
    let to = ConnectionKey {
        folder: team.map(|root| FolderRoot::new(PathBuf::from(root))),
        id: to,
    };
    let sessions = sessions(&state)?;
    let change = || {
        let changed = sessions.reloaded_core()?.move_server(&key, &to);
        sessions.reloaded_core()?;
        changed.map_err(server_change_error)
    };
    let changed = crate::folders::moving(&app, change, |changed| &changed.moved.servers).await?;
    Ok(ConnectionMovedItem {
        key: (&to).into(),
        agents_off: ids(&changed.moved.agents_off),
        passwords_lost: ids(&changed.passwords_lost),
        passwords_left: ids(&changed.passwords_left),
    })
}

/// The values the dialog edits, from the connection's own file.
#[command]
pub async fn connection_fields(key: ConnectionKeyItem) -> CmdResult<ConnectionFields> {
    let config = load()?;
    let server = own_server(&config, &key.into())?;
    Ok(ConnectionFields::of(&server))
}

/// What a personal connection takes from the folders above it: every field it does not say
/// itself that a `_folder.toml` does, with that file. A field neither says has its default.
#[command]
pub async fn connection_inherited(key: ConnectionKeyItem) -> CmdResult<Vec<InheritedItem>> {
    let config = load()?;
    let key = ConnectionKey::from(key);
    own_server(&config, &key)?;
    let inherited = config
        .inherited(&key)
        .map_err(|error| crate::reasons::resolve(error).into_error(crate::reasons::unreadable))?;
    Ok(inherited_items(&config, key.folder.as_ref(), &inherited))
}

/// What `inherited` takes from the folders above it, each value with its file, by the path under
/// its layer.
pub(crate) fn inherited_items(
    config: &Config,
    layer: Option<&FolderRoot>,
    inherited: &InheritedServer,
) -> Vec<InheritedItem> {
    let base = layer.map_or_else(
        || config.personal_folder().to_path_buf(),
        |root| root.as_path().join(spelaionssh_config::TEAM_DIR),
    );
    inherited
        .origins()
        .filter(|(_, file)| *file != inherited.file())
        .filter_map(|(field, file)| {
            let value = shown(inherited.server(), field)?;
            let from = file.strip_prefix(&base).unwrap_or(file);
            Some(InheritedItem {
                field: field.to_string(),
                value,
                from: from
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
            })
        })
        .collect()
}

/// Saves a new connection in `team` (`null`: personal).
#[command]
pub async fn add_connection(
    fields: ConnectionFields,
    team: Option<String>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<AddedConnectionItem> {
    let config = load()?;
    let name = said(Some(fields.name.clone())).unwrap_or_else(|| fields.host.trim().to_owned());
    let mut server = ServerFile::new(String::new());
    fields.apply_to(&mut server);
    save_new(
        sessions(&state)?,
        &config,
        team.map(|root| FolderRoot::new(PathBuf::from(root))),
        &name,
        &server,
    )
}

/// Saves the dialog's values into a connection's file, in its layer, keeping its comments and
/// whatever else it says. The password saved for it is forgotten when it is another server now; its
/// entry when it is not read any more and the keychain may still hold it.
#[command]
pub async fn edit_connection(
    key: ConnectionKeyItem,
    fields: ConnectionFields,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    let config = load()?;
    let key = ConnectionKey::from(key);
    let mut server = own_server(&config, &key)?;
    fields.apply_to(&mut server);
    let sessions = sessions(&state)?;
    let password = sessions.reloaded_core()?.save_server(&key, &server);
    sessions.reloaded_core()?;
    Ok(match password.map_err(server_save_error)? {
        LeftPassword::MayRemain => vec![server_password_entry(&key)],
        LeftPassword::Removed | LeftPassword::None => Vec::new(),
    })
}

/// Saves a copy of a connection under `name`, in the same layer, with everything else it says.
#[command]
pub async fn duplicate_connection(
    key: ConnectionKeyItem,
    name: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<AddedConnectionItem> {
    let config = load()?;
    let key = ConnectionKey::from(key);
    let mut server = own_server(&config, &key)?;
    server.name = said(Some(name.clone()));
    save_new(sessions(&state)?, &config, key.folder, &name, &server)
}

/// Deletes a connection's file, in its layer, whether it loads or not, with its saved password
/// and what agents could do on it; its id when the keychain may still hold that password.
#[command]
pub async fn delete_connection(
    key: ConnectionKeyItem,
    app: tauri::AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    let sessions = sessions(&state)?;
    let key = ConnectionKey::from(key);
    let left = sessions.reloaded_core()?.delete_server(&key);
    sessions.reloaded_core()?;
    let left = left.map_err(server_change_error)?;
    crate::at_hand::record(&app, crate::at_hand::Change::Deleted(vec![key])).await;
    Ok(ids(&left))
}

/// Opens an open team folder read-only, or not: the person's choice for that folder. Read-only,
/// it is never offered as a place to save, and nothing in it is changed from here.
#[command]
pub async fn set_team_folder_read_only(
    root: String,
    read_only: bool,
    app: tauri::AppHandle,
) -> CmdResult<()> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    spelaionssh_config::set_team_folder_read_only(&personal, &FolderRoot::new(root), read_only)
        .map_err(folder_error)?;
    changed_here(&app);
    Ok(())
}

pub(crate) fn root_text(root: &FolderRoot) -> String {
    root.as_path().to_string_lossy().into_owned()
}

/// One field of a review, as written before and after (`null`: not there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FieldChangeItem {
    pub field: String,
    pub before: Option<String>,
    pub after: Option<String>,
    /// The change turns on a field that weakens the connection (ADR-019): the configuration's
    /// `weakens_connection`, shown as a mark. Never read back: accepting compares
    /// only the field and its values.
    #[serde(default, skip_deserializing)]
    pub weakens_connection: bool,
}

/// What of a team folder an item of the review is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReviewItemKind {
    Server {
        id: String,
    },
    FolderFile {
        path: String,
    },
    Profile {
        name: String,
    },
    Cluster {
        id: String,
    },
    /// A snippet of `snippets/` (ADR-031).
    Snippet {
        id: String,
    },
    ConnectionTypes,
    KnownHosts,
}

/// An item of a team folder that is not as it was when trusted, field by field. The page
/// sends back the items the person accepted as it was shown them; the configuration accepts
/// them only if they are still exactly so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItemView {
    pub item: ReviewItemKind,
    /// Its file under `.spelaion/`.
    pub file: String,
    pub changes: Vec<FieldChangeItem>,
    /// Accepting it removes the agent access an earlier server left at its path
    /// (`Config::accepting_removes_access`). Never read back, as `weakens_connection`.
    #[serde(default, skip_deserializing)]
    pub removes_agent_access: bool,
}

impl ReviewItemView {
    fn of(review: ItemReview, config: &Config, root: &FolderRoot) -> Self {
        let path = match &review.item {
            ReviewItem::Server(id) => Some(ItemPath::Server(ConnectionKey::in_folder(
                root.clone(),
                id.clone(),
            ))),
            ReviewItem::Cluster(id) => Some(ItemPath::Cluster(ClusterKey::in_folder(
                root.clone(),
                id.clone(),
            ))),
            ReviewItem::FolderFile(_)
            | ReviewItem::Profile(_)
            | ReviewItem::Snippet(_)
            | ReviewItem::ConnectionTypes
            | ReviewItem::KnownHosts => None,
        };
        Self {
            removes_agent_access: path.is_some_and(|path| config.accepting_removes_access(&path)),
            file: review.item.label(),
            item: match review.item {
                ReviewItem::Server(id) => ReviewItemKind::Server { id: id.to_string() },
                ReviewItem::FolderFile(path) => ReviewItemKind::FolderFile { path },
                ReviewItem::Profile(name) => ReviewItemKind::Profile { name },
                ReviewItem::Cluster(id) => ReviewItemKind::Cluster { id },
                ReviewItem::Snippet(id) => ReviewItemKind::Snippet { id },
                ReviewItem::ConnectionTypes => ReviewItemKind::ConnectionTypes,
                ReviewItem::KnownHosts => ReviewItemKind::KnownHosts,
            },
            changes: review
                .changes
                .into_iter()
                .map(|change| FieldChangeItem {
                    weakens_connection: spelaionssh_config::weakens_connection(&change),
                    field: change.field,
                    before: change.before,
                    after: change.after,
                })
                .collect(),
        }
    }
}

/// What was shown, as the configuration compares it.
impl From<ReviewItemView> for ItemReview {
    fn from(view: ReviewItemView) -> Self {
        Self {
            item: match view.item {
                ReviewItemKind::Server { id } => ReviewItem::Server(ConnectionId::new(id)),
                ReviewItemKind::FolderFile { path } => ReviewItem::FolderFile(path),
                ReviewItemKind::Profile { name } => ReviewItem::Profile(name),
                ReviewItemKind::Cluster { id } => ReviewItem::Cluster(id),
                ReviewItemKind::Snippet { id } => ReviewItem::Snippet(id),
                ReviewItemKind::ConnectionTypes => ReviewItem::ConnectionTypes,
                ReviewItemKind::KnownHosts => ReviewItem::KnownHosts,
            },
            changes: view
                .changes
                .into_iter()
                .map(|change| FieldChange {
                    field: change.field,
                    before: change.before,
                    after: change.after,
                })
                .collect(),
        }
    }
}

fn folder_error(error: OpenFolderError) -> CommandError {
    crate::reasons::folder_not_opened(crate::reasons::open_folder(error))
}

fn trust_error(error: TrustError) -> CommandError {
    crate::reasons::trust(error).into_error(crate::reasons::trust_not_recorded)
}

/// Opens the team folder at `path` (its root, or its `.spelaion` directory), remembered for the
/// next start: its connections are listed, and nothing of it is used until it is trusted.
/// Returns its root.
#[command]
pub async fn open_team_folder(path: String, app: tauri::AppHandle) -> CmdResult<String> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let root = spelaionssh_config::open_team_folder(&personal, Path::new(path.trim()))
        .map_err(folder_error)?;
    changed_here(&app);
    Ok(root_text(&root))
}

/// Closes an open team folder: it is listed no more, and its trust is kept.
#[command]
pub async fn close_team_folder(root: String, app: tauri::AppHandle) -> CmdResult<()> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    spelaionssh_config::close_team_folder(&personal, &FolderRoot::new(root))
        .map_err(folder_error)?;
    changed_here(&app);
    Ok(())
}

/// Trusts an open team folder as it is now (ADR-014): its items' snapshots are recorded in the
/// personal folder. What was removed from the paths of its servers and clusters first (ADR-040).
#[command]
pub async fn trust_team_folder(
    root: String,
    app: tauri::AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<ClearedItem>> {
    let sessions = sessions(&state)?;
    let accepted = sessions
        .reloaded_core()?
        .trust_folder(&FolderRoot::new(root));
    sessions.reloaded_core()?;
    let accepted = accepted.map_err(trust_error)?;
    changed_here(&app);
    Ok(cleared_items(&accepted.cleared))
}

/// Every item of a trusted team folder that is not as it was then, field by field.
#[command]
pub async fn team_folder_review(root: String) -> CmdResult<Vec<ReviewItemView>> {
    let root = FolderRoot::new(root);
    let config = load()?;
    match config.folder_trust(&root) {
        FolderTrust::Trusted { review } => Ok(review
            .into_iter()
            .map(|review| ReviewItemView::of(review, &config, &root))
            .collect()),
        FolderTrust::Unreachable => Err(CommandError::TeamFolderUnreachable {
            folder: root_text(&root),
        }),
        FolderTrust::Untrusted | FolderTrust::NotOpen => Err(CommandError::TeamFolderUntrusted {
            folder: root_text(&root),
        }),
    }
}

/// Accepts the items the person was shown, each exactly as shown: if one is no longer so,
/// nothing is accepted ([`CommandError::ChangedSinceShown`]) and the review is shown again. What
/// was removed from the paths of the new servers and clusters first (ADR-040).
#[command]
pub async fn accept_team_changes(
    root: String,
    items: Vec<ReviewItemView>,
    app: tauri::AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<ClearedItem>> {
    let shown: Vec<ItemReview> = items.into_iter().map(Into::into).collect();
    let sessions = sessions(&state)?;
    let accepted = sessions
        .reloaded_core()?
        .accept_items(&FolderRoot::new(root), &shown);
    sessions.reloaded_core()?;
    let accepted = accepted.map_err(trust_error)?;
    changed_here(&app);
    Ok(cleared_items(&accepted.cleared))
}

/// Every few seconds, tells every window when a file of the connections changed on disk (a
/// pull, a share, another program), so the tree and its team folders' state are read again
/// without a restart. Only names, sizes and times are compared; a file that could not be read is
/// tried again too, as those are the same once it can be (SSH-374).
pub fn watch(app: tauri::AppHandle) {
    use tauri_specta::Event as _;
    let Some(personal) = personal_folder() else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("connections-watch".into())
        .spawn(move || {
            let fingerprint =
                || spelaionssh_config::files_fingerprint(&personal, &open_folders(&personal).0);
            let mut last = fingerprint();
            loop {
                std::thread::sleep(WATCH_INTERVAL);
                let now = fingerprint();
                if UNREAD.any_readable() || now != last {
                    last = now;
                    let _ = ConnectionsChanged.emit(&app);
                }
            }
        });
    if let Err(error) = spawned {
        eprintln!("could not watch the connections' files: {error}");
    }
}

/// Tells every window at once that the open team folders, or their trust, changed from here:
/// each reads the tree again now, not at the watcher's next look. A window that keeps its own
/// copy of the tree (the main window's, for the title bar's Servers menu and for naming a folder
/// to review) would otherwise miss a folder opened a moment ago.
pub(crate) fn changed_here(app: &tauri::AppHandle) {
    use tauri_specta::Event as _;
    let _ = ConnectionsChanged.emit(app);
}

/// How often the files are compared.
const WATCH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

/// A file of the connections changed on disk: every window reads the tree again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ConnectionsChanged;
