//! What an import from another program gives (CONN-7): the servers and network profiles it
//! would write into the personal folder, and the report of everything it does not import.
//! OpenSSH's `config` (`import_openssh`), PuTTY's saved sessions (`import_putty`) and
//! WinSSHTerm's connections file (`import_winsshterm`) all give one, and `save_import` writes
//! any of them the same way: only new files, never replacing one already there.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::folder::server_path;
use crate::left::{NotFree, create};
use crate::profiles::ProfileError;
use crate::profiles::{ProfileFile, profile_path, save_personal_profile};
use crate::save::{SaveError, save_server};
use crate::saved_secrets::{PasswordPlace, asking_at, password_changes};
use crate::{
    AgentsWriteError, ClearedAt, ConnectionId, ConnectionKey, IdProblem, ItemPath, SERVERS_DIR,
    SavedPasswords, ServerFile,
};

/// The user an imported server logs in as when the source names none: the person's own name in
/// `user.toml`, asked for once if it is not there (OpenSSH would take the local account's).
pub const DEFAULT_USER: &str = "${user.name}";

/// What a source gives: the servers and network profiles to write, and the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionImport {
    pub servers: Vec<ImportedServer>,
    pub profiles: Vec<ImportedProfile>,
    /// Everything not imported, or imported differently from what the source says, in the
    /// source's order.
    pub notes: Vec<ImportNote>,
}

/// One server of the source, as a personal server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedServer {
    /// Under the folder the import was asked for (`openssh/web-1`, `putty/web-1`).
    pub id: ConnectionId,
    /// The name the source gives it (`Host web-1`, a PuTTY session's name).
    pub alias: String,
    /// The line of the source it starts on, when the source has lines.
    pub line: Option<usize>,
    pub server: ServerFile,
}

/// A way to reach servers (a jump server, a proxy), as a network profile of `tunnels/`
/// (SpelaionDB's format, no field added). Servers that went the same way share one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedProfile {
    /// Its path under `tunnels/` without `.toml` (`openssh/via-bastion`).
    pub name: String,
    pub profile: ProfileFile,
}

/// A line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportNote {
    /// The line of the source it is about; `None` for the source as a whole, or for a source
    /// with no lines.
    pub line: Option<usize>,
    /// The server it is about, by the name the source gives it, when it is one server's.
    pub host: Option<String>,
    /// Why, typed, with the source's values as it wrote them (SSH-248): the window words it in
    /// its language, and its `Display` is the command line's English.
    pub reason: NoteReason,
}

impl fmt::Display for ImportNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = &self.reason;
        match (self.line, &self.host) {
            (Some(line), Some(host)) => write!(f, "line {line} ({host}): {reason}"),
            (Some(line), None) => write!(f, "line {line}: {reason}"),
            (None, Some(host)) => write!(f, "{host}: {reason}"),
            (None, None) => write!(f, "{reason}"),
        }
    }
}

pub(crate) fn note(line: Option<usize>, host: Option<&str>, reason: NoteReason) -> ImportNote {
    ImportNote {
        line,
        host: host.map(str::to_owned),
        reason,
    }
}

