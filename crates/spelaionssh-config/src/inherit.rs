//! Folders give defaults (ADR-017): a server's fields with those of every `_folder.toml` above
//! it applied, and which file each value came from.
//!
//! The nearest value wins: the server's own, then each folder's going up to `servers/`. A
//! single value and a list replace; `[terminal]` and `[session]` merge field by field, and
//! `env` inside `[session]` variable by variable. `host`, `name` and `description` are never
//! inherited. A folder's SSH-only defaults (`user`, `auth`, `identity_file`, `password`,
//! `[session]`) do not apply to a Telnet server, which has none of them.
//!
//! Nothing here is resolved: no variable is replaced and no reference is read. It is the files
//! as written, merged.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;

use crate::AuthMethod;
use crate::model::{
    FilesSection, FolderFile, ForwardEntry, KnockStep, PasswordRef, Protocol, ServerFile,
    SessionSection, TerminalSection, ToolUse,
};

/// One field of a server, as [`InheritedServer::origin`] names it. Written as in the file,
/// with a `.` into a table: `user`, `terminal.type`, `session.env.LANG`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Name,
    Description,
    Tags,
    Protocol,
    Env,
    Host,
    Port,
    User,
    Auth,
    IdentityFile,
    Certificate,
    Password,
    Tunnel,
    KeepaliveInterval,
    KeepaliveCount,
    ConnectTimeout,
    Knock,
    KnockPauseMs,
    LegacyAlgorithms,
    TerminalType,
    TerminalEncoding,
    TerminalScheme,
    /// `[terminal] highlight` (TERM-14): the person's own, never used from a team folder.
    TerminalHighlight,
    SessionCommand,
    /// `[session] start_directory` (SSH-120).
    SessionStartDirectory,
    /// One variable of `[session] env`, by name.
    SessionEnv(String),
    SessionAgentForwarding,
    SessionX11,
    /// `[session] login_commands` (TERM-11, SSH-73).
    SessionLoginCommands,
    FilesProtocol,
    FilesPort,
    FilesNameEncoding,
    SessionLog,
    Tools,
    BeforeConnect,
    Forwards,
}

impl Field {
    /// The field a server's or folder file's key names, as [`Display`](fmt::Display) writes
    /// it (`legacy_algorithms`, `terminal.type`, `session.env.LANG`); `None` for any other.
    pub fn named(name: &str) -> Option<Field> {
        if let Some(variable) = name.strip_prefix("session.env.") {
            return Some(Field::SessionEnv(variable.to_owned()));
        }
        let field = match name {
            "name" => Field::Name,
            "description" => Field::Description,
            "tags" => Field::Tags,
            "protocol" => Field::Protocol,
            "env" => Field::Env,
            "host" => Field::Host,
            "port" => Field::Port,
            "user" => Field::User,
            "auth" => Field::Auth,
            "identity_file" => Field::IdentityFile,
            "certificate" => Field::Certificate,
            "password" => Field::Password,
            "tunnel" => Field::Tunnel,
            "keepalive_interval" => Field::KeepaliveInterval,
            "keepalive_count" => Field::KeepaliveCount,
            "connect_timeout" => Field::ConnectTimeout,
            "knock" => Field::Knock,
            "knock_pause_ms" => Field::KnockPauseMs,
            "legacy_algorithms" => Field::LegacyAlgorithms,
            "terminal.type" => Field::TerminalType,
            "terminal.encoding" => Field::TerminalEncoding,
            "files.protocol" => Field::FilesProtocol,
            "files.port" => Field::FilesPort,
            "files.name_encoding" => Field::FilesNameEncoding,
            "tools" => Field::Tools,
            "before_connect" => Field::BeforeConnect,
            "forwards" => Field::Forwards,
            "terminal.scheme" => Field::TerminalScheme,
            "terminal.highlight" => Field::TerminalHighlight,
            "session.command" => Field::SessionCommand,
            "session.start_directory" => Field::SessionStartDirectory,
            "session.agent_forwarding" => Field::SessionAgentForwarding,
            "session.x11" => Field::SessionX11,
            "session.log" => Field::SessionLog,
            "session.login_commands" => Field::SessionLoginCommands,
            _ => return None,
        };
        Some(field)
    }

