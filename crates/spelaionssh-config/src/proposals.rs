//! Agents propose new connections; the person adds them in the app (ADR-035, MCP-9).
//!
//! An agent sends a batch of items. Each is checked alone, against the rules here and nothing
//! else ([`check_proposal`]): never against the person's configuration, so a result says
//! nothing of what the person has. What passes is kept as a [`ProposedConnection`], which can
//! hold only what an agent may propose: no secret, nothing that runs a program or acts when the
//! connection opens, nothing about agent access, and no variable but one `${user.…}` in `user`
//! or `identity_file`.
//!
//! The person reviews a proposal for a destination folder of their personal `servers/`
//! ([`Config::review_proposal`]): each connection with the id it would get, what it would
//! reach once resolved there, and flags for what it would inherit that sends or runs
//! something, for a duplicate of one of their connections, and for a profile, an environment
//! type or a variable they do not have. Accepting writes the ticked ones through the
//! importers' path ([`ProposalReview::import`] and [`crate::save_import`]): new files only,
//! never one replaced. Agent access is never in a server's file, so an accepted connection is
//! invisible to agents until the person turns access on.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::config::Config;
use crate::folder::{IdProblem, SERVERS_DIR, invalid_id, server_path};
use crate::import::{ConnectionImport, ImportedServer, file_name};
use crate::inherit::Field;
use crate::model::{Protocol, ServerFile};
use crate::types::{TypeRefusal, resolve_type};
use crate::vars::valid_variable_name;
use crate::{
    AuthMethod, ConnectionId, ConnectionKey, Environment, Listing, RemoteProtocol, ResolveError,
    ResolvedConnection,
};

/// The most connections one call may propose: a call with more is refused whole.
pub const MAX_PROPOSED_PER_CALL: usize = 100;

/// The most connections waiting for the person's review, in every proposal together: a call
/// that would go past it is refused, saying that proposals wait for review in the app.
pub const MAX_WAITING: usize = 500;

/// The most characters of a proposed `name`.
pub const MAX_NAME: usize = 200;
/// The most characters of a proposed `description`.
pub const MAX_DESCRIPTION: usize = 2_000;
/// The most tags of one proposed connection.
pub const MAX_TAGS: usize = 20;
/// The most characters of one tag.
pub const MAX_TAG: usize = 64;
/// The most characters of a host: a DNS name's.
pub const MAX_HOST: usize = 253;
/// The most characters of a user name, a profile's or an environment type's name.
pub const MAX_WORD: usize = 200;
/// The most folders deep a proposed folder path, or a review's destination, may go.
pub const MAX_FOLDER_DEPTH: usize = 8;

/// The fields an agent may propose (ADR-035's allowlist). Any other is refused with its name.
pub const PROPOSABLE_FIELDS: [&str; 12] = [
    "folder",
    "name",
    "description",
    "tags",
    "host",
    "port",
    "protocol",
    "user",
    "auth",
    "identity_file",
    "tunnel",
    "env",
];

/// Who a proposed connection logs in as.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProposedUser {
    /// A user name, written as it is.
    Name(String),
    /// One `${user.<name>}` variable: the person gives its value once, in their `user.toml`.
    Variable(String),
}

/// One connection an agent proposed, checked: only what ADR-035 lets an agent say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedConnection {
    /// Its folder under the review's destination, `/` between folders (`aws/eu-west-1`).
    pub folder: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub host: String,
    pub port: Option<u16>,
    /// `ssh` when absent. Never a local shell.
    pub protocol: Option<RemoteProtocol>,
    pub user: Option<ProposedUser>,
    pub auth: Option<Vec<AuthMethod>>,
    /// The name of the `${user.<name>}` variable that says which key file: never a path.
    pub identity_variable: Option<String>,
    /// The name of a network profile the person has: never a new one.
    pub tunnel: Option<String>,
    /// The id of an environment type, guarded ones included.
    pub env: Option<String>,
}