/// Why something of a source is not imported, or is imported differently from what the source
/// says. Every value is the source's as it wrote it (a keyword, a path, a command, an
/// attribute's name), never reworded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteReason {
    // OpenSSH's `config`.
    /// A quote of the line is not closed: the line is skipped.
    QuoteNotClosed,
    /// A `Match` block, whose conditions `ssh` evaluates when it connects.
    MatchBlock,
    /// `Include` and its words, not followed.
    Include { files: String },
    /// `HostName` with a `%` token other than `%h` or `%%`: the host's name is used.
    HostNameToken { value: String },
    /// `User` with a `%` token: [`DEFAULT_USER`] is used.
    UserToken { value: String },
    /// An `IdentityAgent` other than the system's.
    IdentityAgent { value: String },
    /// A second `IdentityFile` or `CertificateFile` (`keyword`): only the first is imported.
    OnlyFirst { keyword: String, value: String },
    /// An `IdentityFile` or `CertificateFile` (`keyword`) whose path is not imported.
    Path {
        keyword: String,
        value: String,
        problem: PathProblem,
    },
    /// A `Host` block of patterns (`!` before a negated one) that matches no host of the file.
    NoHostMatched { patterns: String },
    /// A keyword, as written with its values, that runs a program.
    RunsAProgram {
        written: String,
        block: OpensshBlock,
    },
    /// A keyword, as written with its values, the app has no field for.
    NoField {
        written: String,
        block: OpensshBlock,
    },
    /// A host reached through `ProxyCommand` and these words: not imported.
    ProxyCommand { command: String },
    /// A keyword (`ServerAliveInterval`, `ServerAliveCountMax`, `ConnectTimeout`) whose value
    /// is not a number the app takes.
    NotANumber { keyword: String, value: String },
    /// A keyword (`ForwardAgent`, `ForwardX11`) whose value is not yes or no.
    NotYesOrNo { keyword: String, value: String },
    /// A host whose `ProxyJump` cannot be imported: not imported.
    ProxyJump { value: String, problem: JumpProblem },

    // More than one source.
    /// A `Port` that is not a port: 22 is used.
    NotAPort { value: String },
    /// A server not imported: `id` cannot be a server's id.
    InvalidId { id: String, problem: IdProblem },
    /// An OpenSSH host not imported: another host of the file is already `id`.
    HostIdTaken { id: String },
    /// A PuTTY session not imported: another session is already `id`.
    SessionIdTaken { id: String },
    /// A WinSSHTerm connection not imported: another connection of its folder is already `id`.
    ConnectionIdTaken { id: String },
    /// Imported as `id`: its name has characters a file's cannot.
    Renamed { id: String },
    /// A PuTTY session or a WinSSHTerm connection that names no host: not imported.
    NoHost,
    /// A server not imported, because of the way to it its proxy says.
    Proxy { problem: ProxyProblem },
    /// A PuTTY session not imported, because of the proxy of `session`, a saved one it jumps
    /// through.
    JumpSession {
        session: String,
        problem: ProxyProblem,
    },

    // PuTTY's registry export.
    /// A `[-key]`, which deletes a key: nothing is deleted.
    DeletesKey { key: String },
    /// A key inside a session's key: not read.
    InsideSession { key: String },
    /// A key that is not one of PuTTY's saved sessions: not read.
    NotASession { key: String },

    // PuTTY's sessions.
    /// `Default Settings`, which is not a server.
    DefaultSettings,
    /// A session of another protocol than SSH and Telnet.
    OtherProtocol { protocol: String },
    /// The proxy's stored password: asked the first time, and the keychain can keep it then.
    ProxyPassword,
    /// A SOCKS4 proxy's stored password: SOCKS4 has none, so it is never sent nor asked.
    Socks4ProxyPassword,
    /// The SSH proxy's stored password: asked when connecting.
    SshProxyPassword,
    /// A Telnet session's user: the device asks.
    TelnetUser,
    /// A character set other than UTF-8.
    CodePage { page: String },
    /// The session's log is turned on, where and how the settings say: PuTTY's `file` is not.
    SessionLog { file: String },
    /// PuTTY logged SSH packets or raw data: the app logs only what the server shows.
    PacketLog,
    /// A forward of `PortForwardings`, `key=value`, not imported.
    Forward {
        key: String,
        value: String,
        problem: ForwardProblem,
    },
    /// A setting about the connection, not PuTTY's default, that is not imported.
    Setting { setting: PuttySetting },
    /// How many more of PuTTY's settings are not imported.
    OtherSettings { count: usize },

    // WinSSHTerm's `connections.xml`.
    /// An element that is not a `Node`: not read.
    NotANode { tag: String },
    /// A `Node` of another `Type` than a folder or a connection.
    NodeType { kind: String },
    /// A launch tool that is not one of the app's tools.
    LaunchTool { tool: String },
    /// The stored, encrypted password: never decoded.
    StoredPassword,
    /// An X11 setting this import does not read.
    X11 { value: String },
    /// A protocol for copying files other than SFTP or SCP.
    FilesProtocol { protocol: String },
    /// Attributes this import does not know, by name; never their values.
    UnknownAttributes { names: Vec<String> },
    /// What is inside a connection's node: not read.
    NodeContents,
    /// The file is of another version of WinSSHTerm's format than 1.
    Version { version: String },
}

