//! [`Config`]: the layers loaded, what the tree shows, and a connection resolved.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::folder::{self, SERVERS_DIR, TEAM_DIR};
use crate::inherit::{Field, InheritedServer, inherit};
use crate::model::PasswordRef;
use crate::model::{FolderFile, Protocol, ServerFile, parse_folder, parse_server};
use crate::problem::FileProblem;
use crate::types::{TypeRefusal, TypesLayer, load_types, resolve_type};
use crate::vars::{self, Piece, UserVariables, load_user_variables};
use crate::{
    AgentAccess, AuthMethod, ConnectionId, ConnectionKey, FolderRoot, Knock, KnockProtocol,
    NetworkOptions, PortKnock, ResolveError, ResolvedConnection, ResolvedEndpoint, ResolvedHop,
    ResolvedRoute, SecretRef, SessionOptions, TerminalOptions, server_password_entry,
};

/// The personal folder and the open team folders, loaded. A file that does not load is a
/// problem shown beside the rest, which still loads.
#[derive(Debug, Clone)]
pub struct Config {
    personal: PathBuf,
    /// Every server of every layer, sorted by key.
    servers: Vec<Entry>,
    /// Every folder file of every layer, sorted by layer and path.
    folders: Vec<FolderEntry>,
    /// What could not be read that is not a server: a folder, a name that is not text.
    problems: Vec<FileProblem>,
    /// The `[vars]` of the personal `user.toml`.
    user: UserVariables,
    /// The personal `connection-types.toml`.
    types: TypesLayer,
}

#[derive(Debug, Clone)]
struct Entry {
    key: ConnectionKey,
    file: PathBuf,
    state: EntryState,
}

#[derive(Debug, Clone)]
enum EntryState {
    Loaded(Box<ServerFile>),
    Broken(FileProblem),
}

#[derive(Debug, Clone)]
struct FolderEntry {
    layer: Option<FolderRoot>,
    path: String,
    file: PathBuf,
    state: FolderState,
}

#[derive(Debug, Clone)]
enum FolderState {
    Loaded(Box<FolderFile>),
    Broken(FileProblem),
}

/// A directory of `servers/` that has a `_folder.toml`, as the tree shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderSummary {
    /// Its team folder; `None` for the personal one.
    pub layer: Option<FolderRoot>,
    /// Its directory under `servers/`, with `/` between folders; `""` for `servers/` itself.
    pub path: String,
    /// Its `_folder.toml`.
    pub file: PathBuf,
    pub listing: FolderListing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderListing {
    Folder {
        /// Its `name`, else its directory's name (`""` for `servers/` itself).
        name: String,
        description: Option<String>,
    },
    /// Its file does not load: no server below it is resolved until it does.
    Broken(FileProblem),
}

/// One connection as the tree shows it. Nothing in it is resolved: no variable replaced, no
/// secret named, and a team folder's connection is listed whether it is trusted or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionSummary {
    pub key: ConnectionKey,
    /// Its file.
    pub file: PathBuf,
    pub listing: Listing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listing {
    Server(ServerOverview),
    /// Its file does not load: the tree shows it with its problem.
    Broken(FileProblem),
}

/// What the tree shows of a server: its own name, description and host, and its tags,
/// protocol and environment type with its folders' defaults applied (as its own file says
/// them when a folder file above it does not load).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerOverview {
    /// Its `name`, else its file's name.
    pub name: String,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub protocol: Protocol,
    /// As written: it may name a variable.
    pub host: String,
    /// The id of its environment type, as written.
    pub env: Option<String>,
}