impl ProposedConnection {
    /// The port it reaches: its own, else the protocol's.
    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or(match self.protocol {
            Some(RemoteProtocol::Telnet) => 23,
            Some(RemoteProtocol::Ssh) | None => 22,
        })
    }

    /// The server's file as it would be written. Every text the configuration reads variables
    /// in is written as a literal (`$` doubled), so nothing an agent wrote reads the app's
    /// environment or the person's values; the only variables are the two the agent named, one
    /// `${user.…}` in `user` and one in `identity_file`. `description` and `tags` read no
    /// variable, so they are kept as written.
    pub fn server_file(&self) -> ServerFile {
        let mut server = ServerFile::new(literal(&self.host));
        server.name = self.name.as_deref().map(literal);
        server.description.clone_from(&self.description);
        server.tags = (!self.tags.is_empty()).then(|| self.tags.clone());
        server.protocol = self.protocol.map(Protocol::from);
        server.port = self.port;
        server.user = self.user.as_ref().map(|user| match user {
            ProposedUser::Name(name) => literal(name),
            ProposedUser::Variable(variable) => format!("${{user.{variable}}}"),
        });
        server.auth.clone_from(&self.auth);
        server.identity_file = self
            .identity_variable
            .as_ref()
            .map(|variable| format!("${{user.{variable}}}"));
        server.tunnel = self.tunnel.as_deref().map(literal);
        server.env = self.env.as_deref().map(literal);
        server
    }

    /// The item as an agent would send it, with only the fields it says: what the store keeps,
    /// and checked again by [`check_proposed`] whenever it is read back.
    pub fn to_item(&self) -> Value {
        let mut item = Map::new();
        let mut put = |name: &str, value: Value| {
            item.insert(name.to_owned(), value);
        };
        if let Some(folder) = &self.folder {
            put("folder", Value::from(folder.as_str()));
        }
        if let Some(name) = &self.name {
            put("name", Value::from(name.as_str()));
        }
        if let Some(description) = &self.description {
            put("description", Value::from(description.as_str()));
        }
        if !self.tags.is_empty() {
            put("tags", Value::from(self.tags.clone()));
        }
        put("host", Value::from(self.host.as_str()));
        if let Some(port) = self.port {
            put("port", Value::from(port));
        }
        if let Some(protocol) = self.protocol {
            put(
                "protocol",
                Value::from(match protocol {
                    RemoteProtocol::Ssh => "ssh",
                    RemoteProtocol::Telnet => "telnet",
                }),
            );
        }
        if let Some(user) = &self.user {
            put(
                "user",
                Value::from(match user {
                    ProposedUser::Name(name) => name.clone(),
                    ProposedUser::Variable(variable) => format!("${{user.{variable}}}"),
                }),
            );
        }
        if let Some(auth) = &self.auth {
            put(
                "auth",
                Value::from(
                    auth.iter()
                        .map(|method| auth_name(*method))
                        .collect::<Vec<_>>(),
                ),
            );
        }
        if let Some(variable) = &self.identity_variable {
            put(
                "identity_file",
                Value::from(format!("${{user.{variable}}}")),
            );
        }
        if let Some(tunnel) = &self.tunnel {
            put("tunnel", Value::from(tunnel.as_str()));
        }
        if let Some(env) = &self.env {
            put("env", Value::from(env.as_str()));
        }
        Value::Object(item)
    }
}

fn literal(text: &str) -> String {
    text.replace('$', "$$")
}

fn auth_name(method: AuthMethod) -> &'static str {
    match method {
        AuthMethod::Agent => "agent",
        AuthMethod::Key => "key",
        AuthMethod::Password => "password",
        AuthMethod::KeyboardInteractive => "keyboard-interactive",
    }
}

/// Why an item, or one of its fields, cannot be proposed. Its `Display` is the English rule,
/// with no value in it: the field is named beside it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProposalRule {
    /// The item is not an object of fields.
    NotAnObject,
    /// A field not on ADR-035's list.
    NotAllowed,
    /// A field that runs a program or acts when the connection opens.
    RunsOrActs,
    /// A field that holds or names a secret.
    Secret,
    /// A field that weakens the connection's algorithms.
    Weakens,
    /// A field about agent access.
    AgentAccess,
    /// `protocol = "local"`: a shell of the person's own computer.
    LocalShell,
    /// The field is required.
    Missing,
    /// The field is not text.
    NotText,
    /// The field is empty.
    Empty,
    /// The text holds a control character.
    ControlCharacter,
    /// The text is longer than this many characters.
    TooLong { max: usize },
    /// The list has more than this many entries.
    TooMany { max: usize },
    /// The list is not a list.
    NotAList,
    /// A host name or an IP address only.
    NotAHost,
    /// The port is not a number from 1 to 65535.
    NotAPort,
    /// Neither `ssh` nor `telnet`.
    NotAProtocol,
    /// Not a user name, nor one `${user.<name>}` variable.
    NotAUser,
    /// A method not on the list.
    NotAMethod,
    /// Not one `${user.<name>}` variable: `identity_file` names a key, never a path.
    NotAKeyVariable,
    /// Not the name of a network profile.
    NotAProfileName,
    /// Not the name of an environment type.
    NotATypeName,
    /// A folder path breaks the ids' rules.
    NotAFolder(IdProblem),
    /// A folder path's part starts with `_`, the mark of a folder file.
    FolderUnderscore,
    /// A folder path starts with `/`.
    FolderAbsolute,
    /// A folder path goes deeper than [`MAX_FOLDER_DEPTH`].
    FolderTooDeep,
    /// The field is SSH's only, and the item is Telnet.
    NotForTelnet,
    /// The same host, port and user as an earlier item of the call, counted from 1.
    Duplicate { of: usize },
}