    /// Whether a folder's value reaches the servers below it. `host`, `name` and
    /// `description` are each server's own.
    pub fn inherited(&self) -> bool {
        match self {
            Field::Name | Field::Description | Field::Host | Field::Certificate => false,
            Field::Tags
            | Field::Protocol
            | Field::Env
            | Field::Port
            | Field::User
            | Field::Auth
            | Field::IdentityFile
            | Field::Password
            | Field::Tunnel
            | Field::KeepaliveInterval
            | Field::KeepaliveCount
            | Field::ConnectTimeout
            | Field::Knock
            | Field::KnockPauseMs
            | Field::LegacyAlgorithms
            | Field::TerminalType
            | Field::TerminalEncoding
            | Field::TerminalScheme
            | Field::TerminalHighlight
            | Field::SessionCommand
            | Field::SessionStartDirectory
            | Field::SessionEnv(_)
            | Field::SessionAgentForwarding
            | Field::SessionX11
            | Field::SessionLoginCommands
            | Field::FilesProtocol
            | Field::FilesPort
            | Field::FilesNameEncoding
            | Field::Tools
            | Field::BeforeConnect
            | Field::Forwards => true,
            Field::SessionLog => true,
        }
    }

    /// Whether the field is only for SSH: a folder's value of it does not reach a Telnet
    /// server, and the server's own is refused.
    pub fn ssh_only(&self) -> bool {
        match self {
            Field::User
            | Field::Auth
            | Field::IdentityFile
            | Field::Certificate
            | Field::Password
            | Field::LegacyAlgorithms
            | Field::SessionCommand
            | Field::SessionStartDirectory
            | Field::SessionEnv(_)
            | Field::SessionAgentForwarding
            | Field::SessionX11
            | Field::SessionLoginCommands
            | Field::FilesProtocol
            | Field::FilesPort
            | Field::FilesNameEncoding
            | Field::Forwards => true,
            Field::SessionLog => true,
            Field::Name
            | Field::Description
            | Field::Tags
            | Field::Protocol
            | Field::Env
            | Field::Host
            | Field::Port
            | Field::Tunnel
            | Field::KeepaliveInterval
            | Field::KeepaliveCount
            | Field::ConnectTimeout
            | Field::Knock
            | Field::KnockPauseMs
            | Field::TerminalType
            | Field::TerminalEncoding
            | Field::Tools
            | Field::BeforeConnect
            | Field::TerminalScheme
            | Field::TerminalHighlight => false,
        }
    }

    /// Whether turning the field on weakens the connection, so a team folder's review marks
    /// it as such (ADR-019): `legacy_algorithms` alone.
    pub fn weakens_connection(&self) -> bool {
        match self {
            Field::LegacyAlgorithms => true,
            Field::Name
            | Field::Description
            | Field::Tags
            | Field::Protocol
            | Field::Env
            | Field::Host
            | Field::Port
            | Field::User
            | Field::Auth
            | Field::IdentityFile
            | Field::Certificate
            | Field::Password
            | Field::Tunnel
            | Field::KeepaliveInterval
            | Field::KeepaliveCount
            | Field::ConnectTimeout
            | Field::Knock
            | Field::KnockPauseMs
            | Field::TerminalType
            | Field::TerminalEncoding
            | Field::TerminalScheme
            | Field::TerminalHighlight
            | Field::SessionCommand
            | Field::SessionStartDirectory
            | Field::SessionEnv(_)
            | Field::SessionAgentForwarding
            | Field::SessionX11
            | Field::SessionLoginCommands
            | Field::FilesProtocol
            | Field::FilesPort
            | Field::FilesNameEncoding
            | Field::Tools
            | Field::BeforeConnect
            | Field::Forwards => false,
            Field::SessionLog => false,
        }
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Field::Name => "name",
            Field::Description => "description",
            Field::Tags => "tags",
            Field::Protocol => "protocol",
            Field::Env => "env",
            Field::Host => "host",
            Field::Port => "port",
            Field::User => "user",
            Field::Auth => "auth",
            Field::IdentityFile => "identity_file",
            Field::Certificate => "certificate",
            Field::Password => "password",
            Field::Tunnel => "tunnel",
            Field::KeepaliveInterval => "keepalive_interval",
            Field::KeepaliveCount => "keepalive_count",
            Field::ConnectTimeout => "connect_timeout",
            Field::Knock => "knock",
            Field::KnockPauseMs => "knock_pause_ms",
            Field::LegacyAlgorithms => "legacy_algorithms",
            Field::TerminalType => "terminal.type",
            Field::TerminalEncoding => "terminal.encoding",
            Field::TerminalScheme => "terminal.scheme",
            Field::TerminalHighlight => "terminal.highlight",
            Field::SessionCommand => "session.command",
            Field::SessionStartDirectory => "session.start_directory",
            Field::SessionEnv(variable) => return write!(f, "session.env.{variable}"),
            Field::SessionAgentForwarding => "session.agent_forwarding",
            Field::SessionX11 => "session.x11",
            Field::SessionLoginCommands => "session.login_commands",
            Field::FilesProtocol => "files.protocol",
            Field::FilesPort => "files.port",
            Field::FilesNameEncoding => "files.name_encoding",
            Field::SessionLog => "session.log",
            Field::Tools => "tools",
            Field::BeforeConnect => "before_connect",
            Field::Forwards => "forwards",
        };
        f.write_str(name)
    }
}

