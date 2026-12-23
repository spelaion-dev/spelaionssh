//! The server file of ADR-017, as it is written: `servers/<id>.toml`. What a field means once
//! it is resolved is [`crate::Config::resolve`]'s; this is only what a file may say.

use std::path::Path;

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::problem::{FileProblem, ProblemKind};
use crate::{AuthMethod, KnockProtocol};

/// The `schema_version` this version of SpelaionSSH reads and writes.
pub const SCHEMA_VERSION: u32 = 1;

/// The address of a server file's JSON Schema, in the `#:schema` comment of every file the
/// app creates (editors with TOML support use it).
pub const SERVER_SCHEMA_URL: &str = "https://spelaion.dev/schema/ssh/server.schema.json";

/// The address of a folder file's JSON Schema (`_folder.toml`).
pub const FOLDER_SCHEMA_URL: &str = "https://spelaion.dev/schema/ssh/folder.schema.json";

/// The name of a folder file: in a directory of `servers/`, the defaults of every server in it
/// and below.
pub const FOLDER_FILE: &str = "_folder.toml";

/// A SpelaionSSH server: one file under `servers/`, its id its path there.
///
/// A server's file has no field for agent access: that is only the person's
/// `ssh/agents.toml`, so a team folder has nowhere to turn it on. Nor does it hold a secret: a
/// password is a reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "SpelaionSSH server")]
// `host` is required, but for a local shell (SSH-108), which has no server.
#[schemars(extend(
    "if" = {"properties": {"protocol": {"const": "local"}}, "required": ["protocol"]},
    "else" = {"required": ["host"]}
))]
pub struct ServerFile {
    /// The version of this file's format. A file of a newer version is refused, never
    /// rewritten.
    #[schemars(range(min = 1, max = 1))]
    pub schema_version: u32,
    /// The name shown to people. The file's name when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// For people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// For people: to find and group servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// `ssh` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<Protocol>,
    /// An environment type of `connection-types.toml`: `dev`, `test`, `prod` or the team's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    /// The server's name or address. Not for a local shell, which has no server.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host: String,
    /// 22 for SSH and 23 for Telnet when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The user to log in as, usually `${user.name}`. Not for Telnet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// The ways to authenticate, tried in order. `["agent"]` when absent. Not for Telnet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<Vec<AuthMethod>>,
    /// A private key, outside any repository; with an agent, the only key of it to offer.
    /// `~/` is the home folder. Not for Telnet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_file: Option<String>,
    /// An OpenSSH certificate of `identity_file`'s key, when it is not beside the key
    /// (`<key>-cert.pub`, which is found without this). This server's own: a folder cannot
    /// say it. `~/` is the home folder. Not for Telnet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
    /// Where the password is, never the password. Not for Telnet: the device asks, and the
    /// person answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<PasswordRef>,
    /// The name of a network profile of `tunnels/`; `""` for none, whatever a folder says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<String>,
    /// Seconds between keep-alives, for a server with no network profile. 15 when absent; 0
    /// sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive_interval: Option<u32>,
    /// Unanswered keep-alives before the connection is taken as down. 3 when absent; 0 never
    /// gives up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive_count: Option<u32>,
    /// Seconds to wait for the server to answer. 15 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub connect_timeout: Option<u32>,
    /// Ports to knock, in order, at the first address the route reaches (the server, or the
    /// first hop of its network profile) before connecting to it. `[]` for none, whatever a
    /// folder says. Not with a network profile that starts with a proxy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knock: Option<Vec<KnockStep>>,
    /// Milliseconds to wait after each knock, the last included. 200 when absent; at most
    /// 10000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(max = 10000))]
    pub knock_pause_ms: Option<u32>,
    /// Also offers this server the legacy key exchanges and ciphers (SHA-1 Diffie-Hellman,
    /// CBC, 3DES), after the modern ones, for old equipment that speaks nothing newer
    /// (ADR-019). It weakens the connection: someone on its path who can break those
    /// algorithms can read or change it. Only the server's own connection: never the hops of
    /// its network profile. SSH only. `false` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_algorithms: Option<bool>,
    /// The terminal the session asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalSection>,
    /// What the session starts with. Not for Telnet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionSection>,
    /// How the file explorer and transfers reach the server. Not for Telnet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<FilesSection>,
    /// The tools this server opens in (ADR-018), by name: never a program. `[]` for none,
    /// whatever a folder says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<ToolUse>>,
    /// One of the person's own tools (`ssh/tools.toml`), by name, that runs to its end before
    /// the session connects (ADR-018): never a program, never a tool the app brings. The first
    /// time a team folder asks for a given tool, the person is asked. `""` for none, whatever
    /// a folder says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_connect: Option<String>,
    /// A container on this server's host (CONT-6, SSH-96): opening the server goes straight
    /// into it, found by its name or a label when the session opens. This server's own: a
    /// folder cannot say it. Not for Telnet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<ContainerSection>,
    /// Port forwards started from the window, with no terminal needed (FWD-1, FWD-2, SSH-68).
    /// `[]` for none, whatever a folder says. SSH only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwards: Option<Vec<ForwardEntry>>,
    /// A local shell's program (WORK-8, ADR-015): a path, or a name found on this computer's
    /// `PATH`. Only a local shell of the personal folder may name one: a team folder never
    /// names a program to run. A folder cannot say it. When absent, the shell of the person's
    /// settings (`[local_shell]`), else this computer's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// The program's arguments, each one: no shell reads them. Only with `program`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
}