impl Config {
    /// Loads the personal folder (`personal`, usually [`folder::personal_folder`]) and the
    /// open team folders (each a repository's root, the directory that holds `.spelaion/`).
    pub fn load(personal: &Path, folders: &[FolderRoot]) -> Config {
        let mut config = Config {
            personal: personal.to_path_buf(),
            servers: Vec::new(),
            folders: Vec::new(),
            problems: Vec::new(),
            user: load_user_variables(personal),
            types: load_types(personal, false),
        };
        config.load_layer(None, &personal.join(SERVERS_DIR));
        for root in folders {
            let servers = root.as_path().join(TEAM_DIR).join(SERVERS_DIR);
            config.load_layer(Some(root.clone()), &servers);
        }
        config.servers.sort_by(|a, b| a.key.cmp(&b.key));
        config
            .folders
            .sort_by(|a, b| (&a.layer, &a.path).cmp(&(&b.layer, &b.path)));
        config
    }

    fn load_layer(&mut self, folder: Option<FolderRoot>, servers: &Path) {
        let found = folder::find_servers(servers);
        self.problems.extend(found.problems);
        for found_folder in found.folders {
            let state = match found_folder
                .text
                .and_then(|text| parse_folder(&found_folder.file, &text))
            {
                Ok(file) => FolderState::Loaded(Box::new(file)),
                Err(problem) => FolderState::Broken(problem),
            };
            self.folders.push(FolderEntry {
                layer: folder.clone(),
                path: found_folder.path,
                file: found_folder.file,
                state,
            });
        }
        for server in found.servers {
            let state = match server
                .text
                .and_then(|text| parse_server(&server.file, &text))
            {
                Ok(file) => EntryState::Loaded(Box::new(file)),
                Err(problem) => EntryState::Broken(problem),
            };
            self.servers.push(Entry {
                key: ConnectionKey {
                    folder: folder.clone(),
                    id: server.id,
                },
                file: server.file,
                state,
            });
        }
    }

    /// The personal folder it was loaded from.
    pub fn personal_folder(&self) -> &Path {
        &self.personal
    }

    /// The personal `connection-types.toml`, as loaded (`tree.rs` names a server's type).
    pub(crate) fn personal_types(&self) -> &TypesLayer {
        &self.types
    }

    /// Everything the tree shows, trusted or not, sorted by key. No variable replaced, no
    /// secret named.
    pub fn list(&self) -> Vec<ConnectionSummary> {
        self.servers
            .iter()
            .map(|entry| ConnectionSummary {
                key: entry.key.clone(),
                file: entry.file.clone(),
                listing: match &entry.state {
                    EntryState::Loaded(own) => {
                        let inherited = self.inherit(entry, own).ok();
                        let server = inherited.as_ref().map_or(&**own, InheritedServer::server);
                        Listing::Server(ServerOverview {
                            name: display_name(&entry.key.id, server),
                            description: server.description.clone(),
                            tags: server.tags.clone().unwrap_or_default(),
                            protocol: server.protocol.unwrap_or_default(),
                            host: server.host.clone(),
                            env: server.env.clone(),
                        })
                    }
                    EntryState::Broken(problem) => Listing::Broken(problem.clone()),
                },
            })
            .collect()
    }

    /// Every directory of `servers/` with a `_folder.toml`, in every layer, sorted by layer and
    /// path. Trusted or not; no variable replaced.
    pub fn folders(&self) -> Vec<FolderSummary> {
        self.folders
            .iter()
            .map(|entry| FolderSummary {
                layer: entry.layer.clone(),
                path: entry.path.clone(),
                file: entry.file.clone(),
                listing: match &entry.state {
                    FolderState::Loaded(folder) => FolderListing::Folder {
                        name: folder.name.clone().unwrap_or_else(|| {
                            entry.path.rsplit('/').next().unwrap_or_default().to_owned()
                        }),
                        description: folder.description.clone(),
                    },
                    FolderState::Broken(problem) => FolderListing::Broken(problem.clone()),
                },
            })
            .collect()
    }