impl fmt::Display for NoteReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QuoteNotClosed => f.write_str("a quote is not closed: the line is skipped"),
            Self::MatchBlock => f.write_str(
                "a Match block is not imported: its conditions are evaluated by ssh when it \
                 connects; nothing up to the next Host or Match is used",
            ),
            Self::Include { files } => write!(
                f,
                "`Include {files}` is not followed: import that file on its own"
            ),
            Self::HostNameToken { value } => write!(
                f,
                "`HostName {value}`: a % token other than %h or %% is not imported; the host's \
                 name is used"
            ),
            Self::UserToken { value } => write!(
                f,
                "`User {value}`: a % token is not imported; {DEFAULT_USER} is used"
            ),
            Self::IdentityAgent { value } => write!(
                f,
                "`IdentityAgent {value}` is not imported: the app uses the system's agent \
                 (Settings → Keys and agents)"
            ),
            Self::OnlyFirst { keyword, value } => write!(
                f,
                "`{keyword} {value}`: only the first {keyword} is imported"
            ),
            Self::Path {
                keyword,
                value,
                problem,
            } => write!(f, "`{keyword} {value}`: {problem}"),
            Self::NoHostMatched { patterns } => write!(
                f,
                "`Host {patterns}` matches none of the hosts the file names: nothing of it is \
                 imported"
            ),
            Self::RunsAProgram { written, block } => write!(
                f,
                "`{written}` ({block}) is not imported: it runs a program, and an imported file \
                 never chooses one"
            ),
            Self::NoField { written, block } => write!(
                f,
                "`{written}` ({block}) is not imported: the app has no field for it"
            ),
            Self::ProxyCommand { command } => write!(
                f,
                "not imported: it is reached through `ProxyCommand {command}`, and an imported \
                 file never chooses a program to run; give it a network profile instead"
            ),
            Self::NotANumber { keyword, value } => {
                write!(f, "`{keyword} {value}` is not a number the app takes")
            }
            Self::NotYesOrNo { keyword, value } => {
                write!(f, "`{keyword} {value}` is not imported: only yes or no")
            }
            Self::ProxyJump { value, problem } => {
                write!(f, "not imported: `ProxyJump {value}` cannot be ({problem})")
            }
            Self::NotAPort { value } => write!(f, "`Port {value}` is not a port: 22 is used"),
            Self::InvalidId { id, problem } => write!(
                f,
                "not imported: `{id}` cannot be a server's id ({problem})"
            ),
            Self::HostIdTaken { id } => write!(
                f,
                "not imported: another host of the file is already `{id}`"
            ),
            Self::SessionIdTaken { id } => {
                write!(f, "not imported: another session is already `{id}`")
            }
            Self::ConnectionIdTaken { id } => write!(
                f,
                "not imported: another connection of its folder is already `{id}`"
            ),
            Self::Renamed { id } => write!(
                f,
                "imported as `{id}`: its name has characters a file's cannot"
            ),
            Self::NoHost => f.write_str("not imported: it names no host"),
            Self::Proxy { problem } => write!(f, "not imported: {problem}"),
            Self::JumpSession { session, problem } => write!(
                f,
                "not imported: it goes through the session `{session}`, and this is why that \
                 one cannot be reached: {problem}"
            ),
            Self::DeletesKey { key } => write!(
                f,
                "`[{key}]` deletes a key: nothing is deleted by an import"
            ),
            Self::InsideSession { key } => {
                write!(f, "`[{key}]` is inside a session's key: not read")
            }
            Self::NotASession { key } => write!(
                f,
                "`[{key}]` is not one of PuTTY's saved sessions: not read"
            ),
            Self::DefaultSettings => {
                f.write_str("PuTTY's default settings are not a server: not imported")
            }
            Self::OtherProtocol { protocol } => write!(
                f,
                "not imported: it is a session of `{protocol}`, and the app opens SSH and Telnet"
            ),
            Self::ProxyPassword => f.write_str(
                "the proxy's stored password is not imported: it is asked the first time, and \
                 the keychain can keep it then",
            ),
            Self::Socks4ProxyPassword => f.write_str(
                "the proxy's stored password is not imported: SOCKS4 has none, only a user id",
            ),
            Self::SshProxyPassword => f.write_str(
                "the SSH proxy's stored password is not imported: it is asked when connecting",
            ),
            Self::TelnetUser => {
                f.write_str("its user is not imported: on Telnet the device asks, and you answer")
            }
            Self::CodePage { page } => write!(
                f,
                "its character set `{page}` is not imported: the app reads UTF-8 unless the \
                 server's terminal says otherwise"
            ),
            Self::SessionLog { file } => write!(
                f,
                "its session log is turned on, where and how your settings say: PuTTY's file \
                 `{file}` is not imported"
            ),
            Self::PacketLog => f.write_str(
                "PuTTY logged its SSH packets or raw data: the app logs only what the server \
                 shows",
            ),
            Self::Forward {
                key,
                value,
                problem,
            } => write!(f, "the forward `{key}={value}` is not imported: {problem}"),
            Self::Setting { setting } => write!(f, "{setting}"),
            Self::OtherSettings { count } => write!(
                f,
                "{count} more of PuTTY's settings (its window, terminal, keyboard and \
                 algorithms) are not imported: the app's own apply"
            ),
            Self::NotANode { tag } => {
                write!(f, "<{tag}> is not a folder or a connection: not read")
            }
            Self::NodeType { kind } => write!(
                f,
                "not imported: a node of type `{kind}` is not a folder or a connection"
            ),
            Self::LaunchTool { tool } => write!(
                f,
                "its launch tool `{tool}` is not imported: a tool of your own is a program, and \
                 an imported file never chooses one to run"
            ),
            Self::StoredPassword => f.write_str(
                "its stored password is not imported: WinSSHTerm keeps it encrypted with its \
                 own key file, which this import never reads; it is asked the first time, and \
                 the keychain can keep it then",
            ),
            Self::X11 { value } => write!(f, "its X11 setting `{value}` is not imported"),
            Self::FilesProtocol { protocol } => write!(
                f,
                "its protocol for copying files `{protocol}` is not imported: SFTP, and SCP \
                 where there is none"
            ),
            Self::UnknownAttributes { names } => write!(
                f,
                "not imported, as this import does not know them yet: {}",
                names
                    .iter()
                    .map(|name| format!("`{name}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::NodeContents => f.write_str("what is inside a connection's node is not read"),
            Self::Version { version } => write!(
                f,
                "the file is of WinSSHTerm's version {version}, and this import reads version 1: \
                 check what it gives"
            ),
        }
    }
}