/// `[container]`: which container of the host to open, and what of it. Never a program: the
/// engine is one of two, run as the host's `PATH` finds it (ADR-015, ADR-022).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContainerSection {
    /// `docker` or `podman`; when absent, the host's `docker`, else its `podman`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<ContainerEngineName>,
    /// The container's name: letters, digits, `_`, `.` and `-`, starting with a letter or a
    /// digit. One of `name` and `label`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A label the container carries, `key=value`, so a container that is recreated or renamed
    /// is still found. One of `name` and `label`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// `shell` (when absent): the first of `bash` and `sh` it has; or `logs`, followed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<ContainerSessionKind>,
}

/// A container engine `[container]` may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ContainerEngineName {
    Docker,
    Podman,
}

/// What a saved container opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ContainerSessionKind {
    #[default]
    Shell,
    Logs,
}

impl ServerFile {
    /// A server at `host` with nothing else said: everything else takes its default.
    pub fn new(host: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            name: None,
            description: None,
            tags: None,
            protocol: None,
            env: None,
            host: host.into(),
            port: None,
            user: None,
            auth: None,
            identity_file: None,
            certificate: None,
            password: None,
            tunnel: None,
            keepalive_interval: None,
            keepalive_count: None,
            connect_timeout: None,
            knock: None,
            knock_pause_ms: None,
            legacy_algorithms: None,
            terminal: None,
            session: None,
            files: None,
            tools: None,
            before_connect: None,
            container: None,
            forwards: None,
            program: None,
            args: None,
        }
    }
}

/// `_folder.toml`: in a directory of `servers/`, the defaults of every server in it and below
/// (ADR-017). Any field of a server but `host`; its `name` and `description` are the folder's
/// own, and never a server's.
///
/// What a server inherits from it is [`crate::Config::inherited`]'s. Like a server's file, it
/// has no field for agent access and holds no secret.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "SpelaionSSH folder")]
pub struct FolderFile {
    /// The version of this file's format. A file of a newer version is refused, never
    /// rewritten.
    #[schemars(range(min = 1, max = 1))]
    pub schema_version: u32,
    /// The folder's name shown to people. The directory's name when absent. Not inherited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// For people: about the folder. Not inherited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// For every server below that does not list its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<Protocol>,
    /// An environment type of `connection-types.toml`: `dev`, `test`, `prod` or the team's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The user to log in as, usually `${user.name}`. Not applied to a Telnet server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// The ways to authenticate, tried in order. Not applied to a Telnet server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<Vec<AuthMethod>>,
    /// A private key, outside any repository. Not applied to a Telnet server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_file: Option<String>,
    /// Where the password is, never the password. Not applied to a Telnet server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<PasswordRef>,
    /// The name of a network profile of `tunnels/`; `""` for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive_interval: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub connect_timeout: Option<u32>,
    /// Ports to knock before connecting, for every server below that does not say its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knock: Option<Vec<KnockStep>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(max = 10000))]
    pub knock_pause_ms: Option<u32>,
    /// `legacy_algorithms` for every SSH server below that does not say its own (ADR-019).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_algorithms: Option<bool>,
    /// Merged field by field with the `[terminal]` of the folders below and the server's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalSection>,
    /// Merged field by field, and `env` variable by variable, with the `[session]` of the
    /// folders below and the server's. Not applied to a Telnet server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionSection>,
    /// Merged field by field with the `[files]` of the folders below and the server's. Not
    /// applied to a Telnet server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<FilesSection>,
    /// The tools every server below opens in, by name, unless it lists its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<ToolUse>>,
    /// The person's tool that runs before every server below connects, unless it names its
    /// own (`""`: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_connect: Option<String>,
    /// The forwards of every server in it and below, unless a folder below or the server says
    /// its own (a list replaces). Not applied to a Telnet server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwards: Option<Vec<ForwardEntry>>,
}