    /// Every file that did not load: the broken servers and folder files, `user.toml`,
    /// `connection-types.toml`, and whatever could not be read.
    pub fn problems(&self) -> Vec<FileProblem> {
        let servers = self.servers.iter().filter_map(|entry| match &entry.state {
            EntryState::Broken(problem) => Some(problem.clone()),
            EntryState::Loaded(_) => None,
        });
        let folders = self.folders.iter().filter_map(|entry| match &entry.state {
            FolderState::Broken(problem) => Some(problem.clone()),
            FolderState::Loaded(_) => None,
        });
        let user = match &self.user {
            UserVariables::Broken(problem) => Some(problem.clone()),
            UserVariables::Loaded(_) => None,
        };
        let types = match &self.types {
            TypesLayer::Broken(problem) => Some(problem.clone()),
            TypesLayer::Absent | TypesLayer::Loaded(_) => None,
        };
        servers
            .chain(folders)
            .chain(user)
            .chain(types)
            .chain(self.problems.iter().cloned())
            .collect()
    }

    /// A server with the defaults of every `_folder.toml` above it applied, and the file each
    /// value came from: what the editor shows as inherited. Trusted or not, it resolves
    /// nothing: no variable replaced, no reference read.
    ///
    /// [`ResolveError::NotFound`] when there is no such server; [`ResolveError::Invalid`] when
    /// its file, or a folder file above it, does not load: a default is never dropped
    /// silently.
    pub fn inherited(&self, key: &ConnectionKey) -> Result<InheritedServer, ResolveError> {
        let entry = self
            .entry(key)
            .ok_or_else(|| ResolveError::NotFound { key: key.clone() })?;
        let message = match &entry.state {
            EntryState::Loaded(server) => match self.inherit(entry, server) {
                Ok(inherited) => return Ok(inherited),
                Err(message) => message,
            },
            EntryState::Broken(problem) => problem.to_string(),
        };
        Err(ResolveError::Invalid {
            key: key.clone(),
            message,
        })
    }

    /// The folder files above `entry`, from `servers/` down, applied to its file; or why one
    /// of them does not load.
    fn inherit(&self, entry: &Entry, server: &ServerFile) -> Result<InheritedServer, String> {
        let mut folders = Vec::new();
        for path in folders_above(&entry.key.id) {
            let Some(found) = self.folder(entry.key.folder.as_ref(), &path) else {
                continue;
            };
            match &found.state {
                FolderState::Loaded(folder) => folders.push((found.file.as_path(), &**folder)),
                FolderState::Broken(problem) => {
                    return Err(format!(
                        "{problem}; that folder's defaults apply to this server, which is not \
                         used until the file loads"
                    ));
                }
            }
        }
        Ok(inherit(&entry.file, server, &folders))
    }

    fn folder(&self, layer: Option<&FolderRoot>, path: &str) -> Option<&FolderEntry> {
        self.folders
            .binary_search_by(|entry| {
                (entry.layer.as_ref(), entry.path.as_str()).cmp(&(layer, path))
            })
            .ok()
            .map(|index| &self.folders[index])
    }

    /// A server's file as it was read, for the editor: `None` if there is no such server or
    /// its file does not load.
    pub fn server(&self, key: &ConnectionKey) -> Option<&ServerFile> {
        match &self.entry(key)?.state {
            EntryState::Loaded(server) => Some(server),
            EntryState::Broken(_) => None,
        }
    }

    fn entry(&self, key: &ConnectionKey) -> Option<&Entry> {
        self.servers
            .binary_search_by(|entry| entry.key.cmp(key))
            .ok()
            .map(|index| &self.servers[index])
    }

    /// The connection ready to open. It refuses in this order, resolving nothing of the item
    /// before refusing it: it exists; its folder is trusted; it is as it was when trusted;
    /// every per-person variable has a value; it is valid.
    ///
    /// Today it resolves a personal server with its folders' defaults, its variables replaced
    /// and its environment type: team folders are never trusted yet (their trust is SSH-39),
    /// and a server that needs what is not read yet (a network profile, a password reference)
    /// is refused as [`ResolveError::Invalid`], saying what and in which file, never resolved
    /// in part. So is one whose own file, or a folder file above it, does not load.
    ///
    /// `${env:…}` is read from the app's own environment.
    pub fn resolve(&self, key: &ConnectionKey) -> Result<ResolvedConnection, ResolveError> {
        self.resolve_with(key, &|name| std::env::var(name).ok())
    }

