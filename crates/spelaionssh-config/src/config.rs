//! [`Config`]: the layers loaded, what the tree shows, and a connection resolved.

use std::path::{Path, PathBuf};

use crate::folder::{self, SERVERS_DIR, TEAM_DIR};
use crate::model::{Protocol, ServerFile, parse_server};
use crate::problem::FileProblem;
use crate::{
    AgentAccess, AuthMethod, ConnectionId, ConnectionKey, FolderRoot, NetworkOptions, ResolveError,
    ResolvedConnection, ResolvedEndpoint, ResolvedHop, ResolvedRoute, SessionOptions,
    TerminalOptions,
};

/// The personal folder and the open team folders, loaded. A file that does not load is a
/// problem shown beside the rest, which still loads.
#[derive(Debug, Clone)]
pub struct Config {
    personal: PathBuf,
    /// Every server of every layer, sorted by key.
    servers: Vec<Entry>,
    /// What could not be read that is not a server: a folder, a name that is not text.
    problems: Vec<FileProblem>,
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

/// What the tree shows of a server, as its file says it.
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
            problems: Vec::new(),
        };
        config.load_layer(None, &personal.join(SERVERS_DIR));
        for root in folders {
            let servers = root.as_path().join(TEAM_DIR).join(SERVERS_DIR);
            config.load_layer(Some(root.clone()), &servers);
        }
        config.servers.sort_by(|a, b| a.key.cmp(&b.key));
        config
    }

    fn load_layer(&mut self, folder: Option<FolderRoot>, servers: &Path) {
        let (found, problems) = folder::find_servers(servers);
        self.problems.extend(problems);
        for server in found {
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

    /// Everything the tree shows, trusted or not, sorted by key. No variable replaced, no
    /// secret named.
    pub fn list(&self) -> Vec<ConnectionSummary> {
        self.servers
            .iter()
            .map(|entry| ConnectionSummary {
                key: entry.key.clone(),
                file: entry.file.clone(),
                listing: match &entry.state {
                    EntryState::Loaded(server) => Listing::Server(ServerOverview {
                        name: display_name(&entry.key.id, server),
                        description: server.description.clone(),
                        tags: server.tags.clone().unwrap_or_default(),
                        protocol: server.protocol.unwrap_or_default(),
                        host: server.host.clone(),
                        env: server.env.clone(),
                    }),
                    EntryState::Broken(problem) => Listing::Broken(problem.clone()),
                },
            })
            .collect()
    }

    /// Every file that did not load: the broken servers and whatever could not be read.
    pub fn problems(&self) -> Vec<FileProblem> {
        let broken = self.servers.iter().filter_map(|entry| match &entry.state {
            EntryState::Broken(problem) => Some(problem.clone()),
            EntryState::Loaded(_) => None,
        });
        broken.chain(self.problems.iter().cloned()).collect()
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
    /// Today it resolves a personal server on its own: team folders are never trusted yet
    /// (their trust is SSH-39), and a server that needs what is not read yet (a folder's
    /// defaults, a variable, a network profile, an environment type, a password reference)
    /// is refused as [`ResolveError::Invalid`], saying what, never resolved in part.
    pub fn resolve(&self, key: &ConnectionKey) -> Result<ResolvedConnection, ResolveError> {
        let entry = self
            .entry(key)
            .ok_or_else(|| ResolveError::NotFound { key: key.clone() })?;
        if let Some(folder) = &key.folder {
            return Err(ResolveError::Untrusted {
                folder: folder.clone(),
            });
        }
        let invalid = |message: String| ResolveError::Invalid {
            key: key.clone(),
            message,
        };
        let server = match &entry.state {
            EntryState::Loaded(server) => server,
            EntryState::Broken(problem) => return Err(invalid(problem.to_string())),
        };
        let variables = fields_with_variables(server);
        if !variables.is_empty() {
            return Err(invalid(format!(
                "{}: variables cannot be replaced yet, and {} {} one",
                entry.file.display(),
                list(&variables),
                if variables.len() == 1 {
                    "has"
                } else {
                    "each have"
                },
            )));
        }
        resolve_server(key, server).map_err(|problems| {
            invalid(format!("{}: {}", entry.file.display(), problems.join("; ")))
        })
    }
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

fn list(fields: &[String]) -> String {
    fields
        .iter()
        .map(|field| format!("`{field}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The fields a connection uses that hold a `$`: a variable (`${user.name}`, `${env:X}`) or
/// its escape (`$$`), which SSH-82 replaces. Until then such a server is not resolved: a
/// variable is never sent as it is written.
fn fields_with_variables(server: &ServerFile) -> Vec<String> {
    let terminal = server.terminal.as_ref();
    let session = server.session.as_ref();
    let mut texts: Vec<(String, Option<&String>)> = [
        ("host", Some(&server.host)),
        ("name", server.name.as_ref()),
        ("env", server.env.as_ref()),
        ("user", server.user.as_ref()),
        ("identity_file", server.identity_file.as_ref()),
        ("tunnel", server.tunnel.as_ref()),
        ("terminal.type", terminal.and_then(|t| t.term_type.as_ref())),
        (
            "terminal.encoding",
            terminal.and_then(|t| t.encoding.as_ref()),
        ),
        ("session.command", session.and_then(|s| s.command.as_ref())),
    ]
    .into_iter()
    .map(|(field, text)| (field.to_owned(), text))
    .collect();
    for (name, value) in session.and_then(|s| s.env.as_ref()).into_iter().flatten() {
        texts.push((format!("session.env.{name}"), Some(value)));
    }
    texts
        .into_iter()
        .filter(|(_, text)| text.is_some_and(|text| text.contains('$')))
        .map(|(field, _)| field)
        .collect()
}

/// A personal server with nothing inherited, or every reason it is not valid.
fn resolve_server(
    key: &ConnectionKey,
    server: &ServerFile,
) -> Result<ResolvedConnection, Vec<String>> {
    let mut problems = Vec::new();
    let protocol = server.protocol.unwrap_or_default();

    // What is not read yet: refused, never ignored.
    if let Some(tunnel) = server.tunnel.as_deref().filter(|t| !t.is_empty()) {
        problems.push(format!(
            "network profiles cannot be used yet (`tunnel = \"{tunnel}\"`); \
             `tunnel = \"\"` or no `tunnel` connects directly"
        ));
    }
    if let Some(env) = &server.env {
        // Environment types are read with SSH-116.
        problems.push(format!(
            "environment types cannot be read yet (`env = \"{env}\"`)"
        ));
    }

    let host = server.host.trim();
    if host.is_empty() {
        problems.push("`host` is empty".into());
    }
    let port = match server.port {
        Some(0) => {
            problems.push("`port` is 0".into());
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

    let endpoint = match protocol {
        Protocol::Ssh => ssh_endpoint(server, host, port, &mut problems),
        Protocol::Telnet => {
            for (field, written) in [
                ("user", server.user.is_some()),
                ("auth", server.auth.is_some()),
                ("identity_file", server.identity_file.is_some()),
                ("password", server.password.is_some()),
                ("[session]", server.session.is_some()),
            ] {
                if written {
                    problems.push(format!(
                        "`{field}` is not for a Telnet server: the device asks, and the person answers"
                    ));
                }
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

    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(ResolvedConnection {
        key: key.clone(),
        name: display_name(&key.id, server),
        endpoint,
        route: ResolvedRoute::default(),
        environment: None,
        terminal,
        session,
        network,
        // Only the person's `ssh/agents.toml` turns it on (SSH-60): never a server's file.
        agent_access: AgentAccess::default(),
    })
}

fn ssh_endpoint(
    server: &ServerFile,
    host: &str,
    port: u16,
    problems: &mut Vec<String>,
) -> ResolvedEndpoint {
    let user = match server.user.as_deref().map(str::trim) {
        Some(user) if !user.is_empty() => user.to_owned(),
        Some(_) => {
            problems.push("`user` is empty".into());
            String::new()
        }
        None => {
            problems.push("an SSH server needs a `user`".into());
            String::new()
        }
    };
    let auth = server
        .auth
        .clone()
        .unwrap_or_else(|| vec![AuthMethod::Agent]);
    if auth.is_empty() {
        problems.push("`auth` lists no way to authenticate".into());
    }
    let identity_file = server
        .identity_file
        .as_deref()
        .and_then(|path| match expand_home(path) {
            Ok(path) => Some(path),
            Err(problem) => {
                problems.push(problem);
                None
            }
        });
    if server.password.is_some() {
        // Its reference is read with the keychain's items (SSH-34, SSH-83).
        problems.push("password references cannot be used yet (`password`)".into());
    }
    ResolvedEndpoint::Ssh {
        server: ResolvedHop {
            host: host.to_owned(),
            port,
            user,
            auth,
            identity_file,
            password: None,
            command: None,
        },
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

fn terminal_options(server: &ServerFile, problems: &mut Vec<String>) -> TerminalOptions {
    let mut options = TerminalOptions::default();
    let Some(terminal) = &server.terminal else {
        return options;
    };
    for (field, value, target) in [
        ("terminal.type", &terminal.term_type, &mut options.term_type),
        (
            "terminal.encoding",
            &terminal.encoding,
            &mut options.encoding,
        ),
    ] {
        match value.as_deref().map(str::trim) {
            Some("") => problems.push(format!("`{field}` is empty")),
            Some(value) => *target = value.to_owned(),
            None => {}
        }
    }
    options
}

fn network_options(server: &ServerFile, problems: &mut Vec<String>) -> NetworkOptions {
    let defaults = NetworkOptions::default();
    let connect_timeout = match server.connect_timeout {
        Some(0) => {
            problems.push("`connect_timeout` is 0: it would never wait".into());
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