impl FolderFile {
    /// A folder file that says nothing yet.
    pub fn new() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Ssh,
    Telnet,
    /// A shell of this computer (WORK-8): no server, no route. Only the personal folder's: a
    /// team folder cannot hold one.
    Local,
}

/// What a forward does (FWD-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ForwardKind {
    /// Listens on this machine's `127.0.0.1:port` and connects to `to_host:to_port` from the
    /// server.
    Local,
    /// The server listens on its `127.0.0.1:port` and connects to `to_host:to_port` from this
    /// machine.
    Remote,
    /// A SOCKS5 proxy on this machine's `127.0.0.1:port`: each connection goes where it asks,
    /// from the server.
    Dynamic,
}

/// One of `[[forwards]]` (SSH-68): `{ type = "local", port = 8080, to_host = "db",
/// to_port = 5432 }`, or `{ type = "dynamic", port = 1080 }`. Listening is on `127.0.0.1` only
/// (FWD-3).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForwardEntry {
    #[serde(rename = "type")]
    pub kind: ForwardKind,
    /// The port to listen on; 0 lets the system (or, for a remote forward, the server) choose.
    pub port: u16,
    /// Where each connection goes: not for a dynamic forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_port: Option<u16>,
    /// `true`: it starts when a session of the server connects, on that session's connection,
    /// and stops when the server's last session closes (FWD-2, SSH-174). Absent or `false`: it
    /// starts only on its own, from the server's menu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with_session: Option<bool>,
}

impl ForwardEntry {
    /// It starts with the server's sessions (`with_session = true`).
    pub fn starts_with_session(&self) -> bool {
        self.with_session == Some(true)
    }
}

/// One port of `knock`: `{ port = 7000 }`, a TCP knock, or `{ port = 7001, protocol = "udp" }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnockStep {
    #[schemars(range(min = 1))]
    pub port: u16,
    /// `tcp` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<KnockProtocol>,
}

/// `[terminal]`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TerminalSection {
    /// The terminal type announced to the server (`TERM`). `xterm-256color` when absent.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub term_type: Option<String>,
    /// The character encoding of what the server sends. `utf-8` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// The color scheme (TERM-4, SSH-49): one of the person's own (`ssh/schemes/<name>.toml`) or
    /// a built-in one (`light`, `dark`). The person's default when absent; a name they do not
    /// have falls back to it, saying so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    /// Which of the person's highlighting rules (`[[terminal.highlight_rules]]` of
    /// `ssh/settings.toml`) this server's sessions use, by id (TERM-14); `[]` for none. The ones
    /// on in the settings when absent. Only in the personal folder: a team folder's is never used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<Vec<String>>,
}

/// `[session]`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionSection {
    /// A command to run instead of the shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The directory the shell starts in, and the file explorer opens in (TERM-10): absolute,
    /// or relative to the home directory; `~` is the home directory, and `~/` at its start stands
    /// for it. Not used by `command`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_directory: Option<String>,
    /// Environment variables to ask the server to set, in this order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, String>>,
    /// Forward the local SSH agent to the server. Off when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_forwarding: Option<bool>,
    /// Forward X11. Off when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x11: Option<bool>,
    /// Write the session's output to a file (TERM-8), where and how the person's settings say:
    /// `true` turns it on, `false` off. Absent, the settings' `every_session` decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<bool>,
    /// Lines sent after each login the person asked for (TERM-11, SSH-73): opening the server,
    /// or reconnecting it on request. In this order, each one line followed by Enter, and never
    /// again on their own. A list replaces a folder's. SSH only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_commands: Option<Vec<String>>,
}