/// Where a keyword of an OpenSSH `config` is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpensshBlock {
    /// Before the first `Host` or `Match`: for every host.
    Global,
    /// Under a `Host` line: its patterns as written, `!` before a negated one.
    Host { patterns: String },
}

impl fmt::Display for OpensshBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Global => f.write_str("before any Host"),
            Self::Host { patterns } => write!(f, "Host {patterns}"),
        }
    }
}

/// Why a path of an OpenSSH `config` is not imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathProblem {
    /// It has an environment variable (`${…}`).
    EnvironmentVariable,
    /// It has a `%` token other than `%h`, `%d` or `%%`.
    Token,
}

impl fmt::Display for PathProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EnvironmentVariable => "environment variables in a path are not imported",
            Self::Token => "a % token other than %h, %d or %% is not imported",
        })
    }
}

/// Why a `ProxyJump` cannot be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JumpProblem {
    /// One of its jumps, as written, is not one `ssh` reads.
    NotAJump { spec: String },
    /// The jumps through `name` go round in a circle.
    Circle { name: String },
    /// The jump `name` is reached with a `ProxyCommand`.
    ProxyCommand { name: String },
}

impl fmt::Display for JumpProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAJump { spec } => write!(f, "`{spec}` is not a jump ssh reads"),
            Self::Circle { name } => write!(f, "the jumps through `{name}` go round in a circle"),
            Self::ProxyCommand { name } => write!(
                f,
                "the jump `{name}` is reached with a ProxyCommand, which is not imported"
            ),
        }
    }
}