    /// [`resolve`](Self::resolve), with `${env:<NAME>}` read from `environment` instead of the
    /// app's own environment.
    pub fn resolve_with(
        &self,
        key: &ConnectionKey,
        environment: &dyn Fn(&str) -> Option<String>,
    ) -> Result<ResolvedConnection, ResolveError> {
        let entry = self
            .entry(key)
            .ok_or_else(|| ResolveError::NotFound { key: key.clone() })?;
        if let Some(folder) = &key.folder {
            return Err(ResolveError::Untrusted {
                folder: folder.clone(),
            });
        }
        let inherited = self.inherited(key)?;
        let invalid = |problems: Vec<String>| ResolveError::Invalid {
            key: key.clone(),
            message: format!("{}: {}", entry.file.display(), problems.join("; ")),
        };
        // Every variable first, all the missing ones together, before anything else of the
        // server is read: no secret reference is given out before the values are complete.
        let replaced = match replace_variables(&inherited, &self.user, environment) {
            Ok(server) => server,
            Err(Unreplaced::Missing(names)) => {
                return Err(ResolveError::MissingVariables { names });
            }
            Err(Unreplaced::Invalid(problems)) => return Err(invalid(problems)),
        };
        resolve_server(key, &inherited.with_server(replaced), &self.types).map_err(invalid)
    }

    /// The person's values for `${user.<name>}`, from the `[vars]` of `user.toml`: `None` when
    /// that file does not load (its problem is in [`problems`](Self::problems)).
    pub fn user_variables(&self) -> Option<&BTreeMap<String, String>> {
        match &self.user {
            UserVariables::Loaded(vars) => Some(vars),
            UserVariables::Broken(_) => None,
        }
    }
}

/// The directories of `servers/` whose `_folder.toml` applies to server `id`, from `servers/`
/// itself (`""`) down to its own: `""`, `prod`, `prod/eu` for `prod/eu/web-1`.
fn folders_above(id: &ConnectionId) -> Vec<String> {
    let mut paths = vec![String::new()];
    let parts: Vec<&str> = id.as_str().split('/').collect();
    for depth in 1..parts.len() {
        paths.push(parts[..depth].join("/"));
    }
    paths
}

fn display_name(id: &ConnectionId, server: &ServerFile) -> String {
    server.name.clone().unwrap_or_else(|| {
        id.as_str()
            .rsplit('/')
            .next()
            .unwrap_or(id.as_str())
            .to_owned()
    })
}

/// ` (from <folder file>)` when `field`'s value came from a folder above, else nothing: a
/// problem names the file to change.
fn from(inherited: &InheritedServer, field: &Field) -> String {
    match inherited.origin(field) {
        Some(origin) if inherited.is_inherited(field) => format!(" (from {})", origin.display()),
        Some(_) | None => String::new(),
    }
}

/// The reasons a server is not valid, each naming the folder file its value came from when it
/// is not the server's own.
struct Problems<'a> {
    inherited: &'a InheritedServer,
    list: Vec<String>,
}

impl Problems<'_> {
    fn push(&mut self, field: Field, message: impl Into<String>) {
        let message = message.into();
        let from = from(self.inherited, &field);
        self.list.push(format!("{message}{from}"));
    }
}

/// The text values of a server that a connection uses, where variables are replaced. Not
/// `password`: a secret reference is read as written (as SpelaionDB does), so a variable can
/// never choose what it names, nor a program to run. Not `description` nor `tags` either:
/// they are for people, and shown as written.
fn texts_mut(server: &mut ServerFile) -> Vec<(Field, &mut String)> {
    let ServerFile {
        name,
        host,
        env,
        user,
        identity_file,
        tunnel,
        terminal,
        session,
        ..
    } = server;
    let mut texts = vec![(Field::Host, host)];
    for (field, text) in [
        (Field::Name, name),
        (Field::Env, env),
        (Field::User, user),
        (Field::IdentityFile, identity_file),
        (Field::Tunnel, tunnel),
    ] {
        texts.extend(text.as_mut().map(|text| (field, text)));
    }
    if let Some(terminal) = terminal {
        texts.extend(
            terminal
                .term_type
                .as_mut()
                .map(|text| (Field::TerminalType, text)),
        );
        texts.extend(
            terminal
                .encoding
                .as_mut()
                .map(|text| (Field::TerminalEncoding, text)),
        );
    }
    if let Some(session) = session {
        texts.extend(
            session
                .command
                .as_mut()
                .map(|text| (Field::SessionCommand, text)),
        );
        for (name, value) in session.env.iter_mut().flatten() {
            texts.push((Field::SessionEnv(name.clone()), value));
        }
    }
    texts
}