impl fmt::Display for ProposalRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProposalRule::NotAnObject => f.write_str("an item is an object of fields"),
            ProposalRule::NotAllowed => {
                f.write_str("is not a field an agent may propose: the person sets it in the app")
            }
            ProposalRule::RunsOrActs => f.write_str(
                "cannot be proposed by an agent: it runs a program or acts when the connection \
                 opens",
            ),
            ProposalRule::Secret => {
                f.write_str("cannot be proposed by an agent: it holds or names a secret")
            }
            ProposalRule::Weakens => f.write_str(
                "cannot be proposed by an agent: it weakens the connection's algorithms",
            ),
            ProposalRule::AgentAccess => f.write_str(
                "cannot be proposed by an agent: agent access is turned on only by the person",
            ),
            ProposalRule::LocalShell => {
                f.write_str("cannot be `local`: a shell of the person's computer is never proposed")
            }
            ProposalRule::Missing => f.write_str("is required"),
            ProposalRule::NotText => f.write_str("must be text"),
            ProposalRule::Empty => f.write_str("is empty"),
            ProposalRule::ControlCharacter => f.write_str("holds a control character"),
            ProposalRule::TooLong { max } => write!(f, "is longer than {max} characters"),
            ProposalRule::TooMany { max } => write!(f, "has more than {max} entries"),
            ProposalRule::NotAList => f.write_str("must be a list"),
            ProposalRule::NotAHost => f.write_str(
                "must be a host name or an IP address: letters, digits, `.`, `-`, `:`, `[` and \
                 `]`, not starting with `-`",
            ),
            ProposalRule::NotAPort => f.write_str("must be a number from 1 to 65535"),
            ProposalRule::NotAProtocol => f.write_str("must be `ssh` or `telnet`"),
            ProposalRule::NotAUser => f.write_str(
                "must be a user name (letters, digits, `.`, `_`, `-`, `@`, not starting with \
                 `-`) or exactly one `${user.<name>}` variable",
            ),
            ProposalRule::NotAMethod => f.write_str(
                "must list methods among `agent`, `key`, `password` and `keyboard-interactive`",
            ),
            ProposalRule::NotAKeyVariable => f.write_str(
                "must be exactly one `${user.<name>}` variable naming the key: never a path",
            ),
            ProposalRule::NotAProfileName => f.write_str(
                "must be the name of one of the person's network profiles (letters, digits, \
                 `.`, `_`, `-`, `/` between folders): an agent never writes a route",
            ),
            ProposalRule::NotATypeName => f.write_str(
                "must be the id of an environment type: letters, digits, `.`, `_` and `-`",
            ),
            ProposalRule::NotAFolder(problem) => write!(f, "is not a folder path: {problem}"),
            ProposalRule::FolderUnderscore => {
                f.write_str("is not a folder path: a part cannot start with `_`")
            }
            ProposalRule::FolderAbsolute => {
                f.write_str("is not a folder path: it is relative, with no leading `/`")
            }
            ProposalRule::FolderTooDeep => {
                write!(
                    f,
                    "is not a folder path: at most {MAX_FOLDER_DEPTH} folders deep"
                )
            }
            ProposalRule::NotForTelnet => f.write_str("is not for a Telnet server"),
            ProposalRule::Duplicate { of } => write!(
                f,
                "has the same host, port and user as item {of}: propose each connection once"
            ),
        }
    }
}

/// One field of an item that cannot be proposed, or the item itself (`field` none).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ItemProblem {
    pub field: Option<String>,
    pub rule: ProposalRule,
}

impl fmt::Display for ItemProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.field {
            Some(field) => write!(f, "`{field}` {}", self.rule),
            None => write!(f, "{}", self.rule),
        }
    }
}

/// An item of a call that is not proposed, and why: its number in the call, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRefusal {
    pub item: usize,
    pub problems: Vec<ItemProblem>,
}

impl fmt::Display for ItemRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "item {}: ", self.item)?;
        for (number, problem) in self.problems.iter().enumerate() {
            if number > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{problem}")?;
        }
        Ok(())
    }
}

/// A call's items, checked each alone: those proposed, each with its number in the call
/// (counted from 1), and those refused with why. Nothing of the person's configuration is in
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalCheck {
    pub proposed: Vec<(usize, ProposedConnection)>,
    pub refused: Vec<ItemRefusal>,
}

/// What makes two items of a call the same connection: host (any case), port and user.
type SameLogin = (String, u16, Option<ProposedUser>);