/// `[files]` (FILE-9): how the file explorer and transfers reach the server.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilesSection {
    /// `sftp` or `scp`, forced. When absent: SFTP, and commands with SCP on a server that has
    /// no SFTP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<FilesProtocol>,
    /// The server's port for files when it is not the shell's: the files then go on a
    /// connection of their own, through the same route, never on the session's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub port: Option<u16>,
    /// The character encoding of the server's file names, for showing and typing them: a name
    /// stays the bytes the server gave. `utf-8` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_encoding: Option<String>,
}

/// One tool a server opens in (ADR-018): a tool's name, never a program, which only the person
/// defines (`ssh/tools.toml`) or the app brings (`rdp`, `vnc`, `browser`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolUse {
    /// The tool's name.
    pub name: String,
    /// The server's port the tool reaches; the tool's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub port: Option<u16>,
    /// It opens when the server is opened, instead of a terminal; at most one tool says so,
    /// and such a server needs no SSH on its target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
    /// `http` or `https`, for a tool whose arguments say `{scheme}` (the browser): `http` when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheme: Option<ToolScheme>,
    /// The page's path, for a tool whose arguments say `{path}` (the browser): it starts with
    /// `/` and holds only what a web address may, with no space or quote. `/` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 2048))]
    pub path: Option<String>,
}

/// `tools.scheme`: how a browser reaches the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ToolScheme {
    #[default]
    Http,
    Https,
}

impl ToolScheme {
    pub fn as_str(self) -> &'static str {
        match self {
            ToolScheme::Http => "http",
            ToolScheme::Https => "https",
        }
    }
}

/// `files.protocol`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FilesProtocol {
    Sftp,
    Scp,
}

/// `password = { secret = "<reference>" }`: where a password is, never the password
/// (ADR-008). The reference is kept as written; what it names is read when connecting.
///
/// A password written as text is refused with a message that does not repeat it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "toml::Value")]
#[schemars(!try_from, deny_unknown_fields)]
pub struct PasswordRef {
    /// `keychain`, `keychain:<name>`, `prompt`, `env:<VAR>`, `op://…` or `cmd:<command>`.
    pub secret: String,
}

impl PasswordRef {
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            secret: secret.into(),
        }
    }
}

impl TryFrom<toml::Value> for PasswordRef {
    type Error = &'static str;

    /// Every message here is fixed text: none repeats what was written, which may be a
    /// password.
    fn try_from(value: toml::Value) -> Result<Self, Self::Error> {
        const HOW: &str = "write `password = { secret = \"keychain\" }`, or another reference";
        let toml::Value::Table(table) = value else {
            return Err("a password is never written in a file: write where it is, \
                 `password = { secret = \"keychain\" }` (or `prompt`, `env:<VAR>`, …)");
        };
        let mut secret = None;
        for (key, value) in table {
            match (key.as_str(), value) {
                ("secret", toml::Value::String(reference)) => secret = Some(reference),
                ("secret", _) => {
                    return Err("`secret` is the reference's text: write it in quotes");
                }
                _ => {
                    return Err("`password` holds only `secret`: write it as `{ secret = \"…\" }`");
                }
            }
        }
        match secret {
            Some(secret) => Ok(Self { secret }),
            None => Err(HOW),
        }
    }
}

/// Reads a server file's text. `file` only names it in the problem.
///
/// The `schema_version` is read first: a newer one is [`ProblemKind::NewerVersion`] whatever
/// else the file holds, since a newer format may have fields this version does not know.
pub fn parse_server(file: &Path, text: &str) -> Result<ServerFile, FileProblem> {
    check_version(file, text)?;
    let server: ServerFile =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    // Only a local shell has no server to name (SSH-108); every other file says its host.
    if !text_has_key(text, "host") && server.protocol != Some(Protocol::Local) {
        return Err(FileProblem::new(
            file,
            ProblemKind::Invalid,
            "missing field `host`: write the server's name or address (only a local shell, \
             `protocol = \"local\"`, has none)",
        ));
    }
    Ok(server)
}

/// Whether `text`'s top level has `key`, whatever its value.
fn text_has_key(text: &str, key: &str) -> bool {
    toml::from_str::<toml::Table>(text).is_ok_and(|table| table.contains_key(key))
}