/// Why a server's variables were not replaced.
enum Unreplaced {
    /// `${user.…}` names with no value, in the order the fields name them: `user.<name>`.
    Missing(Vec<String>),
    /// A malformed variable, an environment variable that is not set, or a `user.toml` that
    /// does not load.
    Invalid(Vec<String>),
}

/// The inherited server with every variable of [`texts_mut`] replaced, once: a value is never
/// read again as a variable. The missing `${user.…}` come first and together; only when there
/// are none are the other problems given.
fn replace_variables(
    inherited: &InheritedServer,
    user: &UserVariables,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<ServerFile, Unreplaced> {
    let mut server = inherited.server().clone();
    let mut texts = texts_mut(&mut server);
    let mut missing: Vec<String> = Vec::new();
    let mut problems = Vec::new();
    let mut replaced: Vec<Option<String>> = Vec::with_capacity(texts.len());
    for (field, text) in &texts {
        let from = from(inherited, field);
        let pieces = match vars::parse(text) {
            Ok(pieces) => pieces,
            Err(error) => {
                problems.push(format!("`{field}`: {error}{from}"));
                replaced.push(None);
                continue;
            }
        };
        let mut out = String::with_capacity(text.len());
        let mut complete = true;
        for piece in pieces {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::User(name) => match user {
                    UserVariables::Loaded(vars) => match vars.get(name) {
                        Some(value) => out.push_str(value),
                        None => {
                            complete = false;
                            let name = format!("user.{name}");
                            if !missing.contains(&name) {
                                missing.push(name);
                            }
                        }
                    },
                    UserVariables::Broken(problem) => {
                        complete = false;
                        problems.push(format!(
                            "`{field}` names `${{user.{name}}}`{from}, and {problem}"
                        ));
                    }
                },
                Piece::Env(name) => match environment(name).filter(|value| !value.is_empty()) {
                    Some(value) => out.push_str(&value),
                    None => {
                        complete = false;
                        problems.push(format!(
                            "`{field}` names `${{env:{name}}}`{from}, and the app's environment \
                             has no {name}"
                        ));
                    }
                },
            }
        }
        replaced.push(complete.then_some(out));
    }
    if !missing.is_empty() {
        return Err(Unreplaced::Missing(missing));
    }
    if !problems.is_empty() {
        return Err(Unreplaced::Invalid(problems));
    }
    for ((_, text), value) in texts.iter_mut().zip(replaced) {
        if let Some(value) = value {
            **text = value;
        }
    }
    drop(texts);
    Ok(server)
}