/// Checks each of a call's items alone (ADR-035 §2 and §5), and refuses an item with the same
/// host, port and user as an earlier one. A call over [`MAX_PROPOSED_PER_CALL`] is the
/// caller's to refuse whole before this.
pub fn check_proposal(items: &[Value]) -> ProposalCheck {
    let mut proposed: Vec<(usize, ProposedConnection)> = Vec::new();
    let mut refused = Vec::new();
    let mut seen: Vec<(SameLogin, usize)> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let number = index + 1;
        match check_proposed(item) {
            Ok(connection) => {
                let same = (
                    connection.host.to_ascii_lowercase(),
                    connection.effective_port(),
                    connection.user.clone(),
                );
                if let Some((_, of)) = seen.iter().find(|(key, _)| *key == same) {
                    refused.push(ItemRefusal {
                        item: number,
                        problems: vec![ItemProblem {
                            field: None,
                            rule: ProposalRule::Duplicate { of: *of },
                        }],
                    });
                    continue;
                }
                seen.push((same, number));
                proposed.push((number, connection));
            }
            Err(problems) => refused.push(ItemRefusal {
                item: number,
                problems,
            }),
        }
    }
    ProposalCheck { proposed, refused }
}

/// Checks one item against ADR-035's rules and nothing else: every problem found, or the
/// connection it proposes.
pub fn check_proposed(item: &Value) -> Result<ProposedConnection, Vec<ItemProblem>> {
    let Value::Object(fields) = item else {
        return Err(vec![ItemProblem {
            field: None,
            rule: ProposalRule::NotAnObject,
        }]);
    };
    let mut problems = Vec::new();
    let mut refuse = |field: &str, rule: ProposalRule| {
        problems.push(ItemProblem {
            field: Some(field.to_owned()),
            rule,
        });
    };
    for name in fields.keys() {
        if let Some(rule) = refused_field(name) {
            refuse(name, rule);
        }
    }
    let field = |name: &str| fields.get(name).filter(|value| !value.is_null());

    let folder = text(field("folder"), MAX_WORD * 2)
        .and_then(|folder| folder.map(folder_path).transpose())
        .unwrap_or_else(|rule| {
            refuse("folder", rule);
            None
        });
    let name = text(field("name"), MAX_NAME).unwrap_or_else(|rule| {
        refuse("name", rule);
        None
    });
    let description = text(field("description"), MAX_DESCRIPTION).unwrap_or_else(|rule| {
        refuse("description", rule);
        None
    });
    let tags = tags(field("tags")).unwrap_or_else(|rule| {
        refuse("tags", rule);
        Vec::new()
    });
    let host = match text(field("host"), MAX_HOST) {
        Ok(Some(host)) if is_host(&host) => host,
        Ok(Some(_)) => {
            refuse("host", ProposalRule::NotAHost);
            String::new()
        }
        Ok(None) => {
            refuse("host", ProposalRule::Missing);
            String::new()
        }
        Err(rule) => {
            refuse("host", rule);
            String::new()
        }
    };
    let port = match field("port") {
        None => None,
        Some(value) => match value.as_u64().and_then(|port| u16::try_from(port).ok()) {
            Some(port) if port > 0 => Some(port),
            Some(_) | None => {
                refuse("port", ProposalRule::NotAPort);
                None
            }
        },
    };
    let protocol = match field("protocol").map(Value::as_str) {
        None => None,
        Some(Some("ssh")) => Some(RemoteProtocol::Ssh),
        Some(Some("telnet")) => Some(RemoteProtocol::Telnet),
        Some(Some("local")) => {
            refuse("protocol", ProposalRule::LocalShell);
            None
        }
        Some(Some(_) | None) => {
            refuse("protocol", ProposalRule::NotAProtocol);
            None
        }
    };
    let user = match text(field("user"), MAX_WORD) {
        Ok(None) => None,
        Ok(Some(user)) => match user_variable(&user) {
            Some(variable) => Some(ProposedUser::Variable(variable.to_owned())),
            None if is_user_name(&user) => Some(ProposedUser::Name(user)),
            None => {
                refuse("user", ProposalRule::NotAUser);
                None
            }
        },
        Err(rule) => {
            refuse("user", rule);
            None
        }
    };
    let auth = match field("auth") {
        None => None,
        Some(Value::Array(methods)) if methods.is_empty() => {
            refuse("auth", ProposalRule::Empty);
            None
        }
        Some(Value::Array(methods)) if methods.len() > 4 => {
            refuse("auth", ProposalRule::TooMany { max: 4 });
            None
        }
        Some(Value::Array(methods)) => {
            let parsed: Option<Vec<AuthMethod>> = methods
                .iter()
                .map(|method| match method.as_str() {
                    Some("agent") => Some(AuthMethod::Agent),
                    Some("key") => Some(AuthMethod::Key),
                    Some("password") => Some(AuthMethod::Password),
                    Some("keyboard-interactive") => Some(AuthMethod::KeyboardInteractive),
                    Some(_) | None => None,
                })
                .collect();
            if parsed.is_none() {
                refuse("auth", ProposalRule::NotAMethod);
            }
            parsed
        }
        Some(_) => {
            refuse("auth", ProposalRule::NotAList);
            None
        }
    };
    let identity_variable = match text(field("identity_file"), MAX_WORD) {
        Ok(None) => None,
        Ok(Some(written)) => match user_variable(&written) {
            Some(variable) => Some(variable.to_owned()),
            None => {
                refuse("identity_file", ProposalRule::NotAKeyVariable);
                None
            }
        },
        Err(rule) => {
            refuse("identity_file", rule);
            None
        }
    };
    let tunnel = match text(field("tunnel"), MAX_WORD) {
        Ok(Some(tunnel)) if is_profile_name(&tunnel) => Some(tunnel),
        Ok(Some(_)) => {
            refuse("tunnel", ProposalRule::NotAProfileName);
            None
        }
        Ok(None) => None,
        Err(rule) => {
            refuse("tunnel", rule);
            None
        }
    };
    let env = match text(field("env"), MAX_WORD) {
        Ok(Some(env)) if is_word(&env) => Some(env),
        Ok(Some(_)) => {
            refuse("env", ProposalRule::NotATypeName);
            None
        }
        Ok(None) => None,
        Err(rule) => {
            refuse("env", rule);
            None
        }
    };
    if protocol == Some(RemoteProtocol::Telnet) {
        for name in ["user", "auth", "identity_file"] {
            if field(name).is_some() {
                refuse(name, ProposalRule::NotForTelnet);
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(ProposedConnection {
        folder,
        name,
        description,
        tags,
        host,
        port,
        protocol,
        user,
        auth,
        identity_variable,
        tunnel,
        env,
    })
}

/// Why a field may not be proposed, or `None` for one on the list. Every field not on it is
/// refused, so a field added to servers later is refused to agents until a decision allows it.
fn refused_field(name: &str) -> Option<ProposalRule> {
    if PROPOSABLE_FIELDS.contains(&name) {
        return None;
    }
    Some(match name {
        "program" | "args" | "tools" | "before_connect" | "session" | "forwards" | "knock"
        | "knock_pause_ms" | "container" | "command" | "login_commands" | "agent_forwarding"
        | "x11" | "start_directory" => ProposalRule::RunsOrActs,
        "password" | "secret" | "passphrase" | "certificate" => ProposalRule::Secret,
        "legacy_algorithms" | "algorithms" | "kex" | "ciphers" | "macs" | "host_key_algorithms" => {
            ProposalRule::Weakens
        }
        "agents"
        | "agent_access"
        | "access"
        | "run_commands"
        | "read_files"
        | "write_files"
        | "interactive_shells"
        | "containers"
        | "cluster"
        | "propose_connections" => ProposalRule::AgentAccess,
        _ => ProposalRule::NotAllowed,
    })
}

/// A text field: `None` when absent, else text with no control character, not empty, at most
/// `max` characters.
fn text(value: Option<&Value>, max: usize) -> Result<Option<String>, ProposalRule> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Some(text) = value.as_str() else {
        return Err(ProposalRule::NotText);
    };
    if text.trim().is_empty() {
        return Err(ProposalRule::Empty);
    }
    if text.chars().any(char::is_control) {
        return Err(ProposalRule::ControlCharacter);
    }
    if text.chars().count() > max {
        return Err(ProposalRule::TooLong { max });
    }
    Ok(Some(text.to_owned()))
}

fn tags(value: Option<&Value>) -> Result<Vec<String>, ProposalRule> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Value::Array(tags) = value else {
        return Err(ProposalRule::NotAList);
    };
    if tags.len() > MAX_TAGS {
        return Err(ProposalRule::TooMany { max: MAX_TAGS });
    }
    tags.iter()
        .map(|tag| text(Some(tag), MAX_TAG).map(Option::unwrap_or_default))
        .collect()
}

/// A host name or an IP address: letters, digits, `.`, `-`, `:` (IPv6), `[` and `]`, not
/// starting with `-`. No `$`, so no variable, and nothing a command line could read as an
/// option.
fn is_host(host: &str) -> bool {
    !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
}

/// A user name: letters, digits, `.`, `_`, `-`, `@`, not starting with `-`.
fn is_user_name(user: &str) -> bool {
    !user.starts_with('-')
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'))
}

/// The name in exactly one `${user.<name>}`, and nothing around it.
fn user_variable(text: &str) -> Option<&str> {
    let name = text.strip_prefix("${user.")?.strip_suffix('}')?;
    valid_variable_name(name).then_some(name)
}

/// An environment type's id: letters, digits, `.`, `_` and `-`.
fn is_word(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// A network profile's name: its path under `tunnels/`, each part a word.
fn is_profile_name(text: &str) -> bool {
    invalid_id(text).is_none()
        && text
            .split('/')
            .all(|part| is_word(part) && !part.starts_with('.'))
}

/// A folder path: the ids' rules (ADR-017), no part starting with `_`, no leading `/`, at
/// most [`MAX_FOLDER_DEPTH`] deep.
fn folder_path(path: String) -> Result<String, ProposalRule> {
    if path.starts_with('/') || path.starts_with('\\') {
        return Err(ProposalRule::FolderAbsolute);
    }
    if let Some(problem) = invalid_id(&path) {
        return Err(ProposalRule::NotAFolder(problem));
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|part| part.starts_with('_')) {
        return Err(ProposalRule::FolderUnderscore);
    }
    if parts.len() > MAX_FOLDER_DEPTH {
        return Err(ProposalRule::FolderTooDeep);
    }
    Ok(path)
}

/// The destination a proposal goes to by default: `from-agents-<date>`, `date` as
/// `YYYY-MM-DD`, like an import's folder named after its source.
pub fn default_destination(date: &str) -> String {
    format!("from-agents-{date}")
}

/// Why a destination cannot hold a proposal's connections.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DestinationProblem {
    #[error("`{destination}` {rule}")]
    NotAFolder {
        destination: String,
        rule: ProposalRule,
    },
}

/// Checks a destination of the personal `servers/`: a folder path.
pub fn check_destination(destination: &str) -> Result<(), DestinationProblem> {
    folder_path(destination.to_owned())
        .map(drop)
        .map_err(|rule| DestinationProblem::NotAFolder {
            destination: destination.to_owned(),
            rule,
        })
}

/// Something a connection would inherit from a `_folder.toml` above it that sends something
/// to its host or runs something when it opens (ADR-035 §6), with the folder file it comes
/// from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inherited {
    /// A password, by its reference (`keychain:directory`): the reference only, never a value.
    Password {
        reference: String,
        from: PathBuf,
    },
    AgentForwarding {
        from: PathBuf,
    },
    X11 {
        from: PathBuf,
    },
    LoginCommands {
        count: usize,
        from: PathBuf,
    },
    Command {
        from: PathBuf,
    },
    /// One of the person's tools that runs before it connects.
    BeforeConnect {
        tool: String,
        from: PathBuf,
    },
    /// Forwards that start with its sessions, by the port each listens on.
    ForwardsWithSession {
        ports: Vec<u16>,
        from: PathBuf,
    },
    /// A tool that opens when it is opened.
    ToolOpens {
        tool: String,
        from: PathBuf,
    },
}