/// A server with the defaults of its folders applied, and the file each value came from.
///
/// Its [`server`](Self::server) is what `resolve` reads: a [`ServerFile`] as if one file had
/// said everything. A field no file says is absent from it, and takes its default when
/// resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InheritedServer {
    server: ServerFile,
    file: PathBuf,
    origins: BTreeMap<Field, PathBuf>,
}

impl InheritedServer {
    /// The merged fields.
    pub fn server(&self) -> &ServerFile {
        &self.server
    }

    /// The server's own file.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The file `field`'s value came from: the server's own or a `_folder.toml` above it.
    /// `None` when no file says it, and its default applies.
    pub fn origin(&self, field: &Field) -> Option<&Path> {
        self.origins.get(field).map(PathBuf::as_path)
    }

    /// Every field some file says, with that file, in the order of [`Field`].
    pub fn origins(&self) -> impl Iterator<Item = (&Field, &Path)> {
        self.origins
            .iter()
            .map(|(field, file)| (field, file.as_path()))
    }

    /// The same origins over `server`: the fields with their variables replaced.
    pub(crate) fn with_server(&self, server: ServerFile) -> InheritedServer {
        InheritedServer {
            server,
            file: self.file.clone(),
            origins: self.origins.clone(),
        }
    }

    /// Whether `field`'s value came from a folder above rather than the server's own file.
    pub fn is_inherited(&self, field: &Field) -> bool {
        self.origin(field).is_some_and(|origin| origin != self.file)
    }
}

/// The inheritable fields of one file, a folder's or a server's.
struct Layer<'a> {
    file: &'a Path,
    tags: Option<&'a Vec<String>>,
    protocol: Option<Protocol>,
    env: Option<&'a String>,
    port: Option<u16>,
    user: Option<&'a String>,
    auth: Option<&'a Vec<AuthMethod>>,
    identity_file: Option<&'a String>,
    certificate: Option<&'a String>,
    password: Option<&'a PasswordRef>,
    tunnel: Option<&'a String>,
    keepalive_interval: Option<u32>,
    keepalive_count: Option<u32>,
    connect_timeout: Option<u32>,
    knock: Option<&'a Vec<KnockStep>>,
    knock_pause_ms: Option<u32>,
    legacy_algorithms: Option<bool>,
    terminal: Option<&'a TerminalSection>,
    session: Option<&'a SessionSection>,
    files: Option<&'a FilesSection>,
    tools: Option<&'a Vec<ToolUse>>,
    before_connect: Option<&'a String>,
    forwards: Option<&'a Vec<ForwardEntry>>,
}

impl<'a> Layer<'a> {
    fn of_folder(file: &'a Path, folder: &'a FolderFile) -> Self {
        Self {
            file,
            tags: folder.tags.as_ref(),
            protocol: folder.protocol,
            env: folder.env.as_ref(),
            port: folder.port,
            user: folder.user.as_ref(),
            auth: folder.auth.as_ref(),
            identity_file: folder.identity_file.as_ref(),
            // A folder never names a certificate: it is each server's own.
            certificate: None,
            password: folder.password.as_ref(),
            tunnel: folder.tunnel.as_ref(),
            keepalive_interval: folder.keepalive_interval,
            keepalive_count: folder.keepalive_count,
            connect_timeout: folder.connect_timeout,
            knock: folder.knock.as_ref(),
            knock_pause_ms: folder.knock_pause_ms,
            legacy_algorithms: folder.legacy_algorithms,
            terminal: folder.terminal.as_ref(),
            session: folder.session.as_ref(),
            files: folder.files.as_ref(),
            tools: folder.tools.as_ref(),
            before_connect: folder.before_connect.as_ref(),
            forwards: folder.forwards.as_ref(),
        }
    }