/// Reads a folder file's text (`_folder.toml`), as [`parse_server`] reads a server's. A `host`
/// in it is refused: a folder gives defaults, and a server's address is its own.
pub fn parse_folder(file: &Path, text: &str) -> Result<FolderFile, FileProblem> {
    #[derive(Deserialize)]
    struct Host {
        host: Option<toml::Spanned<toml::Value>>,
    }
    check_version(file, text)?;
    // Before the whole file, so the refusal says why rather than "unknown field".
    if let Ok(Host { host: Some(host) }) = toml::from_str::<Host>(text) {
        return Err(FileProblem::at(
            file,
            text,
            Some(host.span()),
            ProblemKind::Invalid,
            "a folder has no `host`: each server says its own",
        ));
    }
    toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))
}

/// The `schema_version` is read first: a newer one is [`ProblemKind::NewerVersion`] whatever
/// else the file holds, since a newer format may have fields this version does not know.
pub(crate) fn check_version(file: &Path, text: &str) -> Result<(), FileProblem> {
    #[derive(Deserialize)]
    struct Version {
        schema_version: Option<toml::Spanned<toml::Value>>,
    }
    let version: Version =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    let Some(version) = version.schema_version else {
        return Err(FileProblem::new(
            file,
            ProblemKind::Invalid,
            format!("missing field `schema_version`: write `schema_version = {SCHEMA_VERSION}`"),
        )
        .because(crate::problem::ProblemReason::MissingSchemaVersion {
            expected: SCHEMA_VERSION,
        }));
    };
    let span = Some(version.span());
    match version.into_inner() {
        toml::Value::Integer(found) if found > i64::from(SCHEMA_VERSION) => {
            return Err(FileProblem::at(
                file,
                text,
                span,
                ProblemKind::NewerVersion { found },
                format!(
                    "a newer version of SpelaionSSH wrote this file (schema_version {found}); \
                     this one reads up to {SCHEMA_VERSION}, and leaves the file as it is"
                ),
            )
            .because(crate::problem::ProblemReason::NewerVersion {
                found,
                reads: SCHEMA_VERSION,
            }));
        }
        toml::Value::Integer(found) if found >= 1 => {}
        _ => {
            return Err(FileProblem::at(
                file,
                text,
                span,
                ProblemKind::Invalid,
                format!("`schema_version` is {SCHEMA_VERSION}"),
            )
            .because(crate::problem::ProblemReason::WrongSchemaVersion {
                expected: SCHEMA_VERSION,
                found: None,
            }));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<ServerFile, FileProblem> {
        parse_server(Path::new("servers/x.toml"), text)
    }

    #[test]
    fn the_smallest_server_is_a_version_and_a_host() {
        let server = parse("schema_version = 1\nhost = \"h\"\n").unwrap();
        assert_eq!(server, ServerFile::new("h"));
    }

    #[test]
    fn every_field_reads() {
        let server = parse(
            r#"#:schema https://spelaion.dev/schema/ssh/server.schema.json
schema_version = 1
name = "Web"
description = "The web server"
tags = ["web", "eu"]
protocol = "ssh"
env = "prod"
host = "web.example"
port = 2222
user = "deploy"
auth = ["key", "agent", "password", "keyboard-interactive"]
identity_file = "~/.ssh/id_ed25519"
password = { secret = "keychain" }
tunnel = ""
keepalive_interval = 0
keepalive_count = 5
connect_timeout = 30

[terminal]
type = "vt100"
encoding = "iso-8859-1"

[session]
command = "sudo -iu app"
env = { LANG = "C.UTF-8", A = "1" }
agent_forwarding = true
x11 = false
"#,
        )
        .unwrap();
        assert_eq!(
            server.auth,
            Some(vec![
                AuthMethod::Key,
                AuthMethod::Agent,
                AuthMethod::Password,
                AuthMethod::KeyboardInteractive
            ])
        );
        assert_eq!(server.password, Some(PasswordRef::new("keychain")));
        let session = server.session.unwrap();
        let env: Vec<_> = session.env.unwrap().into_iter().collect();
        // In the file's order, not sorted.
        assert_eq!(
            env,
            [("LANG".into(), "C.UTF-8".into()), ("A".into(), "1".into())]
        );
    }

    #[test]
    fn an_unknown_field_is_an_error_with_its_line() {
        let problem = parse("schema_version = 1\nhost = \"h\"\n\nhots = \"x\"\n").unwrap_err();
        assert_eq!(problem.kind, ProblemKind::Invalid);
        assert_eq!(problem.line, Some(4));
        assert!(
            problem.message.contains("unknown field `hots`"),
            "{problem}"
        );

        let problem =
            parse("schema_version = 1\nhost = \"h\"\n[terminal]\ncolour = 1\n").unwrap_err();
        assert_eq!(problem.line, Some(4));
        assert!(problem.message.contains("`colour`"), "{problem}");
    }

    #[test]
    fn a_wrong_value_is_an_error_with_its_line() {
        let problem = parse("schema_version = 1\nhost = \"h\"\nport = 70000\n").unwrap_err();
        assert_eq!(problem.line, Some(3));
        let problem = parse("schema_version = 1\nhost = \"h\"\nprotocol = \"rdp\"\n").unwrap_err();
        assert_eq!(problem.line, Some(3));
        let problem = parse("schema_version = 1\nhost = \"h\"\nauth = [\"magic\"]\n").unwrap_err();
        assert_eq!(problem.line, Some(3));
        let problem = parse("schema_version = 1\nhost = \"h\"\nname = \n").unwrap_err();
        assert_eq!(problem.line, Some(3));
    }

    #[test]
    fn a_server_needs_a_host() {
        let problem = parse("schema_version = 1\nname = \"x\"\n").unwrap_err();
        assert!(problem.message.contains("`host`"), "{problem}");
    }

    #[test]
    fn a_newer_version_is_refused_and_an_older_or_missing_one_is_invalid() {
        // Even with fields this version does not know: a newer format may have them.
        let problem = parse("schema_version = 2\nhost = \"h\"\nnew_field = 1\n").unwrap_err();
        assert_eq!(problem.kind, ProblemKind::NewerVersion { found: 2 });
        assert_eq!(problem.line, Some(1));
        // The window words it from its values (SSH-153).
        let newer = crate::ProblemReason::NewerVersion {
            found: 2,
            reads: SCHEMA_VERSION,
        };
        assert_eq!(*problem.reason, newer);

        let missing = crate::ProblemReason::MissingSchemaVersion {
            expected: SCHEMA_VERSION,
        };
        let wrong = crate::ProblemReason::WrongSchemaVersion {
            expected: SCHEMA_VERSION,
            found: None,
        };
        for (text, reason) in [
            ("host = \"h\"\n", &missing),
            ("schema_version = 0\nhost = \"h\"\n", &wrong),
            ("schema_version = \"1\"\nhost = \"h\"\n", &wrong),
        ] {
            let problem = parse(text).unwrap_err();
            assert_eq!(problem.kind, ProblemKind::Invalid, "{text}");
            assert_eq!(&*problem.reason, reason, "{text}");
        }
        // An unknown field is named as a value, not inside a sentence.
        let problem = parse("schema_version = 1\nhots = \"h\"\n").unwrap_err();
        let unknown = crate::ProblemReason::UnknownField {
            field: "hots".into(),
        };
        assert_eq!(*problem.reason, unknown);
    }

    #[test]
    fn a_password_written_as_text_is_refused_without_repeating_it() {
        for text in [
            "schema_version = 1\nhost = \"h\"\npassword = \"hunter2\"\n",
            "schema_version = 1\nhost = \"h\"\npassword = 4815162342\n",
            "schema_version = 1\nhost = \"h\"\npassword = { value = \"hunter2\" }\n",
            "schema_version = 1\nhost = \"h\"\npassword = { secret = 4815162342 }\n",
            "schema_version = 1\nhost = \"h\"\npassword = { secret = \"keychain\", plain = \"hunter2\" }\n",
            // Misspelt, it is an unknown field: still not repeated.
            "schema_version = 1\nhost = \"h\"\npasword = \"hunter2\"\n",
            "schema_version = 1\nhost = \"h\"\n[session]\npassword = \"hunter2\"\n",
        ] {
            let problem = parse(text).unwrap_err();
            assert_eq!(problem.line, Some(text.lines().count()), "{text}");
            let shown = format!("{problem} {problem:?}");
            assert!(
                !shown.contains("hunter2") && !shown.contains("4815162342"),
                "{shown}"
            );
        }
    }

    /// A password in the wrong place: whatever the error says, in words or typed, it is not there.
    #[test]
    fn a_value_in_the_wrong_place_is_never_repeated() {
        for rest in [
            "port = \"hunter2\"\n",
            "port = 4815162342\n",
            "auth = \"hunter2\"\n",
            "auth = [\"hunter2\"]\n",
            "auth = [\"a`, expected hunter2\"]\n",
            "session = \"hunter2\"\n",
            "user = 4815162342\n",
            "user = 4815162342.5\n",
        ] {
            let text = format!("schema_version = 1\nhost = \"h\"\n{rest}");
            let problem = parse(&text).unwrap_err();
            assert_eq!(problem.line, Some(3), "{text}");
            let shown = format!("{problem} {problem:?}");
            assert!(
                !shown.contains("hunter2") && !shown.contains("4815162342"),
                "{shown}"
            );
        }
    }

    #[test]
    fn a_server_file_has_no_field_for_agent_access() {
        for text in [
            "schema_version = 1\nhost = \"h\"\nrun_commands = true\n",
            "schema_version = 1\nhost = \"h\"\nagent_access = { run_commands = true }\n",
            "schema_version = 1\nhost = \"h\"\n[access]\nread_files = true\n",
            "schema_version = 1\nhost = \"h\"\n[agents]\nwrite_files = true\n",
        ] {
            let problem = parse(text).unwrap_err();
            assert!(problem.message.contains("unknown field"), "{problem}");
        }
    }

    #[test]
    fn a_forward_without_its_fields_is_refused() {
        // `[[forwards]]` needs its fields.
        let text = "schema_version = 1\nhost = \"h\"\n[[forwards]]\nlocal = 1\n";
        assert!(parse(text).is_err(), "{text}");
    }

    #[test]
    fn a_server_names_its_container_and_a_folder_cannot() {
        let server = parse(
            "schema_version = 1\nhost = \"h\"\n[container]\nengine = \"podman\"\nlabel = \"app=web\"\nsession = \"logs\"\n",
        )
        .expect("a server with a container");
        let container = server.container.expect("its container");
        assert_eq!(container.engine, Some(ContainerEngineName::Podman));
        assert_eq!(container.label.as_deref(), Some("app=web"));
        assert_eq!(container.session, Some(ContainerSessionKind::Logs));
        // Never a program, and nothing it does not know.
        for refused in [
            "schema_version = 1\nhost = \"h\"\n[container]\nengine = \"/bin/sh\"\nname = \"x\"\n",
            "schema_version = 1\nhost = \"h\"\n[container]\nname = \"x\"\nprogram = \"sh\"\n",
        ] {
            assert!(parse(refused).is_err(), "{refused}");
        }
        let folder = "schema_version = 1\n[container]\nname = \"x\"\n";
        assert!(parse_folder(Path::new("_folder.toml"), folder).is_err());
    }

    #[test]
    fn forwards_are_read_with_their_fields_only() {
        let server = parse(
            "schema_version = 1\nhost = \"h\"\n[[forwards]]\ntype = \"local\"\nport = 8080\n\
             to_host = \"db\"\nto_port = 5432\n[[forwards]]\ntype = \"dynamic\"\nport = 1080\n",
        )
        .unwrap();
        let forwards = server.forwards.unwrap();
        assert_eq!(forwards[0].kind, ForwardKind::Local);
        assert_eq!(forwards[0].to_host.as_deref(), Some("db"));
        assert_eq!(forwards[1].kind, ForwardKind::Dynamic);
        assert!(
            !forwards[0].starts_with_session(),
            "absent: only from the menu"
        );
        // `with_session` (SSH-174): `true` starts it with the server's sessions.
        let with = parse(
            "schema_version = 1
host = \"h\"
[[forwards]]
type = \"dynamic\"
port = 1
             with_session = true
[[forwards]]
type = \"dynamic\"
port = 2
with_session = false
",
        )
        .unwrap()
        .forwards
        .unwrap();
        assert!(with[0].starts_with_session());
        assert!(!with[1].starts_with_session());
        // Listening on another address than 127.0.0.1 is not a field (FWD-3).
        assert!(
            parse(
                "schema_version = 1\nhost = \"h\"\n[[forwards]]\ntype = \"local\"\nport = 1\n\
                 bind = \"0.0.0.0\"\n"
            )
            .is_err()
        );
    }
}