/// What the review flags on a connection: why it is not ticked by default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewFlag {
    /// It would inherit something that sends or runs something.
    Inherits(Inherited),
    /// The same host and port as one of the person's connections.
    SameHostAndPort(ConnectionKey),
    /// The same name as one of the person's connections, on another host.
    SameName(ConnectionKey),
    /// It names a network profile the person does not have.
    UnknownProfile(String),
    /// Its network profile, the person's own, runs a program before its route opens (ADR-046):
    /// the program as its file writes it, never its arguments.
    RunsProfileProgram { profile: String, program: String },
    /// It names an environment type the person does not have.
    UnknownType(String),
    /// No environment type: neither it nor a folder above names one.
    NoType,
    /// Its environment type cannot be told (a file of types does not load): counted as guarded.
    TypeCannotBeTold,
    /// A `${user.…}` variable the person has not given a value.
    MissingVariable(String),
}

/// Its environment type, as the person's files tell it there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewEnvironment {
    Type(Environment),
    None,
    Unknown {
        id: String,
    },
    /// A file of types does not load: guarded, as everywhere.
    CannotBeTold,
}

impl ReviewEnvironment {
    /// Whether turning agent access on would ask twice (MCP-8).
    pub fn guarded(&self) -> bool {
        match self {
            ReviewEnvironment::Type(environment) => environment.guarded,
            ReviewEnvironment::None => false,
            ReviewEnvironment::Unknown { .. } | ReviewEnvironment::CannotBeTold => true,
        }
    }
}