/// Why the way to a PuTTY session or a WinSSHTerm connection, through its proxy, cannot be
/// imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyProblem {
    /// A Telnet proxy, which the app does not have.
    Telnet,
    /// A local command, as written: an imported file never chooses a program to run.
    LocalCommand { command: String },
    /// An SSH proxy that runs a command or a subsystem.
    SshCommand,
    /// PuTTY's `ProxyMethod` of a number this import does not know.
    UnknownMethod { number: u32 },
    /// WinSSHTerm's proxy type, as written, that this import does not know.
    UnknownType { kind: String },
    /// The proxy names no host.
    NoHost,
    /// The SSH proxy names no host.
    SshProxyNoHost,
    /// The SSH proxy is the saved session `session`, which names no host.
    SessionNoHost { session: String },
    /// The SSH proxy is the saved session `session`, which is of `protocol` and not SSH.
    SessionNotSsh { session: String, protocol: String },
    /// The jump server names no host.
    JumpServerNoHost,
    /// PuTTY's SSH proxies, each a saved session with its own, come back to `session`.
    Circle { session: String },
    /// More SSH proxies, each inside another, than the `most` an import follows.
    TooManyJumps { most: usize },
}

impl fmt::Display for ProxyProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Telnet => {
                f.write_str("it goes through a Telnet proxy, which the app does not have")
            }
            Self::LocalCommand { command } => write!(
                f,
                "it is reached through the local command `{command}`, and an imported file never \
                 chooses a program to run; give it a network profile instead"
            ),
            Self::SshCommand => f.write_str(
                "it goes through an SSH proxy that runs a command or a subsystem, which the app \
                 does not have",
            ),
            Self::UnknownMethod { number } => write!(
                f,
                "its proxy is of a kind this import does not know (`ProxyMethod` {number})"
            ),
            Self::UnknownType { kind } => write!(
                f,
                "its proxy is of a kind this import does not know (`{kind}`)"
            ),
            Self::NoHost => f.write_str("its proxy names no host"),
            Self::SshProxyNoHost => f.write_str("its SSH proxy names no host"),
            Self::SessionNoHost { session } => write!(
                f,
                "its SSH proxy is the session `{session}`, which names no host"
            ),
            Self::SessionNotSsh { session, protocol } => write!(
                f,
                "its SSH proxy is the session `{session}`, which is of `{protocol}`, not SSH"
            ),
            Self::JumpServerNoHost => f.write_str("its jump server names no host"),
            Self::Circle { session } => write!(
                f,
                "its SSH proxies go round in a circle through the session `{session}`"
            ),
            Self::TooManyJumps { most } => write!(
                f,
                "it goes through more than {most} jumps, one inside another"
            ),
        }
    }
}

/// Why a forward of PuTTY's `PortForwardings` is not imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardProblem {
    /// It is not a local, remote or dynamic forward.
    NotAForward,
    /// It listens on `address`: the app listens only on 127.0.0.1.
    ListensOn { address: String },
    /// `port`, as written, is not a port.
    NotAPort { port: String },
    /// Its destination, as written, is not `host:port`.
    NotHostPort { destination: String },
    /// Its destination, as written, names no host.
    NoHost { destination: String },
}

impl fmt::Display for ForwardProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAForward => f.write_str("it is not a local, remote or dynamic forward"),
            Self::ListensOn { address } => write!(
                f,
                "it listens on {address}: the app listens only on 127.0.0.1"
            ),
            Self::NotAPort { port } => write!(f, "`{port}` is not a port"),
            Self::NotHostPort { destination } => write!(f, "`{destination}` is not host:port"),
            Self::NoHost { destination } => write!(f, "`{destination}` names no host"),
        }
    }
}