/// A personal server with its folders' defaults applied and its variables replaced, or every
/// reason it is not valid. `types` is the personal layer of environment types; no team
/// folder is trusted yet, so no team layer counts (SSH-39 adds the trusted ones).
fn resolve_server(
    key: &ConnectionKey,
    inherited: &InheritedServer,
    types: &TypesLayer,
) -> Result<ResolvedConnection, Vec<String>> {
    let server = inherited.server();
    let mut problems = Problems {
        inherited,
        list: Vec::new(),
    };
    let protocol = server.protocol.unwrap_or_default();

    // What is not read yet: refused, never ignored. `tunnel = ""` is no profile, whatever a
    // folder above says.
    if let Some(tunnel) = server.tunnel.as_deref().filter(|t| !t.is_empty()) {
        problems.push(
            Field::Tunnel,
            format!(
                "network profiles cannot be used yet (`tunnel = \"{tunnel}\"`); \
                 `tunnel = \"\"` or no `tunnel` connects directly"
            ),
        );
    }
    let environment = match server.env.as_deref() {
        None => None,
        Some(label) => match resolve_type(label, &[], types) {
            Ok(environment) => environment,
            Err(TypeRefusal::Unknown { id, known }) => {
                problems.push(
                    Field::Env,
                    format!(
                        "`env = \"{label}\"` names no environment type: `{id}` is not one of {}",
                        known
                            .iter()
                            .map(|known| format!("`{known}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
                None
            }
            Err(TypeRefusal::Broken(problem)) => {
                problems.push(
                    Field::Env,
                    format!(
                        "`env = \"{label}\"` needs the environment types, and {problem}; a \
                         server with a type waits until the file loads"
                    ),
                );
                None
            }
        },
    };

    let host = server.host.trim();
    if host.is_empty() {
        problems.push(Field::Host, "`host` is empty");
    }
    let port = match server.port {
        Some(0) => {
            problems.push(Field::Port, "`port` is 0");
            0
        }
        Some(port) => port,
        None => match protocol {
            Protocol::Ssh => 22,
            Protocol::Telnet => 23,
        },
    };

    let terminal = terminal_options(server, &mut problems);
    let network = network_options(server, &mut problems);
    // Network profiles are SSH-33's: until then the route is always direct.
    let route = ResolvedRoute::default();
    let knock = port_knock(server, &route, &mut problems);

    let endpoint = match protocol {
        Protocol::Ssh => ssh_endpoint(key, server, host, port, &mut problems),
        Protocol::Telnet => {
            // Only the server's own file can say these here: a folder's SSH-only defaults do
            // not reach a Telnet server.
            for (field, name, written) in [
                (Field::User, "user", server.user.is_some()),
                (Field::Auth, "auth", server.auth.is_some()),
                (
                    Field::IdentityFile,
                    "identity_file",
                    server.identity_file.is_some(),
                ),
                (Field::Password, "password", server.password.is_some()),
                (
                    Field::LegacyAlgorithms,
                    "legacy_algorithms",
                    server.legacy_algorithms.is_some(),
                ),
            ] {
                if written {
                    problems.push(
                        field,
                        format!(
                            "`{name}` is not for a Telnet server: the device asks, and the person answers"
                        ),
                    );
                }
            }
            if server.session.is_some() {
                problems.list.push(
                    "`[session]` is not for a Telnet server: the device asks, and the person answers"
                        .into(),
                );
            }
            ResolvedEndpoint::Telnet {
                host: host.to_owned(),
                port,
            }
        }
    };
    let session = match &server.session {
        Some(session) => SessionOptions {
            command: session.command.clone(),
            env: session
                .env
                .iter()
                .flatten()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            agent_forwarding: session.agent_forwarding.unwrap_or(false),
            x11: session.x11.unwrap_or(false),
        },
        None => SessionOptions::default(),
    };

    if !problems.list.is_empty() {
        return Err(problems.list);
    }
    Ok(ResolvedConnection {
        key: key.clone(),
        name: display_name(&key.id, server),
        endpoint,
        route,
        environment,
        terminal,
        session,
        network,
        knock,
        // A folder's reaches only SSH servers (`ssh_only`), and a Telnet server's own is
        // refused above.
        legacy_algorithms: protocol == Protocol::Ssh && server.legacy_algorithms.unwrap_or(false),
        // Only the person's `ssh/agents.toml` turns it on (SSH-60): never a server's file,
        // nor a folder's.
        agent_access: AgentAccess::default(),
    })
}

fn ssh_endpoint(
    key: &ConnectionKey,
    server: &ServerFile,
    host: &str,
    port: u16,
    problems: &mut Problems<'_>,
) -> ResolvedEndpoint {
    let user = match server.user.as_deref().map(str::trim) {
        Some(user) if !user.is_empty() => user.to_owned(),
        Some(_) => {
            problems.push(Field::User, "`user` is empty");
            String::new()
        }
        None => {
            problems.push(Field::User, "an SSH server needs a `user`");
            String::new()
        }
    };
    let auth = server
        .auth
        .clone()
        .unwrap_or_else(|| vec![AuthMethod::Agent]);
    if auth.is_empty() {
        problems.push(Field::Auth, "`auth` lists no way to authenticate");
    }
    let identity_file = server
        .identity_file
        .as_deref()
        .and_then(|path| match expand_home(path) {
            Ok(path) => Some(path),
            Err(problem) => {
                problems.push(Field::IdentityFile, problem);
                None
            }
        });
    let password = server
        .password
        .as_ref()
        .and_then(|reference| password_reference(key, reference, problems));
    ResolvedEndpoint::Ssh {
        server: ResolvedHop {
            host: host.to_owned(),
            port,
            user,
            auth,
            identity_file,
            password,
            command: None,
        },
    }
}

/// Where a server's own password is (ADR-017). `keychain` is the server's own entry of the
/// system's keychain; the other references (`keychain:<name>`, `prompt`, `env:`, `op://`,
/// `cmd:`) arrive with SSH-83, and are refused until then. The message never repeats what is
/// written: a password typed there by mistake would be shown.
fn password_reference(
    key: &ConnectionKey,
    reference: &PasswordRef,
    problems: &mut Problems<'_>,
) -> Option<SecretRef> {
    if reference.secret.trim() != "keychain" {
        problems.push(
            Field::Password,
            "this kind of password reference cannot be used yet: only \
             `password = { secret = \"keychain\" }` can",
        );
        return None;
    }
    match server_password_entry(key) {
        Some(entry) => Some(SecretRef::Keychain { entry }),
        None => {
            // A team folder's entries carry its path (SSH-83); its servers are not resolved
            // before it is trusted anyway.
            problems.push(
                Field::Password,
                "a team folder's keychain entries cannot be used yet",
            );
            None
        }
    }
}

fn expand_home(path: &str) -> Result<PathBuf, String> {
    if path.trim().is_empty() {
        return Err("`identity_file` is empty".into());
    }
    match path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        Some(rest) => folder::home_dir()
            .map(|home| home.join(rest))
            .ok_or_else(|| "`identity_file` starts with `~/`, and there is no home folder".into()),
        None => Ok(PathBuf::from(path)),
    }
}

fn terminal_options(server: &ServerFile, problems: &mut Problems<'_>) -> TerminalOptions {
    let mut options = TerminalOptions::default();
    let Some(terminal) = &server.terminal else {
        return options;
    };
    for (field, value, target) in [
        (
            Field::TerminalType,
            &terminal.term_type,
            &mut options.term_type,
        ),
        (
            Field::TerminalEncoding,
            &terminal.encoding,
            &mut options.encoding,
        ),
    ] {
        match value.as_deref().map(str::trim) {
            Some("") => {
                let message = format!("`{field}` is empty");
                problems.push(field, message);
            }
            Some(value) => *target = value.to_owned(),
            None => {}
        }
    }
    options
}

/// The knock sequence, knocked at the first address `route` reaches. Knocking opens a port to
/// whoever knocks, so it is done only from this machine to an address it connects to itself:
/// a route that starts with a proxy is refused with one (through the proxy it would open the
/// port to everyone behind it, around it it would bypass the proxy), and so is one whose first
/// hop is an external command.
fn port_knock(
    server: &ServerFile,
    route: &ResolvedRoute,
    problems: &mut Problems<'_>,
) -> Option<PortKnock> {
    let steps = server.knock.as_ref().filter(|steps| !steps.is_empty())?;
    let pause_ms = match server.knock_pause_ms {
        Some(ms) if ms > PortKnock::MAX_PAUSE_MS => {
            problems.push(
                Field::KnockPauseMs,
                format!(
                    "`knock_pause_ms` is at most {} (ten seconds)",
                    PortKnock::MAX_PAUSE_MS
                ),
            );
            PortKnock::DEFAULT_PAUSE_MS
        }
        Some(ms) => ms,
        None => PortKnock::DEFAULT_PAUSE_MS,
    };
    if steps.iter().any(|step| step.port == 0) {
        problems.push(Field::Knock, "`knock` has a port 0");
    }
    if route.proxy.is_some() {
        problems.push(
            Field::Knock,
            "`knock` cannot be used with a network profile that starts with a proxy: knocking \
             through it would open the port to everyone behind the proxy",
        );
    }
    if route.hops.first().is_some_and(|hop| hop.command.is_some()) {
        problems.push(
            Field::Knock,
            "`knock` cannot be used when the first hop is reached by an external command",
        );
    }
    Some(PortKnock {
        knocks: steps
            .iter()
            .map(|step| Knock {
                port: step.port,
                protocol: step.protocol.unwrap_or(KnockProtocol::Tcp),
            })
            .collect(),
        pause_ms,
    })
}

fn network_options(server: &ServerFile, problems: &mut Problems<'_>) -> NetworkOptions {
    let defaults = NetworkOptions::default();
    let connect_timeout = match server.connect_timeout {
        Some(0) => {
            problems.push(
                Field::ConnectTimeout,
                "`connect_timeout` is 0: it would never wait",
            );
            defaults.connect_timeout
        }
        Some(seconds) => seconds,
        None => defaults.connect_timeout,
    };
    NetworkOptions {
        keepalive_interval: match server.keepalive_interval {
            Some(0) => None,
            Some(seconds) => Some(seconds),
            None => defaults.keepalive_interval,
        },
        keepalive_count: server.keepalive_count.unwrap_or(defaults.keepalive_count),
        connect_timeout,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_knock_is_refused_when_the_route_does_not_reach_its_first_address_itself() {
        use crate::model::KnockStep;
        use crate::{ProxyKind, ResolvedProxy};

        let mut server = ServerFile::new("h");
        server.knock = Some(vec![KnockStep {
            port: 7000,
            protocol: None,
        }]);
        let inherited = inherit(Path::new("servers/h.toml"), &server, &[]);
        let hop = ResolvedHop {
            host: "bastion".into(),
            port: 22,
            user: "u".into(),
            auth: vec![AuthMethod::Agent],
            identity_file: None,
            password: None,
            command: None,
        };
        let through_proxy = ResolvedRoute {
            proxy: Some(ResolvedProxy {
                kind: ProxyKind::Socks5,
                host: "proxy".into(),
                port: 1080,
                user: None,
                password: None,
            }),
            hops: vec![hop.clone()],
        };
        let by_command = ResolvedRoute {
            proxy: None,
            hops: vec![ResolvedHop {
                command: Some("connect-somehow %h %p".into()),
                ..hop.clone()
            }],
        };
        let direct = ResolvedRoute {
            proxy: None,
            hops: vec![hop],
        };
        for (route, expected) in [
            (
                &through_proxy,
                Some(
                    "starts with a proxy: knocking through it would open the port to everyone behind the proxy",
                ),
            ),
            (&by_command, Some("external command")),
            (&direct, None),
        ] {
            let mut problems = Problems {
                inherited: &inherited,
                list: Vec::new(),
            };
            let knock = port_knock(inherited.server(), route, &mut problems);
            assert!(knock.is_some());
            match expected {
                Some(expected) => {
                    assert_eq!(problems.list.len(), 1, "{:?}", problems.list);
                    assert!(problems.list[0].contains(expected), "{:?}", problems.list);
                }
                None => assert!(problems.list.is_empty(), "{:?}", problems.list),
            }
        }
    }

    #[test]
    fn the_folders_above_a_server_go_from_servers_down() {
        assert_eq!(folders_above(&ConnectionId::new("web")), [""]);
        assert_eq!(
            folders_above(&ConnectionId::new("prod/eu/web-1")),
            ["", "prod", "prod/eu"]
        );
    }
}