/// One proposed connection as the person reviews it, in a destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewedConnection {
    /// Its number in the agent's call, counted from 1.
    pub item: usize,
    /// The personal connection it would be: the id chosen by the core, never by the agent; a
    /// taken one gets a number.
    pub key: ConnectionKey,
    /// Its file as it would be written.
    pub server: ServerFile,
    /// What it would reach, resolved there: host, user, port, route, environment type. Or
    /// why it does not resolve there (a variable not given, a profile not there).
    pub resolved: Result<Box<ResolvedConnection>, ResolveError>,
    pub environment: ReviewEnvironment,
    pub flags: Vec<ReviewFlag>,
}

impl ReviewedConnection {
    /// Ticked in the review unless something is flagged.
    pub fn ticked_by_default(&self) -> bool {
        self.flags.is_empty()
    }
}

/// A proposal as the person reviews it for a destination of their personal `servers/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalReview {
    pub destination: String,
    /// In the order of the agent's call.
    pub connections: Vec<ReviewedConnection>,
}

impl ProposalReview {
    /// What accepting writes: the connections whose item numbers are in `ticked`, as an
    /// import for [`crate::save_import`]. No profile: an agent never writes a route.
    pub fn import(&self, ticked: &BTreeSet<usize>) -> ConnectionImport {
        ConnectionImport {
            servers: self
                .connections
                .iter()
                .filter(|connection| ticked.contains(&connection.item))
                .map(|connection| ImportedServer {
                    id: connection.key.id.clone(),
                    alias: connection
                        .server
                        .name
                        .clone()
                        .unwrap_or_else(|| connection.server.host.clone()),
                    line: None,
                    server: connection.server.clone(),
                })
                .collect(),
            profiles: Vec::new(),
            notes: Vec::new(),
        }
    }
}