/// A setting of a PuTTY session, about the connection, that is not imported when it is not
/// PuTTY's default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PuttySetting {
    RemoteCommand,
    Compression,
    TcpKeepalives,
    LocalUserName,
    UserNameFromEnvironment,
    ManualHostKeys,
    ProxyExcludeList,
    ProxyLocalhost,
    /// `ProxyDNS`: PuTTY looked the server's name up on this computer; the app never does.
    ProxyDns,
    NoShell,
    NoPty,
    Gssapi,
    SshVersion,
}

impl fmt::Display for PuttySetting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::RemoteCommand => {
                "a command to run on the server instead of a shell is not imported: an imported \
                 file never chooses something to run"
            }
            Self::Compression => "compression is not imported: the app does not compress",
            Self::TcpKeepalives => {
                "TCP keep-alives are not imported: the app sends SSH keep-alives"
            }
            Self::LocalUserName => "the local user name is for rlogin: not imported",
            Self::UserNameFromEnvironment => {
                "the user name taken from this computer's account is not imported: the server \
                 logs in as your name in user.toml"
            }
            Self::ManualHostKeys => {
                "the host keys written into the session are not imported: the server's key is \
                 checked against known_hosts the first time"
            }
            Self::ProxyExcludeList => {
                "the addresses that skip the proxy are not imported: the server always goes \
                 through it"
            }
            Self::ProxyLocalhost => "\"proxy local addresses too\" is not imported",
            Self::ProxyDns => {
                "PuTTY looked up the server's name on this computer (`ProxyDNS`), which is not \
                 imported: the app gives the name to the proxy; if the proxy cannot look it up, \
                 as a SOCKS4 one without SOCKS4a, write the server's IP address as its host"
            }
            Self::NoShell => "\"no shell or command at all\" is not imported",
            Self::NoPty => "\"don't allocate a terminal\" is not imported",
            Self::Gssapi => {
                "Kerberos (GSSAPI) is not offered by the app: its setting is not imported"
            }
            Self::SshVersion => "only SSH-2: a session for SSH-1 is imported as SSH-2",
        })
    }
}

/// A text for a field where the app replaces variables: a `$` of the source stays a `$`.
pub(crate) fn literal(text: &str) -> String {
    text.replace('$', "$$")
}

/// [`literal`] for a server's name. The tree shows a name as its file has it, so one that the
/// app already reads as itself (`US$ box`) is not escaped.
pub(crate) fn literal_name(name: &str) -> String {
    if name.contains("$$") || name.contains("${") {
        literal(name)
    } else {
        name.to_owned()
    }
}