    fn of_server(file: &'a Path, server: &'a ServerFile) -> Self {
        Self {
            file,
            tags: server.tags.as_ref(),
            protocol: server.protocol,
            env: server.env.as_ref(),
            port: server.port,
            user: server.user.as_ref(),
            auth: server.auth.as_ref(),
            identity_file: server.identity_file.as_ref(),
            certificate: server.certificate.as_ref(),
            password: server.password.as_ref(),
            tunnel: server.tunnel.as_ref(),
            keepalive_interval: server.keepalive_interval,
            keepalive_count: server.keepalive_count,
            connect_timeout: server.connect_timeout,
            knock: server.knock.as_ref(),
            knock_pause_ms: server.knock_pause_ms,
            legacy_algorithms: server.legacy_algorithms,
            terminal: server.terminal.as_ref(),
            session: server.session.as_ref(),
            files: server.files.as_ref(),
            tools: server.tools.as_ref(),
            before_connect: server.before_connect.as_ref(),
            forwards: server.forwards.as_ref(),
        }
    }

    /// Without what is only for SSH: a folder's layer above a Telnet server.
    fn without_ssh_only(self) -> Self {
        Self {
            user: None,
            auth: None,
            identity_file: None,
            certificate: None,
            password: None,
            legacy_algorithms: None,
            session: None,
            files: None,
            forwards: None,
            ..self
        }
    }
}