impl Config {
    /// Builds the review of `proposed` (each with its number in the agent's call) for the
    /// destination `destination` of the personal `servers/` (ADR-035 §6): each connection with
    /// the id it would get there, resolved as it would be (with `${env:…}` of the folders
    /// above read from `environment`), and flagged for what it would inherit that sends or runs
    /// something, for a duplicate of one of the person's connections, and for what it names
    /// that the person does not have. Nothing is written.
    pub fn review_proposal(
        &self,
        destination: &str,
        proposed: &[(usize, ProposedConnection)],
        environment: &dyn Fn(&str) -> Option<String>,
    ) -> Result<ProposalReview, DestinationProblem> {
        check_destination(destination)?;
        let servers_dir = self.personal_folder().join(SERVERS_DIR);
        let mut taken: HashSet<String> = self
            .list()
            .iter()
            .filter(|summary| summary.key.folder.is_none())
            .map(|summary| summary.key.id.as_str().to_ascii_lowercase())
            .collect();
        let mut chosen = Vec::with_capacity(proposed.len());
        for (item, connection) in proposed {
            let server = connection.server_file();
            let id = free_id(destination, connection, &mut taken, &servers_dir);
            chosen.push((*item, id, server));
        }
        let theirs = self.existing_for_review();
        let with = self.with_personal_servers(
            chosen
                .iter()
                .map(|(_, id, server)| (id.clone(), server.clone()))
                .collect(),
        );
        let connections = chosen
            .into_iter()
            .map(|(item, id, server)| {
                let key = ConnectionKey::personal(id);
                with.reviewed(item, key, server, &theirs, environment)
            })
            .collect();
        Ok(ProposalReview {
            destination: destination.to_owned(),
            connections,
        })
    }

    /// One connection of a review, in this configuration, where it has been put.
    fn reviewed(
        &self,
        item: usize,
        key: ConnectionKey,
        server: ServerFile,
        theirs: &[Existing],
        environment: &dyn Fn(&str) -> Option<String>,
    ) -> ReviewedConnection {
        let mut flags = Vec::new();
        let inherited = self.inherited(&key).ok();
        let merged = inherited
            .as_ref()
            .map_or(&server, |inherited| inherited.server());
        let origin = |field: Field| -> PathBuf {
            inherited
                .as_ref()
                .and_then(|inherited| inherited.origin(&field))
                .map(PathBuf::from)
                .unwrap_or_default()
        };
        if let Some(password) = &merged.password {
            flags.push(ReviewFlag::Inherits(Inherited::Password {
                reference: password.secret.clone(),
                from: origin(Field::Password),
            }));
        }
        if let Some(session) = &merged.session {
            if session.agent_forwarding == Some(true) {
                flags.push(ReviewFlag::Inherits(Inherited::AgentForwarding {
                    from: origin(Field::SessionAgentForwarding),
                }));
            }
            if session.x11 == Some(true) {
                flags.push(ReviewFlag::Inherits(Inherited::X11 {
                    from: origin(Field::SessionX11),
                }));
            }
            if let Some(commands) = session.login_commands.as_ref().filter(|c| !c.is_empty()) {
                flags.push(ReviewFlag::Inherits(Inherited::LoginCommands {
                    count: commands.len(),
                    from: origin(Field::SessionLoginCommands),
                }));
            }
            if session
                .command
                .as_ref()
                .is_some_and(|command| !command.trim().is_empty())
            {
                flags.push(ReviewFlag::Inherits(Inherited::Command {
                    from: origin(Field::SessionCommand),
                }));
            }
        }
        if let Some(tool) = merged
            .before_connect
            .as_ref()
            .filter(|tool| !tool.trim().is_empty())
        {
            flags.push(ReviewFlag::Inherits(Inherited::BeforeConnect {
                tool: tool.clone(),
                from: origin(Field::BeforeConnect),
            }));
        }
        let ports: Vec<u16> = merged
            .forwards
            .iter()
            .flatten()
            .filter(|forward| forward.starts_with_session())
            .map(|forward| forward.port)
            .collect();
        if !ports.is_empty() {
            flags.push(ReviewFlag::Inherits(Inherited::ForwardsWithSession {
                ports,
                from: origin(Field::Forwards),
            }));
        }
        for tool in merged.tools.iter().flatten() {
            if tool.open == Some(true) {
                flags.push(ReviewFlag::Inherits(Inherited::ToolOpens {
                    tool: tool.name.clone(),
                    from: origin(Field::Tools),
                }));
            }
        }

        let port = merged.port.unwrap_or(match merged.protocol {
            Some(Protocol::Telnet) => 23,
            Some(Protocol::Ssh | Protocol::Local) | None => 22,
        });
        let name = server.name.clone().unwrap_or_else(|| {
            key.id
                .as_str()
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned()
        });
        for existing in theirs {
            if existing.host.eq_ignore_ascii_case(&server.host) && existing.port == port {
                flags.push(ReviewFlag::SameHostAndPort(existing.key.clone()));
            } else if existing.name.eq_ignore_ascii_case(&name) {
                flags.push(ReviewFlag::SameName(existing.key.clone()));
            }
        }

        if let Some(tunnel) = merged
            .tunnel
            .as_deref()
            .map(str::trim)
            .filter(|tunnel| !tunnel.is_empty())
        {
            if !self.profile_found(tunnel) {
                flags.push(ReviewFlag::UnknownProfile(tunnel.to_owned()));
            }
            // By its name, not by what resolves: a value it still needs hides nothing.
            if let Some(before) = self
                .personal_profile(tunnel)
                .and_then(|profile| profile.before.as_ref())
            {
                flags.push(ReviewFlag::RunsProfileProgram {
                    profile: tunnel.to_owned(),
                    program: before.program.clone(),
                });
            }
        }

        let environment_type = match merged.env.as_deref() {
            None => ReviewEnvironment::None,
            Some(label) => match resolve_type(label, &[], self.personal_types()) {
                Ok(Some(found)) => ReviewEnvironment::Type(found),
                Ok(None) => ReviewEnvironment::None,
                Err(TypeRefusal::Unknown { id, .. }) => ReviewEnvironment::Unknown { id },
                Err(TypeRefusal::Broken(_)) => ReviewEnvironment::CannotBeTold,
            },
        };
        match &environment_type {
            ReviewEnvironment::Type(_) => {}
            ReviewEnvironment::None => flags.push(ReviewFlag::NoType),
            ReviewEnvironment::Unknown { id } => flags.push(ReviewFlag::UnknownType(id.clone())),
            ReviewEnvironment::CannotBeTold => flags.push(ReviewFlag::TypeCannotBeTold),
        }

        let resolved = self.resolve_with(&key, environment).map(Box::new);
        if let Err(ResolveError::MissingVariables { names }) = &resolved {
            for name in names {
                flags.push(ReviewFlag::MissingVariable(name.to_string()));
            }
        }
        ReviewedConnection {
            item,
            key,
            server,
            resolved,
            environment: environment_type,
            flags,
        }
    }