/// A name for a file from free text: what a file name cannot have becomes `-`.
pub(crate) fn file_name(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|@,[]= "#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '-' || c == '.' || c == '_');
    if trimmed.is_empty() {
        "host".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The name of the profile for `profile`: the one already made for the same profile, or a new
/// one named `base` (`openssh/via-bastion`), with a number after it when that name is taken. A
/// `$` of `base` becomes `-`: a server names its profile in a field where the app replaces
/// variables, so the name reads the same there and as the file's.
pub(crate) fn profile_name(
    profiles: &mut Vec<ImportedProfile>,
    base: &str,
    profile: ProfileFile,
) -> String {
    if let Some(same) = profiles.iter().find(|known| known.profile == profile) {
        return same.name.clone();
    }
    let base = base.replace('$', "-");
    let mut name = base.clone();
    let mut number = 2;
    while profiles.iter().any(|known| known.name == name) {
        name = format!("{base}-{number}");
        number += 1;
    }
    profiles.push(ImportedProfile {
        name: name.clone(),
        profile,
    });
    name
}

/// What writing an import did, file by file.
#[derive(Debug, Default)]
pub struct ImportWritten {
    pub written: Vec<PathBuf>,
    /// Already there: kept as they are, never replaced.
    pub kept: Vec<PathBuf>,
    /// Not written, with why.
    pub failed: Vec<(PathBuf, ImportWriteError)>,
    /// What an earlier server left at the path of one written, removed before writing it.
    pub cleared: Vec<ClearedAt>,
    /// The keychain's entries where a password of an earlier profile may still be. The profile
    /// written there asks for its own each time, so none is sent to its server.
    pub passwords_left: Vec<String>,
}

/// Why a file of an import was not written.
#[derive(Debug, thiserror::Error)]
pub enum ImportWriteError {
    /// The network profile was not saved.
    #[error(transparent)]
    Profile(#[from] ProfileError),
    /// The server was not saved.
    #[error(transparent)]
    Server(#[from] SaveError),
    /// The server goes through the network profile `profile`, which was not written.
    #[error("its network profile `{profile}` was not written")]
    ProfileNotWritten { profile: String },
    /// The server would start with agent access left at its path, which was not removed.
    #[error(
        "agent access left by an earlier server at this path could not be removed, so it was not \
         written: {0}"
    )]
    Agents(#[from] AgentsWriteError),
    #[error("{}: {source}", file.display())]
    Io {
        file: PathBuf,
        source: std::io::Error,
    },
}

/// Why a new server's file was not written.
enum NotWritten {
    Kept,
    Failed(ImportWriteError),
}

impl From<NotFree> for NotWritten {
    fn from(why: NotFree) -> Self {
        match why {
            NotFree::Taken { .. } => Self::Kept,
            NotFree::Io { file, source } => Self::Failed(ImportWriteError::Io { file, source }),
        }
    }
}

impl From<AgentsWriteError> for NotWritten {
    fn from(error: AgentsWriteError) -> Self {
        Self::Failed(error.into())
    }
}

/// Writes `import` into the personal folder `personal`: its profiles in `tunnels/`, its servers
/// in `servers/`. A file that is already there is kept and listed, never replaced; a server
/// whose profile could not be written is not written either. Each server starts with none of what
/// an earlier one left at its path (ADR-040), or is not written; the others go on. A profile starts
/// with no saved password of an earlier one of its name: where the keychain does not remove it, its
/// own is asked each time.
pub fn save_import(
    personal: &Path,
    import: &ConnectionImport,
    passwords: &mut dyn SavedPasswords,
) -> ImportWritten {
    let mut done = ImportWritten::default();
    let mut missing_profiles: HashSet<&str> = HashSet::new();
    for imported in &import.profiles {
        let file = match profile_path(personal, &imported.name) {
            Ok(file) => file,
            Err(error) => {
                missing_profiles.insert(imported.name.as_str());
                done.failed
                    .push((personal.join(&imported.name), error.into()));
                continue;
            }
        };
        if file.exists() {
            done.kept.push(file);
            continue;
        }
        // One saved for an earlier profile of this name would be sent to another server.
        let may_remain: Vec<PasswordPlace> = password_changes(None, Some(&imported.profile))
            .another
            .into_iter()
            .filter(|place| !passwords.remove_from_profile(&imported.name, *place))
            .collect();
        let profile = asking_at(imported.profile.clone(), &may_remain);
        match save_personal_profile(personal, &imported.name, &profile) {
            Ok(file) => {
                done.written.push(file);
                done.passwords_left
                    .extend(may_remain.iter().map(|place| place.entry(&imported.name)));
            }
            Err(error) => {
                missing_profiles.insert(imported.name.as_str());
                done.failed.push((file, error.into()));
            }
        }
    }
    for imported in &import.servers {
        let file = server_path(&personal.join(SERVERS_DIR), &imported.id);
        if file.exists() {
            done.kept.push(file);
            continue;
        }
        if let Some(tunnel) = imported.server.tunnel.as_deref()
            && missing_profiles.contains(tunnel)
        {
            done.failed.push((
                file,
                ImportWriteError::ProfileNotWritten {
                    profile: tunnel.to_owned(),
                },
            ));
            continue;
        }
        let path = ItemPath::Server(ConnectionKey::personal(imported.id.clone()));
        let written = create(personal, &path, &file, passwords, || {
            save_server(&personal.join(SERVERS_DIR), &imported.id, &imported.server)
                .map_err(|error| NotWritten::Failed(error.into()))
        });
        match written {
            Ok((file, cleared)) => {
                done.written.push(file);
                if !cleared.is_nothing() {
                    done.cleared.push(ClearedAt { path, cleared });
                }
            }
            Err(NotWritten::Kept) => done.kept.push(file),
            Err(NotWritten::Failed(error)) => done.failed.push((file, error)),
        }
    }
    done
}