/// `server` (in `file`) with `folders` applied, each with its file, from `servers/` down to
/// the server's own directory.
pub(crate) fn inherit(
    file: &Path,
    server: &ServerFile,
    folders: &[(&Path, &FolderFile)],
) -> InheritedServer {
    let own = Layer::of_server(file, server);
    // The protocol decides which of the folders' defaults apply, so it is merged first.
    let protocol = own
        .protocol
        .or_else(|| folders.iter().rev().find_map(|(_, folder)| folder.protocol));
    let telnet = protocol == Some(Protocol::Telnet);
    let layers = folders
        .iter()
        .map(|(file, folder)| {
            let layer = Layer::of_folder(file, folder);
            if telnet {
                layer.without_ssh_only()
            } else {
                layer
            }
        })
        .chain(std::iter::once(own));

    let mut merged = ServerFile {
        schema_version: server.schema_version,
        name: server.name.clone(),
        description: server.description.clone(),
        // The server's own: no folder can say it.
        container: server.container.clone(),
        ..ServerFile::new(server.host.clone())
    };
    let mut origins = BTreeMap::new();
    for (field, said) in [
        (Field::Name, server.name.is_some()),
        (Field::Description, server.description.is_some()),
        (Field::Host, true),
    ] {
        if said {
            origins.insert(field, file.to_path_buf());
        }
    }

    for layer in layers {
        let mut set = |field: Field| {
            origins.insert(field, layer.file.to_path_buf());
        };
        macro_rules! replace {
            ($field:ident, $name:expr, $value:expr) => {
                if let Some(value) = $value {
                    merged.$field = Some(value);
                    set($name);
                }
            };
        }
        replace!(tags, Field::Tags, layer.tags.cloned());
        replace!(protocol, Field::Protocol, layer.protocol);
        replace!(env, Field::Env, layer.env.cloned());
        replace!(port, Field::Port, layer.port);
        replace!(user, Field::User, layer.user.cloned());
        replace!(auth, Field::Auth, layer.auth.cloned());
        replace!(
            identity_file,
            Field::IdentityFile,
            layer.identity_file.cloned()
        );
        replace!(certificate, Field::Certificate, layer.certificate.cloned());
        replace!(password, Field::Password, layer.password.cloned());
        replace!(tunnel, Field::Tunnel, layer.tunnel.cloned());
        replace!(
            keepalive_interval,
            Field::KeepaliveInterval,
            layer.keepalive_interval
        );
        replace!(
            keepalive_count,
            Field::KeepaliveCount,
            layer.keepalive_count
        );
        replace!(
            connect_timeout,
            Field::ConnectTimeout,
            layer.connect_timeout
        );
        replace!(knock, Field::Knock, layer.knock.cloned());
        replace!(tools, Field::Tools, layer.tools.cloned());
        replace!(
            before_connect,
            Field::BeforeConnect,
            layer.before_connect.cloned()
        );
        replace!(forwards, Field::Forwards, layer.forwards.cloned());
        replace!(knock_pause_ms, Field::KnockPauseMs, layer.knock_pause_ms);
        replace!(
            legacy_algorithms,
            Field::LegacyAlgorithms,
            layer.legacy_algorithms
        );

        if let Some(terminal) = layer.terminal {
            let target = merged.terminal.get_or_insert_with(TerminalSection::default);
            if let Some(term_type) = &terminal.term_type {
                target.term_type = Some(term_type.clone());
                set(Field::TerminalType);
            }
            if let Some(encoding) = &terminal.encoding {
                target.encoding = Some(encoding.clone());
                set(Field::TerminalEncoding);
            }
            if let Some(scheme) = &terminal.scheme {
                target.scheme = Some(scheme.clone());
                set(Field::TerminalScheme);
            }
            if let Some(rules) = &terminal.highlight {
                // A list replaces a folder's; an empty one is none of them.
                target.highlight = Some(rules.clone());
                set(Field::TerminalHighlight);
            }
        }
        if let Some(files) = layer.files {
            let target = merged.files.get_or_insert_with(FilesSection::default);
            if let Some(protocol) = files.protocol {
                target.protocol = Some(protocol);
                set(Field::FilesProtocol);
            }
            if let Some(port) = files.port {
                target.port = Some(port);
                set(Field::FilesPort);
            }
            if let Some(encoding) = &files.name_encoding {
                target.name_encoding = Some(encoding.clone());
                set(Field::FilesNameEncoding);
            }
        }
        if let Some(session) = layer.session {
            let target = merged.session.get_or_insert_with(SessionSection::default);
            if let Some(command) = &session.command {
                target.command = Some(command.clone());
                set(Field::SessionCommand);
            }
            if let Some(directory) = &session.start_directory {
                target.start_directory = Some(directory.clone());
                set(Field::SessionStartDirectory);
            }
            if let Some(env) = &session.env {
                // A variable keeps the place where it first appeared, going down.
                let variables = target.env.get_or_insert_with(IndexMap::new);
                for (name, value) in env {
                    variables.insert(name.clone(), value.clone());
                    set(Field::SessionEnv(name.clone()));
                }
            }
            if let Some(forwarding) = session.agent_forwarding {
                target.agent_forwarding = Some(forwarding);
                set(Field::SessionAgentForwarding);
            }
            if let Some(x11) = session.x11 {
                target.x11 = Some(x11);
                set(Field::SessionX11);
            }
            if let Some(log) = session.log {
                target.log = Some(log);
                set(Field::SessionLog);
            }
            if let Some(lines) = &session.login_commands {
                // A list replaces a folder's.
                target.login_commands = Some(lines.clone());
                set(Field::SessionLoginCommands);
            }
        }
    }

    InheritedServer {
        server: merged,
        file: file.to_path_buf(),
        origins,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_named_as_in_the_file() {
        assert_eq!(Field::User.to_string(), "user");
        assert_eq!(Field::TerminalType.to_string(), "terminal.type");
        assert_eq!(
            Field::SessionEnv("LANG".into()).to_string(),
            "session.env.LANG"
        );
        assert_eq!(
            Field::SessionAgentForwarding.to_string(),
            "session.agent_forwarding"
        );
    }

    #[test]
    fn host_name_and_description_are_never_inherited() {
        for field in [Field::Host, Field::Name, Field::Description] {
            assert!(!field.inherited(), "{field}");
        }
        assert!(Field::Tunnel.inherited());
        assert!(Field::SessionEnv("X".into()).inherited());
    }

    #[test]
    fn a_server_with_no_folder_is_its_own_file() {
        let mut server = ServerFile::new("h");
        server.name = Some("H".into());
        server.user = Some("u".into());
        let file = Path::new("servers/h.toml");
        let inherited = inherit(file, &server, &[]);
        assert_eq!(inherited.server(), &server);
        assert_eq!(inherited.origin(&Field::User), Some(file));
        assert_eq!(inherited.origin(&Field::Port), None);
        assert!(!inherited.is_inherited(&Field::User));
    }
}