    /// Every connection of the person's that loads, as a review compares it: its host as
    /// written, its port with its folders' defaults, its name.
    fn existing_for_review(&self) -> Vec<Existing> {
        self.list()
            .into_iter()
            .filter_map(|summary| {
                let Listing::Server(overview) = summary.listing else {
                    return None;
                };
                if overview.protocol == Protocol::Local {
                    return None;
                }
                let port = self
                    .inherited(&summary.key)
                    .ok()
                    .and_then(|inherited| inherited.server().port)
                    .unwrap_or(match overview.protocol {
                        Protocol::Telnet => 23,
                        Protocol::Ssh | Protocol::Local => 22,
                    });
                Some(Existing {
                    key: summary.key,
                    host: overview.host,
                    port,
                    name: overview.name,
                })
            })
            .collect()
    }
}

/// One of the person's connections, as a review compares a proposed one with it.
struct Existing {
    key: ConnectionKey,
    host: String,
    port: u16,
    name: String,
}

/// The id a proposed connection gets in `destination`: its folder path, then a name from its
/// `name` (else its host) of letters, digits, `.`, `_`, `-` and spaces, with a number after it
/// while it is taken.
fn free_id(
    destination: &str,
    connection: &ProposedConnection,
    taken: &mut HashSet<String>,
    servers_dir: &std::path::Path,
) -> ConnectionId {
    let mut base = destination.to_owned();
    if let Some(folder) = &connection.folder {
        base.push('/');
        base.push_str(folder);
    }
    let plain = |text: &str| {
        let kept: String = text
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ') {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        file_name(&kept)
    };
    let mut stem = plain(connection.name.as_deref().unwrap_or(&connection.host));
    if stem.starts_with('_') || invalid_id(&format!("{base}/{stem}")).is_some() {
        stem = plain(&connection.host);
    }
    if stem.starts_with('_') || invalid_id(&format!("{base}/{stem}")).is_some() {
        stem = "host".to_owned();
    }
    let mut number = 1;
    loop {
        let candidate = if number == 1 {
            format!("{base}/{stem}")
        } else {
            format!("{base}/{stem}-{number}")
        };
        let id = ConnectionId::new(candidate.clone());
        let lower = candidate.to_ascii_lowercase();
        if !taken.contains(&lower) && !server_path(servers_dir, &id).exists() {
            taken.insert(lower);
            return id;
        }
        number += 1;
    }
}
