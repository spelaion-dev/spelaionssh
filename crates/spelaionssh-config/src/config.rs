//! [`Config`]: the layers loaded, what the tree shows, and a connection resolved.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use spelaion_files::FileOf;

use crate::agents::{AgentRules, AgentTarget, AgentsState, changing_access, load_agents};
use crate::clusters::{
    CLUSTERS_DIR, ClusterEntry, ClusterFile, ClusterKey, ClusterState, cluster_label,
    find_clusters, snapshot_of_cluster,
};
use crate::folder::{self, SERVERS_DIR, TEAM_DIR, invalid_id, server_path};
use crate::inherit::{Field, InheritedServer, inherit};
use crate::invalid::{
    ConnectionProblem, InvalidConnection, InvalidProfile, ProfileText, Section, ServerProblem,
    TunnelProblem, VariableLabel, VariableProblem,
};
use crate::left::clearing;
use crate::model::PasswordRef;
use crate::model::{
    FolderFile, ForwardEntry, ForwardKind, Protocol, ServerFile, parse_folder, parse_server,
};
use crate::open_folders::is_read_only;
use crate::problem::FileProblem;
use crate::profile_before_connect::{self, ServerOf};
use crate::profiles::{self, ProfileError, ProfileFile, TUNNELS_DIR, find_profiles};
use crate::save::{self, SaveError};
use crate::server_figures::{FiguresState, FiguresTarget, load_server_figures};
use crate::team_snippets::{
    TEAM_SNIPPETS_DIR, TeamSnippetEntry, find_team_snippets, snapshot_of_team_snippet,
    team_snippet_label,
};
use crate::tools::{ToolsState, load_tools};
use crate::trust::{
    Snapshot, TrustError, TrustFile, TrustState, TrustedFolder, changes, known_hosts_changes,
    known_hosts_entries, load_trust, save_trust, snapshot_of, trusted_text,
};
use crate::types::{TypeRefusal, TypesLayer, load_types, resolve_type, safeguards_snapshot};
use crate::vars::{self, UserVariables, Variable, load_user_variables};
use crate::{
    Accepted, AgentAccess, AgentCluster, AgentServer, AgentsWriteError, AuthMethod, ConnectionId,
    ConnectionKey, FieldChange, FileOptions, FolderRoot, ItemPath, Knock, KnockProtocol,
    LocalShellSettings, NetworkOptions, PortKnock, RemoteProtocol, ResolveError,
    ResolvedConnection, ResolvedEndpoint, ResolvedHop, ResolvedLocal, ResolvedRoute,
    SavedPasswords, SecretOwner, SecretRef, SessionLog, SessionLogSettings, SessionOptions,
    TeamKnownHosts, TerminalOptions, secret_reference,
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
    /// Every network profile of every layer, sorted by layer and name.
    profiles: Vec<ProfileEntry>,
    /// What a server that says nothing of its network gets.
    network_defaults: NetworkOptions,
    /// The settings' `[session_log]`.
    session_log: SessionLogSettings,
    /// The person's `connection.x11_display`, for servers with X11 forwarding (SSH-72).
    x11_display: Option<String>,
    /// The settings' `terminal.type`, for a server whose files name none (SSH-149).
    terminal_type: Option<String>,
    /// Each open team folder's `connection-types.toml`.
    team_types: Vec<(FolderRoot, TypesLayer)>,
    /// `ssh/trusted-folders.toml`.
    trust: TrustState,
    /// Open team folders whose `.spelaion/` cannot be reached (a share that is down): their
    /// servers are listed from the last snapshot and used for nothing.
    unreachable: Vec<FolderRoot>,
    /// `ssh/agents.toml`: what agents may do on which server (SSH-60).
    agents: AgentsState,
    /// `ssh/server-figures.toml`: whose CPU, memory and disk are shown (ADR-041).
    server_figures: FiguresState,
    /// `ssh/tools.toml` and the app's own tools (ADR-018).
    tools: ToolsState,
    /// Every cluster entry of every layer, sorted by key (SSH-102).
    clusters: Vec<ClusterEntry>,
    /// The settings' `[local_shell]` (SSH-108).
    local_shell: LocalShellSettings,
    /// Every snippet file of every reachable team folder, sorted by key (ADR-031).
    team_snippets: Vec<TeamSnippetEntry>,
}

/// A network profile of `tunnels/`, read or not.
#[derive(Debug, Clone)]
struct ProfileEntry {
    layer: Option<FolderRoot>,
    name: String,
    file: PathBuf,
    state: Result<ProfileFile, FileProblem>,
}

/// A personal network profile, read or not: what the profile editor lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSummary {
    /// Its path under `tunnels/` without `.toml`: what a server's `tunnel` names.
    pub name: String,
    pub file: PathBuf,
    /// The profile, or why its file does not load.
    pub state: Result<ProfileFile, FileProblem>,
}

/// Why a personal network profile cannot be tested.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileResolveError {
    #[error("there is no network profile `{name}` in the personal folder")]
    NotFound { name: String },

    /// Per-person values this person has not given yet, all of them together.
    #[error("these values are missing: {}", names.join(", "))]
    MissingVariables { names: Vec<String> },

    /// The profile does not make a usable route; `problem` names the file.
    #[error("{problem}")]
    Invalid { problem: InvalidProfile },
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
    /// Its team folder cannot be reached: listed from the last snapshot, with its host as it
    /// was then.
    Unreachable {
        host: Option<String>,
    },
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
    /// Its team folder cannot be reached: listed as the last snapshot saw it, with its host
    /// then (`None` for a folder never trusted, which lists nothing).
    Unreachable {
        host: Option<String>,
    },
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

/// What a person has not given yet for a connection (TEAM-8): asked together, once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needs {
    /// `${user.<name>}` variables with no value, by name (without `user.`).
    pub variables: Vec<String>,
    /// Every named secret the connection uses; the core keeps those not in the keychain.
    pub secrets: Vec<NamedSecret>,
}

/// A secret named in a file (`keychain:<name>`), shared by every connection that names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedSecret {
    /// As the file names it.
    pub name: String,
    /// The keychain entry it reads: the name itself in a personal file, and
    /// `repo:<folder>//<name>` in a team folder's.
    pub entry: String,
}

/// Where an open team folder stands (ADR-014, TEAM-6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderTrust {
    /// It is not among the folders the configuration was loaded with.
    NotOpen,
    /// Open, and its `.spelaion/` cannot be reached (a share that is down): its servers are
    /// listed from the last snapshot, and nothing of it is used.
    Unreachable,
    /// Listed, and nothing of it is used until the person trusts it.
    Untrusted,
    /// Trusted; `review` holds every item that is not as it was then, each to be accepted
    /// before it is used (empty when nothing changed).
    Trusted { review: Vec<ItemReview> },
}

/// One item of a team folder that is not as it was when trusted, field by field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemReview {
    pub item: ReviewItem,
    /// Each named `<file>: <field>`, before and after as written. A new item has no before, a
    /// gone one no after.
    pub changes: Vec<FieldChange>,
}

/// What of a team folder is reviewed, each accepted on its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReviewItem {
    /// A server, by id.
    Server(ConnectionId),
    /// A `_folder.toml`, by its directory under `servers/` (`""` for `servers/` itself).
    FolderFile(String),
    /// A network profile of `tunnels/`, by name.
    Profile(String),
    /// A cluster entry of `clusters/`, by id (SSH-102).
    Cluster(String),
    /// A snippet of `snippets/`, by id (ADR-031).
    Snippet(String),
    /// The safeguards of `connection-types.toml`.
    ConnectionTypes,
    /// The reviewed `known_hosts`.
    KnownHosts,
}

impl ReviewItem {
    /// Its file, relative to `.spelaion/`, as a change names it.
    pub fn label(&self) -> String {
        match self {
            ReviewItem::Server(id) => format!("servers/{id}.toml"),
            ReviewItem::FolderFile(path) if path.is_empty() => "servers/_folder.toml".to_owned(),
            ReviewItem::FolderFile(path) => format!("servers/{path}/_folder.toml"),
            ReviewItem::Profile(name) => format!("tunnels/{name}.toml"),
            ReviewItem::Cluster(id) => cluster_label(id),
            ReviewItem::Snippet(id) => team_snippet_label(id),
            ReviewItem::ConnectionTypes => "connection-types.toml".to_owned(),
            ReviewItem::KnownHosts => "known_hosts".to_owned(),
        }
    }
}

impl Config {
    /// Loads the personal folder and the team folders the person has open, as their files are
    /// now: what an agent's call is checked against. A list of open folders that does not load
    /// opens none.
    pub fn load_now(personal: &Path) -> Config {
        Config::load(
            personal,
            &crate::open_team_folders(personal).unwrap_or_default(),
        )
    }

    /// Loads the personal folder (`personal`, usually [`folder::personal_folder`]) and the
    /// open team folders (each a repository's root, the directory that holds `.spelaion/`).
    pub fn load(personal: &Path, folders: &[FolderRoot]) -> Config {
        let mut config = Config {
            personal: personal.to_path_buf(),
            servers: Vec::new(),
            folders: Vec::new(),
            problems: Vec::new(),
            user: load_user_variables(personal),
            types: load_types(personal, FileOf::Person),
            profiles: Vec::new(),
            network_defaults: NetworkOptions::default(),
            session_log: SessionLogSettings::default(),
            x11_display: None,
            terminal_type: None,
            team_types: Vec::new(),
            trust: load_trust(personal),
            unreachable: Vec::new(),
            agents: load_agents(personal),
            server_figures: load_server_figures(personal),
            tools: load_tools(personal),
            clusters: Vec::new(),
            local_shell: LocalShellSettings::default(),
            team_snippets: Vec::new(),
        };
        config.load_layer(None, &personal.join(SERVERS_DIR));
        config.load_profiles(None, &personal.join(TUNNELS_DIR));
        config.load_clusters(None, &personal.join(CLUSTERS_DIR));
        for root in folders {
            let team = root.as_path().join(TEAM_DIR);
            if !team.is_dir() {
                config.list_unreachable(root);
                continue;
            }
            config.load_layer(Some(root.clone()), &team.join(SERVERS_DIR));
            config.load_profiles(Some(root.clone()), &team.join(TUNNELS_DIR));
            config.load_clusters(Some(root.clone()), &team.join(CLUSTERS_DIR));
            let (snippets, problems) = find_team_snippets(root, &team.join(TEAM_SNIPPETS_DIR));
            config.team_snippets.extend(snippets);
            config.problems.extend(problems);
            config
                .team_types
                .push((root.clone(), load_types(&team, FileOf::Team)));
        }
        config
            .profiles
            .sort_by(|a, b| (&a.layer, &a.name).cmp(&(&b.layer, &b.name)));
        config.servers.sort_by(|a, b| a.key.cmp(&b.key));
        config.clusters.sort_by(|a, b| a.key.cmp(&b.key));
        config.team_snippets.sort_by(|a, b| a.key.cmp(&b.key));
        config
            .folders
            .sort_by(|a, b| (&a.layer, &a.path).cmp(&(&b.layer, &b.path)));
        config
    }

    /// An open team folder that cannot be reached: its servers as its snapshot last saw them,
    /// never dropped from the tree, and used for nothing.
    fn list_unreachable(&mut self, root: &FolderRoot) {
        self.unreachable.push(root.clone());
        let servers = root.as_path().join(TEAM_DIR).join(SERVERS_DIR);
        let snapshots = self
            .trust
            .folder(root)
            .map(|trusted| trusted.servers.clone())
            .unwrap_or_default();
        for (id, snapshot) in snapshots {
            let id = ConnectionId::new(id);
            self.servers.push(Entry {
                file: crate::folder::server_path(&servers, &id),
                key: ConnectionKey {
                    folder: Some(root.clone()),
                    id,
                },
                state: EntryState::Unreachable {
                    host: snapshot
                        .get("host")
                        .map(|value| value.trim_matches('"').to_owned()),
                },
            });
        }
        let clusters = root.as_path().join(TEAM_DIR).join(CLUSTERS_DIR);
        let snapshots = self
            .trust
            .folder(root)
            .map(|trusted| trusted.clusters.clone())
            .unwrap_or_default();
        for id in snapshots.into_keys() {
            self.clusters.push(ClusterEntry {
                file: crate::folder::server_path(&clusters, &ConnectionId::new(id.clone())),
                key: ClusterKey::in_folder(root.clone(), id),
                state: ClusterState::Unreachable,
            });
        }
    }

    fn load_clusters(&mut self, layer: Option<FolderRoot>, clusters: &Path) {
        let (found, problems) = find_clusters(layer.as_ref(), clusters);
        self.problems.extend(problems);
        self.clusters.extend(found);
    }

    /// Every cluster entry, sorted by key.
    pub(crate) fn cluster_entries(&self) -> &[ClusterEntry] {
        &self.clusters
    }

    /// Every snippet file of every reachable team folder, sorted by key.
    pub(crate) fn team_snippet_entries(&self) -> &[TeamSnippetEntry] {
        &self.team_snippets
    }

    /// `ssh/agents.toml`, as loaded.
    pub(crate) fn agents_state(&self) -> &AgentsState {
        &self.agents
    }

    /// `ssh/trusted-folders.toml`, as loaded.
    pub(crate) fn trust_state(&self) -> &TrustState {
        &self.trust
    }

    /// The `[vars]` of the personal `user.toml`, as loaded.
    pub(crate) fn user_state(&self) -> &UserVariables {
        &self.user
    }

    /// This configuration with `servers` put in the personal folder as if their files were
    /// there (ADR-035's review): nothing is written. A server already there under one of those
    /// ids is replaced in the copy only.
    pub(crate) fn with_personal_servers(&self, servers: Vec<(ConnectionId, ServerFile)>) -> Config {
        let mut config = self.clone();
        let dir = self.personal.join(SERVERS_DIR);
        for (id, server) in servers {
            let key = ConnectionKey::personal(id);
            config.servers.retain(|entry| entry.key != key);
            config.servers.push(Entry {
                file: crate::folder::server_path(&dir, &key.id),
                key,
                state: EntryState::Loaded(Box::new(server)),
            });
        }
        config.servers.sort_by(|a, b| a.key.cmp(&b.key));
        config
    }

    /// Whether a personal server naming the network profile `name` finds one: the person's, or
    /// the only open team folder's with that name.
    pub(crate) fn profile_found(&self, name: &str) -> bool {
        self.find_profile(None, name).is_ok()
    }

    /// Whether there is a server of `key`, its file loaded or not.
    pub(crate) fn has_server(&self, key: &ConnectionKey) -> bool {
        self.entry(key)
            .is_some_and(|entry| !matches!(entry.state, EntryState::Unreachable { .. }))
    }

    /// Whether the open team folder `root` could not be reached when the files were loaded.
    pub fn is_unreachable(&self, root: &FolderRoot) -> bool {
        self.unreachable.contains(root)
    }

    fn load_profiles(&mut self, layer: Option<FolderRoot>, tunnels: &Path) {
        let (found, problems) = find_profiles(tunnels);
        self.problems.extend(problems);
        self.profiles
            .extend(found.into_iter().map(|profile| ProfileEntry {
                layer: layer.clone(),
                name: profile.name,
                file: profile.file,
                state: profile.state,
            }));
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
                    EntryState::Unreachable { host } => Listing::Unreachable { host: host.clone() },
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
            EntryState::Loaded(_) | EntryState::Unreachable { .. } => None,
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
        let profiles = self
            .profiles
            .iter()
            .filter_map(|entry| entry.state.as_ref().err().cloned());
        let team_types = self.team_types.iter().filter_map(|(_, layer)| match layer {
            TypesLayer::Broken(problem) => Some(problem.clone()),
            TypesLayer::Absent | TypesLayer::Loaded(_) => None,
        });
        let trust = match &self.trust {
            TrustState::Broken(problem) => Some(problem.clone()),
            TrustState::Loaded(_) => None,
        };
        let agents = match &self.agents {
            AgentsState::Broken(problem) => Some(problem.clone()),
            AgentsState::Loaded { .. } => None,
        };
        let tools = self.tools.problem().cloned();
        let clusters = self.clusters.iter().filter_map(|entry| match &entry.state {
            ClusterState::Broken(problem) => Some(problem.clone()),
            ClusterState::Loaded(_) | ClusterState::Unreachable => None,
        });
        servers
            .chain(folders)
            .chain(clusters)
            .chain(profiles)
            .chain(team_types)
            .chain(trust)
            .chain(agents)
            .chain(self.server_figures.problem().cloned())
            .chain(tools)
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
        let problem = match &entry.state {
            EntryState::Loaded(server) => match self.inherit(entry, server) {
                Ok(inherited) => return Ok(inherited),
                Err(problem) => problem,
            },
            EntryState::Broken(problem) => {
                InvalidConnection::DoesNotLoad(Box::new(problem.clone()))
            }
            EntryState::Unreachable { .. } => {
                return Err(ResolveError::Unreachable {
                    folder: key.folder.clone().unwrap_or_else(|| FolderRoot::new("")),
                });
            }
        };
        Err(ResolveError::Invalid {
            key: key.clone(),
            problem,
        })
    }

    /// What the server `key` would be with `server` as its file, or why that cannot be told: a
    /// folder file above it does not load, or there is no such server.
    pub(crate) fn inherited_if(
        &self,
        key: &ConnectionKey,
        server: &ServerFile,
    ) -> Result<InheritedServer, ResolveError> {
        let entry = self
            .entry(key)
            .ok_or_else(|| ResolveError::NotFound { key: key.clone() })?;
        self.inherit(entry, server)
            .map_err(|problem| ResolveError::Invalid {
                key: key.clone(),
                problem,
            })
    }

    /// The text of the server `key`'s file as it is now; `None` when it cannot be read.
    pub fn server_text(&self, key: &ConnectionKey) -> Option<String> {
        std::fs::read_to_string(&self.entry(key)?.file).ok()
    }

    /// The folder files above `entry`, from `servers/` down, applied to its file; or why one
    /// of them does not load.
    fn inherit(
        &self,
        entry: &Entry,
        server: &ServerFile,
    ) -> Result<InheritedServer, InvalidConnection> {
        let mut folders = Vec::new();
        for path in folders_above(&entry.key.id) {
            let Some(found) = self.folder(entry.key.folder.as_ref(), &path) else {
                continue;
            };
            match &found.state {
                FolderState::Loaded(folder) => folders.push((found.file.as_path(), &**folder)),
                FolderState::Broken(problem) => {
                    return Err(InvalidConnection::FolderDoesNotLoad(Box::new(
                        problem.clone(),
                    )));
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
            EntryState::Broken(_) | EntryState::Unreachable { .. } => None,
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
    /// The keepalive interval of a server whose files set none, in seconds: the person's
    /// `connection.keepalive_interval` in `ssh/settings.toml`. 0 sends none.
    #[must_use]
    pub fn with_keepalive_interval(mut self, seconds: u32) -> Config {
        self.network_defaults.keepalive_interval = (seconds > 0).then_some(seconds);
        self
    }

    /// The terminal type a session announces (`TERM`) when its server's files name none: the
    /// person's `terminal.type` in `ssh/settings.toml` (SSH-149). Blank keeps the built-in one.
    #[must_use]
    pub fn with_terminal_type(mut self, term_type: &str) -> Config {
        let term_type = term_type.trim();
        self.terminal_type = (!term_type.is_empty()).then(|| term_type.to_owned());
        self
    }

    /// The terminal type for a server whose files name none.
    pub(crate) fn default_terminal_type(&self) -> Option<&str> {
        self.terminal_type.as_deref()
    }

    /// A connection's log: on when its files say `log = true` (`said`), or say nothing and the
    /// settings log every session. Where it goes is the person's alone.
    pub(crate) fn session_log_for(&self, said: Option<bool>) -> Option<SessionLog> {
        said.unwrap_or(self.session_log.every_session)
            .then(|| SessionLog {
                directory: self.session_log.directory_in(&self.personal),
                file_name: self.session_log.file_name.clone(),
                format: self.session_log.format,
            })
    }

    /// The person's `[session_log]` in `ssh/settings.toml`: whether every session writes its
    /// log, and where and how the logs are written (TERM-8).
    #[must_use]
    pub fn with_session_log(mut self, settings: SessionLogSettings) -> Config {
        self.session_log = settings;
        self
    }

    /// The X display servers with `session.x11` forward to: the person's
    /// `connection.x11_display` in `ssh/settings.toml`. Empty, the app's `DISPLAY`.
    #[must_use]
    pub fn with_x11_display(mut self, display: &str) -> Config {
        let display = display.trim();
        self.x11_display = (!display.is_empty()).then(|| display.to_owned());
        self
    }

    /// The person's `[local_shell]` in `ssh/settings.toml` (SSH-108): what a local shell tab
    /// opens, and a saved local shell that names no program.
    pub fn with_local_shell(mut self, settings: LocalShellSettings) -> Config {
        self.local_shell = settings;
        self
    }

    /// Whether `key` is a shell of this computer (`protocol = "local"`, its own or a folder's)
    /// rather than a server. One whose files do not load is not.
    pub fn is_local_shell(&self, key: &ConnectionKey) -> bool {
        self.inherited(key)
            .is_ok_and(|inherited| inherited.server().protocol == Some(Protocol::Local))
    }

    /// The shell a local shell tab opens (WORK-8, SSH-108): the settings' `[local_shell]`, or
    /// this computer's own when it names no program.
    pub fn resolve_default_shell(&self) -> ResolvedLocal {
        let program = self.local_shell.program.trim();
        ResolvedLocal {
            key: None,
            name: String::new(),
            program: (!program.is_empty()).then(|| program.to_owned()),
            args: if program.is_empty() {
                Vec::new()
            } else {
                self.local_shell.args.clone()
            },
            environment: None,
            terminal: TerminalOptions {
                term_type: self
                    .default_terminal_type()
                    .map_or_else(|| TerminalOptions::default().term_type, str::to_owned),
                ..TerminalOptions::default()
            },
        }
    }

    /// One of the person's local shells in the tree, ready to open (WORK-8, SSH-108). Only the
    /// personal folder's: a team folder never names a program to run, so a team folder's is
    /// refused, whatever it says. It takes its name, environment type and `[terminal]` from
    /// its file and folders, and its program from its own file, else from the settings; what
    /// only a server has (a host, a route, files, forwards, a container…) its own file cannot
    /// say, and its folders' are not used.
    pub fn resolve_local(&self, key: &ConnectionKey) -> Result<ResolvedLocal, ResolveError> {
        let entry = self
            .entry(key)
            .ok_or_else(|| ResolveError::NotFound { key: key.clone() })?;
        let invalid = |problems: Vec<ConnectionProblem>| ResolveError::Invalid {
            key: key.clone(),
            problem: InvalidConnection::Problems {
                file: entry.file.clone(),
                problems,
            },
        };
        // Refused before anything of a team folder's file is read further, trusted or not.
        if key.folder.is_some() {
            return Err(invalid(vec![own_problem(
                Field::Protocol,
                ServerProblem::LocalInTeamFolder,
            )]));
        }
        let inherited = self.inherited(key)?;
        let EntryState::Loaded(own) = &entry.state else {
            return Err(ResolveError::NotFound { key: key.clone() });
        };
        let server = inherited.server();
        if server.protocol != Some(Protocol::Local) {
            return Err(invalid(vec![own_problem(
                Field::Protocol,
                ServerProblem::NotALocalShell,
            )]));
        }
        let mut problems = Problems {
            inherited: &inherited,
            list: Vec::new(),
        };
        local_shell_problems(own, &mut problems);
        let environment = match server.env.as_deref() {
            None => None,
            Some(label) => match resolve_type(label, &[], &self.types) {
                Ok(environment) => environment,
                Err(TypeRefusal::Unknown { id, .. }) => {
                    problems.push(Field::Env, ServerProblem::EnvNotAType { id });
                    None
                }
                Err(TypeRefusal::Broken(problem)) => {
                    problems.push(
                        Field::Env,
                        ServerProblem::EnvTypesDoNotLoad {
                            label: label.to_owned(),
                            problem: Box::new(problem),
                        },
                    );
                    None
                }
            },
        };
        let mut terminal = terminal_options(server, &mut problems);
        if !problems.list.is_empty() {
            return Err(invalid(problems.list));
        }
        let names_type = server
            .terminal
            .as_ref()
            .is_some_and(|terminal| terminal.term_type.is_some());
        if let (false, Some(term_type)) = (names_type, self.default_terminal_type()) {
            terminal.term_type = term_type.to_owned();
        }
        let shell = match own.program.as_deref().map(str::trim) {
            Some(program) => ResolvedLocal {
                program: Some(program.to_owned()),
                args: own.args.clone().unwrap_or_default(),
                ..self.resolve_default_shell()
            },
            None => self.resolve_default_shell(),
        };
        Ok(ResolvedLocal {
            key: Some(key.clone()),
            name: display_name(&key.id, server),
            environment,
            terminal,
            ..shell
        })
    }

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
            if self.is_unreachable(folder) {
                return Err(ResolveError::Unreachable {
                    folder: folder.clone(),
                });
            }
            let Some(trusted) = self.trust.folder(folder) else {
                return Err(ResolveError::Untrusted {
                    folder: folder.clone(),
                });
            };
            let changes = self.review(entry, folder, trusted);
            if !changes.is_empty() {
                return Err(ResolveError::NeedsReview {
                    key: key.clone(),
                    changes,
                });
            }
        }
        let inherited = self.inherited(key)?;
        // A shell of this computer is never a server: nothing that needs one (a session over
        // SSH, files, forwards, an agent's call) is given it.
        if inherited.server().protocol == Some(Protocol::Local) {
            return Err(ResolveError::LocalShell { key: key.clone() });
        }
        let invalid = |problem: InvalidConnection| ResolveError::Invalid {
            key: key.clone(),
            problem,
        };
        // Every variable first, the server's and its profile's, all the missing ones together,
        // before anything else is read: no secret reference is given out before the values are
        // complete.
        let mut replacer = Replacer {
            user: &self.user,
            environment,
            missing: Vec::new(),
            problems: Vec::new(),
        };
        let (replaced, incomplete) = replace_variables(&inherited, &mut replacer);
        // The route: the profile the server's `tunnel` names, once that name is known.
        let mut route = None;
        if let Some(name) = replaced.tunnel.as_deref().map(str::trim)
            && !name.is_empty()
            && !incomplete.contains(&Field::Tunnel)
        {
            match self.find_profile(key.folder.as_ref(), name) {
                Ok(found) => {
                    let server = ServerOf::from(key.folder.as_ref());
                    let (profile, before) = profile_before_connect::with_variables(
                        found.profile,
                        found.layer.as_ref(),
                        server,
                        &mut |field, text| replacer.replace(profile_label(name, field), None, text),
                    );
                    route = Some(
                        profiles::route_of(
                            &profile,
                            &found.base,
                            found.layer.as_ref(),
                            server,
                            &found.name,
                            before.as_ref(),
                        )
                        .map_err(|problems| {
                            problems
                                .into_iter()
                                .map(|problem| ServerProblem::Route {
                                    file: found.file.clone(),
                                    problem,
                                })
                                .collect()
                        }),
                    );
                }
                Err(problem) => route = Some(Err(vec![ServerProblem::Tunnel(problem)])),
            }
        }
        if !replacer.missing.is_empty() {
            return Err(ResolveError::MissingVariables {
                names: replacer.missing,
            });
        }
        if !replacer.problems.is_empty() {
            return Err(invalid(InvalidConnection::Variables {
                file: entry.file.clone(),
                problems: replacer.problems,
            }));
        }
        let teams: Vec<&TypesLayer> = key
            .folder
            .as_ref()
            .and_then(|folder| self.team_types(folder))
            .into_iter()
            .collect();
        let mut resolved = check_server(
            key,
            &inherited.with_server(replaced),
            &teams,
            &self.types,
            route,
            self.network_defaults,
        )
        .map_err(|problems| {
            invalid(InvalidConnection::Problems {
                file: entry.file.clone(),
                problems,
            })
        })?;
        // A team server checks keys against its own folder's file, a personal one against every
        // open folder's (SpelaionDB's ADR-022 and ADR-075).
        resolved.team_known_hosts = match &key.folder {
            Some(folder) => self.trusted_known_hosts(folder).into_iter().collect(),
            None => self.every_trusted_known_hosts(),
        };
        resolved.agent_access = self.agents.access(&AgentTarget::Server(key.clone()));
        // The settings' terminal type, for a server whose files name none.
        let names_type = inherited
            .server()
            .terminal
            .as_ref()
            .is_some_and(|terminal| terminal.term_type.is_some());
        if let (false, Some(term_type)) = (names_type, self.default_terminal_type()) {
            resolved.terminal.term_type = term_type.to_owned();
        }
        resolved.log = self.session_log_for(
            inherited
                .server()
                .session
                .as_ref()
                .and_then(|session| session.log),
        );
        // The person's display, never a file's: a server's file only turns forwarding on.
        if resolved.session.x11 {
            resolved.session.x11_display.clone_from(&self.x11_display);
        }
        // Only one of the person's own tools runs before connecting: never one the app brings.
        if let Some(before) = &mut resolved.before_connect {
            before.definition = self
                .tools
                .find(&before.name)
                .filter(|definition| !definition.built_in);
        }
        // A server names tools; what each starts is the person's own definition or the app's.
        for tool in &mut resolved.tools {
            tool.definition = self.tools.find(&tool.name);
            if tool.port.is_none() {
                tool.port = crate::tools::default_port(tool.definition.as_ref(), tool.scheme);
            }
        }
        Ok(resolved)
    }

    /// Every tool there is (ADR-018): the person's, then the app's they do not redefine.
    pub fn tools(&self) -> Vec<crate::ToolDefinition> {
        self.tools.all()
    }

    /// Every open, trusted folder's `known_hosts`, as a personal server checks keys against.
    pub(crate) fn every_trusted_known_hosts(&self) -> Vec<TeamKnownHosts> {
        self.team_types
            .iter()
            .filter_map(|(root, _)| self.trusted_known_hosts(root))
            .collect()
    }

    /// What a server that says nothing of its network gets.
    pub(crate) fn network_defaults(&self) -> NetworkOptions {
        self.network_defaults
    }

    /// The network profile `name`, for a server of `layer` (ADR-017): a team's server looks in
    /// its own folder's `tunnels/`, then the personal one; a personal server in the personal
    /// one, else in the one open team folder that has it. Several is a refusal, never one
    /// picked; and a team folder's profile is not used before the folder is trusted (SSH-39).
    fn find_profile(
        &self,
        layer: Option<&FolderRoot>,
        name: &str,
    ) -> Result<FoundRoute<'_>, TunnelProblem> {
        let entry = |layer: Option<&FolderRoot>| {
            self.profiles
                .iter()
                .find(|entry| entry.layer.as_ref() == layer && entry.name == name)
        };
        let found = match layer {
            Some(folder) => entry(Some(folder)).or_else(|| entry(None)),
            None => match entry(None) {
                Some(found) => Some(found),
                None => {
                    let teams: Vec<&ProfileEntry> = self
                        .profiles
                        .iter()
                        .filter(|entry| entry.layer.is_some() && entry.name == name)
                        .collect();
                    match teams.as_slice() {
                        [] => None,
                        [only] => Some(*only),
                        several => {
                            return Err(TunnelProblem::Several {
                                name: name.to_owned(),
                                folders: several
                                    .iter()
                                    .filter_map(|entry| entry.layer.clone())
                                    .collect(),
                            });
                        }
                    }
                }
            },
        };
        let Some(found) = found else {
            return Err(TunnelProblem::NotFound {
                name: name.to_owned(),
                folder: self.personal.join(TUNNELS_DIR),
            });
        };
        if let Some(folder) = &found.layer {
            // Nothing of a team folder is used before it is trusted, nor once it changed.
            let Some(trusted) = self.trust.folder(folder) else {
                return Err(TunnelProblem::Untrusted {
                    name: name.to_owned(),
                    folder: folder.clone(),
                });
            };
            let now = found.state.as_ref().ok().map(snapshot_of_profile);
            if now.is_some() && trusted.profiles.get(name) != now.as_ref() {
                return Err(TunnelProblem::Changed {
                    name: name.to_owned(),
                    folder: folder.clone(),
                });
            }
        }
        let base = match &found.layer {
            Some(folder) => folder.as_path().to_path_buf(),
            None => self.personal.clone(),
        };
        match &found.state {
            Ok(profile) => Ok(FoundRoute {
                profile,
                file: found.file.clone(),
                base,
                layer: found.layer.clone(),
                name: found.name.clone(),
            }),
            Err(problem) => Err(TunnelProblem::DoesNotLoad(Box::new(problem.clone()))),
        }
    }

    pub(crate) fn team_types(&self, folder: &FolderRoot) -> Option<&TypesLayer> {
        self.team_types
            .iter()
            .find(|(root, _)| root == folder)
            .map(|(_, layer)| layer)
    }

    /// The profile a team server's `tunnel` names, as written (with its folders' defaults),
    /// when it is in the server's own folder; `None` when it names none there or is not known
    /// before its variables are replaced.
    fn own_profile_name(&self, entry: &Entry) -> Option<String> {
        let inherited = self.inherited(&entry.key).ok()?;
        let name = inherited.server().tunnel.as_deref()?.trim().to_owned();
        (!name.is_empty() && !name.contains('$')).then_some(name)
    }

    /// What of a team server's items differs from the folder's snapshots: the server, every
    /// `_folder.toml` above it, its network profile in the folder, and the environment types.
    fn review(
        &self,
        entry: &Entry,
        folder: &FolderRoot,
        trusted: &TrustedFolder,
    ) -> Vec<FieldChange> {
        let mut found = Vec::new();
        let id = entry.key.id.as_str();
        if let EntryState::Loaded(server) = &entry.state {
            found.extend(changes(
                &format!("servers/{id}.toml"),
                trusted.servers.get(id),
                Some(&snapshot_of_server(server)),
            ));
        }
        for path in folders_above(&entry.key.id) {
            let now = self
                .folder(Some(folder), &path)
                .and_then(|found| match &found.state {
                    FolderState::Loaded(file) => Some(snapshot_of_folder(file)),
                    FolderState::Broken(_) => None,
                });
            let label = if path.is_empty() {
                "servers/_folder.toml".to_owned()
            } else {
                format!("servers/{path}/_folder.toml")
            };
            found.extend(changes(
                &label,
                trusted.folder_files.get(&path),
                now.as_ref(),
            ));
        }
        if let Some(name) = self.own_profile_name(entry) {
            let now = self
                .profiles
                .iter()
                .find(|profile| profile.layer.as_ref() == Some(folder) && profile.name == name)
                .and_then(|profile| profile.state.as_ref().ok())
                .map(snapshot_of_profile);
            found.extend(changes(
                &format!("tunnels/{name}.toml"),
                trusted.profiles.get(&name),
                now.as_ref(),
            ));
        }
        let types_now = self.team_types(folder).and_then(safeguards_snapshot);
        found.extend(changes(
            "connection-types.toml",
            trusted.connection_types.as_ref(),
            types_now.as_ref(),
        ));
        found.extend(known_hosts_changes(
            trusted.known_hosts.as_deref(),
            team_known_hosts_entries(folder).as_deref(),
        ));
        found
    }

    /// The trust file as it is on disk now (not as loaded), refusing one that does not load.
    fn trust_on_disk(&self) -> Result<TrustFile, TrustError> {
        match load_trust(&self.personal) {
            TrustState::Loaded(trust) => Ok(trust),
            TrustState::Broken(problem) => Err(TrustError::Refused(problem)),
        }
    }

    /// Trusts the open team folder `root` as it is now: records a snapshot of every server,
    /// `_folder.toml` and network profile that loads, of `known_hosts` entry by entry and of
    /// the environment types' safeguards, replacing what was recorded before. A file that does
    /// not load is not recorded: once it loads, it is new, and reviewed. Every server and cluster
    /// with no snapshot yet is new here, and starts with nothing left at its path (ADR-040): when
    /// agent access left there cannot be removed, nothing is trusted. Load the configuration
    /// again to use it.
    pub fn trust_folder(
        &self,
        root: &FolderRoot,
        passwords: &mut dyn SavedPasswords,
    ) -> Result<Accepted, TrustError> {
        let _changing = changing_access();
        if !self.team_types.iter().any(|(open, _)| open == root) {
            return Err(TrustError::NotOpen(root.clone()));
        }
        let mut trust = self.trust_on_disk()?;
        let mut folder = TrustedFolder {
            root: root.as_path().display().to_string(),
            ..TrustedFolder::default()
        };
        for entry in self
            .servers
            .iter()
            .filter(|e| e.key.folder.as_ref() == Some(root))
        {
            if let EntryState::Loaded(server) = &entry.state {
                folder
                    .servers
                    .insert(entry.key.id.to_string(), snapshot_of_server(server));
            }
        }
        for entry in self
            .folders
            .iter()
            .filter(|e| e.layer.as_ref() == Some(root))
        {
            if let FolderState::Loaded(file) = &entry.state {
                folder
                    .folder_files
                    .insert(entry.path.clone(), snapshot_of_folder(file));
            }
        }
        for entry in self
            .profiles
            .iter()
            .filter(|e| e.layer.as_ref() == Some(root))
        {
            if let Ok(profile) = &entry.state {
                folder
                    .profiles
                    .insert(entry.name.clone(), snapshot_of_profile(profile));
            }
        }
        folder.clusters = self.cluster_snapshots(root);
        folder.snippets = self.team_snippet_snapshots(root);
        folder.connection_types = self.team_types(root).and_then(safeguards_snapshot);
        folder.known_hosts = team_known_hosts_entries(root);
        let before = trust
            .folders
            .iter()
            .position(|trusted| trusted.root == folder.root)
            .map(|index| trust.folders.remove(index))
            .unwrap_or_default();
        trust.folders.retain(|trusted| trusted.root != folder.root);
        let new = new_in(root, &before, &folder);
        trust.folders.push(folder);
        self.accept_new(&new, passwords, &trust)
    }

    /// Records `trust`, in which the servers and clusters `new` are accepted for the first time:
    /// their paths are cleared first. The caller holds [`changing_access`].
    fn accept_new(
        &self,
        new: &[ItemPath],
        passwords: &mut dyn SavedPasswords,
        trust: &TrustFile,
    ) -> Result<Accepted, TrustError> {
        let (file, cleared) = clearing(
            &self.personal,
            new,
            passwords,
            || save_trust(&self.personal, trust),
            || false,
        )?;
        Ok(Accepted { file, cleared })
    }

    /// Accepts the change a team server's review showed: records the new snapshots of the
    /// server, every `_folder.toml` above it, its profile in the folder, the environment
    /// types and the folder's `known_hosts`, and nothing else. One that is new starts with
    /// nothing left at its path, as in [`accept_items`](Self::accept_items). Load the
    /// configuration again to use it.
    pub fn accept_review(
        &self,
        key: &ConnectionKey,
        passwords: &mut dyn SavedPasswords,
    ) -> Result<Accepted, TrustError> {
        let _changing = changing_access();
        let Some(root) = &key.folder else {
            return Err(TrustError::NotTrusted(FolderRoot::new("")));
        };
        let entry = self
            .entry(key)
            .ok_or_else(|| TrustError::NotOpen(root.clone()))?;
        let mut trust = self.trust_on_disk()?;
        let Some(folder) = trust
            .folders
            .iter_mut()
            .find(|trusted| trusted.root == root.as_path().display().to_string())
        else {
            return Err(TrustError::NotTrusted(root.clone()));
        };
        let before = folder.clone();
        let id = key.id.to_string();
        match &entry.state {
            EntryState::Loaded(server) => {
                folder.servers.insert(id, snapshot_of_server(server));
            }
            EntryState::Broken(_) => {
                folder.servers.remove(&id);
            }
            EntryState::Unreachable { .. } => return Err(TrustError::NotOpen(root.clone())),
        }
        for path in folders_above(&key.id) {
            match self.folder(Some(root), &path).map(|found| &found.state) {
                Some(FolderState::Loaded(file)) => {
                    folder.folder_files.insert(path, snapshot_of_folder(file));
                }
                Some(FolderState::Broken(_)) | None => {
                    folder.folder_files.remove(&path);
                }
            }
        }
        if let Some(name) = self.own_profile_name(entry) {
            let now = self
                .profiles
                .iter()
                .find(|profile| profile.layer.as_ref() == Some(root) && profile.name == name)
                .and_then(|profile| profile.state.as_ref().ok())
                .map(snapshot_of_profile);
            match now {
                Some(snapshot) => {
                    folder.profiles.insert(name, snapshot);
                }
                None => {
                    folder.profiles.remove(&name);
                }
            }
        }
        folder.connection_types = self.team_types(root).and_then(safeguards_snapshot);
        folder.known_hosts = team_known_hosts_entries(root);
        let new = new_in(root, &before, folder);
        self.accept_new(&new, passwords, &trust)
    }

    /// Where the open team folder `root` stands (TEAM-6): not open, not trusted, or trusted
    /// with every item that is not as it was then. Nothing is resolved to find it out.
    pub fn folder_trust(&self, root: &FolderRoot) -> FolderTrust {
        if self.is_unreachable(root) {
            return FolderTrust::Unreachable;
        }
        if !self.team_types.iter().any(|(open, _)| open == root) {
            return FolderTrust::NotOpen;
        }
        match self.trust.folder(root) {
            None => FolderTrust::Untrusted,
            Some(trusted) => FolderTrust::Trusted {
                review: self.folder_review(root, trusted),
            },
        }
    }

    /// Every item of the folder that differs from its snapshot, as a server's own review would
    /// show it: a server that loads, a `_folder.toml` (one that does not load is gone), a
    /// network profile (likewise), the environment types' safeguards and `known_hosts`.
    fn folder_review(&self, root: &FolderRoot, trusted: &TrustedFolder) -> Vec<ItemReview> {
        self.folder_review_snapshot(root, trusted).0
    }

    /// Returns both the review and the exact `known_hosts` read used to build it. Acceptance
    /// persists this snapshot instead of rereading a repository controlled file later.
    fn folder_review_snapshot(
        &self,
        root: &FolderRoot,
        trusted: &TrustedFolder,
    ) -> (Vec<ItemReview>, Option<Vec<String>>) {
        let mut review = Vec::new();
        let known_hosts_now = team_known_hosts_entries(root);
        let mut ids: Vec<String> = trusted.servers.keys().cloned().collect();
        let mut loaded = BTreeMap::new();
        for entry in self
            .servers
            .iter()
            .filter(|e| e.key.folder.as_ref() == Some(root))
        {
            if let EntryState::Loaded(server) = &entry.state {
                ids.push(entry.key.id.to_string());
                loaded.insert(entry.key.id.to_string(), snapshot_of_server(server));
            } else {
                // A file that does not load is shown with its problem, not reviewed: nothing
                // of it is used until it loads, and then it is compared.
                ids.retain(|id| *id != entry.key.id.as_str());
            }
        }
        ids.sort();
        ids.dedup();
        for id in ids {
            let item = ReviewItem::Server(ConnectionId::new(id.clone()));
            let found = changes(&item.label(), trusted.servers.get(&id), loaded.get(&id));
            push_review(&mut review, item, found);
        }
        let mut paths: Vec<String> = trusted.folder_files.keys().cloned().collect();
        let mut folder_now = BTreeMap::new();
        for entry in self
            .folders
            .iter()
            .filter(|e| e.layer.as_ref() == Some(root))
        {
            paths.push(entry.path.clone());
            if let FolderState::Loaded(file) = &entry.state {
                folder_now.insert(entry.path.clone(), snapshot_of_folder(file));
            }
        }
        paths.sort();
        paths.dedup();
        for path in paths {
            let item = ReviewItem::FolderFile(path.clone());
            let found = changes(
                &item.label(),
                trusted.folder_files.get(&path),
                folder_now.get(&path),
            );
            push_review(&mut review, item, found);
        }
        let mut names: Vec<String> = trusted.profiles.keys().cloned().collect();
        let mut profile_now = BTreeMap::new();
        for entry in self
            .profiles
            .iter()
            .filter(|e| e.layer.as_ref() == Some(root))
        {
            names.push(entry.name.clone());
            if let Ok(profile) = &entry.state {
                profile_now.insert(entry.name.clone(), snapshot_of_profile(profile));
            }
        }
        names.sort();
        names.dedup();
        for name in names {
            let item = ReviewItem::Profile(name.clone());
            let found = changes(
                &item.label(),
                trusted.profiles.get(&name),
                profile_now.get(&name),
            );
            push_review(&mut review, item, found);
        }
        let mut ids: Vec<String> = trusted.clusters.keys().cloned().collect();
        let cluster_now = self.cluster_snapshots(root);
        ids.extend(cluster_now.keys().cloned());
        // A file that does not load is shown with its problem, not reviewed (as a server).
        let broken = self.broken_cluster_ids(root);
        ids.retain(|id| !broken.contains(id));
        ids.sort();
        ids.dedup();
        for id in ids {
            let item = ReviewItem::Cluster(id.clone());
            let found = changes(
                &item.label(),
                trusted.clusters.get(&id),
                cluster_now.get(&id),
            );
            push_review(&mut review, item, found);
        }
        let mut ids: Vec<String> = trusted.snippets.keys().cloned().collect();
        let snippet_now = self.team_snippet_snapshots(root);
        ids.extend(snippet_now.keys().cloned());
        // A file that does not load is shown with its problem, not reviewed (as a server).
        let broken = self.broken_team_snippet_ids(root);
        ids.retain(|id| !broken.contains(id));
        ids.sort();
        ids.dedup();
        for id in ids {
            let item = ReviewItem::Snippet(id.clone());
            let found = changes(
                &item.label(),
                trusted.snippets.get(&id),
                snippet_now.get(&id),
            );
            push_review(&mut review, item, found);
        }
        let types_now = self.team_types(root).and_then(safeguards_snapshot);
        let item = ReviewItem::ConnectionTypes;
        let found = changes(
            &item.label(),
            trusted.connection_types.as_ref(),
            types_now.as_ref(),
        );
        push_review(&mut review, item, found);
        let item = ReviewItem::KnownHosts;
        let found = known_hosts_changes(trusted.known_hosts.as_deref(), known_hosts_now.as_deref());
        push_review(&mut review, item, found);
        (review, known_hosts_now)
    }

    /// Accepts the items the person was shown, each exactly as shown: records each one's new
    /// snapshot, and nothing else. If an item is no longer as it was shown (it changed again,
    /// or its change was accepted already), nothing at all is recorded: the person reviews it
    /// again. A server or cluster that is new in the review starts with nothing left at its path
    /// (ADR-040): when agent access left there cannot be removed, nothing is accepted. One that
    /// changed keeps its own. Load the configuration again to use what was accepted.
    pub fn accept_items(
        &self,
        root: &FolderRoot,
        shown: &[ItemReview],
        passwords: &mut dyn SavedPasswords,
    ) -> Result<Accepted, TrustError> {
        let _changing = changing_access();
        if !self.team_types.iter().any(|(open, _)| open == root) {
            return Err(TrustError::NotOpen(root.clone()));
        }
        let mut trust = self.trust_on_disk()?;
        let Some(folder) = trust
            .folders
            .iter_mut()
            .find(|trusted| trusted.root == root.as_path().display().to_string())
        else {
            return Err(TrustError::NotTrusted(root.clone()));
        };
        // Compared with the trust file on disk, not the one loaded: what another window
        // accepted meanwhile is not accepted twice.
        let (current, known_hosts_now) = self.folder_review_snapshot(root, folder);
        for item in shown {
            if !current.contains(item) {
                return Err(TrustError::ChangedSinceShown {
                    item: item.item.label(),
                });
            }
        }
        let before = folder.clone();
        for item in shown {
            match &item.item {
                ReviewItem::Server(id) => {
                    let now = self
                        .entry(&ConnectionKey {
                            folder: Some(root.clone()),
                            id: id.clone(),
                        })
                        .and_then(|entry| match &entry.state {
                            EntryState::Loaded(server) => Some(snapshot_of_server(server)),
                            EntryState::Broken(_) | EntryState::Unreachable { .. } => None,
                        });
                    set_snapshot(&mut folder.servers, id.to_string(), now);
                }
                ReviewItem::FolderFile(path) => {
                    let now = self
                        .folder(Some(root), path)
                        .and_then(|found| match &found.state {
                            FolderState::Loaded(file) => Some(snapshot_of_folder(file)),
                            FolderState::Broken(_) => None,
                        });
                    set_snapshot(&mut folder.folder_files, path.clone(), now);
                }
                ReviewItem::Profile(name) => {
                    let now = self
                        .profiles
                        .iter()
                        .find(|p| p.layer.as_ref() == Some(root) && p.name == *name)
                        .and_then(|p| p.state.as_ref().ok())
                        .map(snapshot_of_profile);
                    set_snapshot(&mut folder.profiles, name.clone(), now);
                }
                ReviewItem::Cluster(id) => {
                    let now = self
                        .cluster_entries()
                        .iter()
                        .find(|entry| {
                            entry.key.folder.as_ref() == Some(root) && entry.key.id == *id
                        })
                        .and_then(|entry| match &entry.state {
                            ClusterState::Loaded(cluster) => Some(snapshot_of_cluster(cluster)),
                            ClusterState::Broken(_) | ClusterState::Unreachable => None,
                        });
                    set_snapshot(&mut folder.clusters, id.clone(), now);
                }
                ReviewItem::Snippet(id) => {
                    let now = self
                        .team_snippet_entries()
                        .iter()
                        .find(|entry| entry.key.folder == *root && entry.key.id == *id)
                        .and_then(|entry| entry.state.as_ref().ok())
                        .map(snapshot_of_team_snippet);
                    set_snapshot(&mut folder.snippets, id.clone(), now);
                }
                ReviewItem::ConnectionTypes => {
                    folder.connection_types = self.team_types(root).and_then(safeguards_snapshot);
                }
                ReviewItem::KnownHosts => {
                    // This is the exact read revalidated against the displayed review.
                    record_accepted_known_hosts(folder, known_hosts_now.clone());
                }
            }
        }
        let new = new_in(root, &before, folder);
        self.accept_new(&new, passwords, &trust)
    }

    /// What this person has not given yet for a connection (TEAM-8, ADR-014): the
    /// `${user.*}` variables it and its route name that have no value, and every named secret
    /// (`keychain:<name>`) its password and its route's name, each with the entry it reads.
    /// Which named secrets are already in the keychain is the core's to find out: nothing is
    /// read here.
    ///
    /// The same gate as [`resolve_with`](Self::resolve_with): a team folder's connection that
    /// is not trusted, or changed, is refused before anything is looked at. A route whose name
    /// is a missing variable is not known yet, so its named secrets come once it is.
    pub fn needs_with(
        &self,
        key: &ConnectionKey,
        environment: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Needs, ResolveError> {
        let variables = match self.resolve_with(key, environment) {
            Ok(_) => Vec::new(),
            Err(ResolveError::MissingVariables { names }) => names
                .iter()
                .map(|name| name.strip_prefix("user.").unwrap_or(name).to_owned())
                .collect(),
            // A local shell needs no value nor secret: it names none.
            Err(ResolveError::LocalShell { .. }) => return Ok(Needs::default()),
            Err(
                error @ (ResolveError::NotFound { .. }
                | ResolveError::Untrusted { .. }
                | ResolveError::NeedsReview { .. }
                | ResolveError::Unreachable { .. }
                | ResolveError::Invalid { .. }),
            ) => return Err(error),
        };
        let mut secrets = Vec::new();
        self.named_secrets_of(key, &mut secrets);
        Ok(Needs { variables, secrets })
    }

    /// [`needs_with`](Self::needs_with) with the app's own environment.
    pub fn needs(&self, key: &ConnectionKey) -> Result<Needs, ResolveError> {
        self.needs_with(key, &|name| std::env::var(name).ok())
    }

    /// The named secrets a server's password (with its folders' defaults) and its route name.
    fn named_secrets_of(&self, key: &ConnectionKey, into: &mut Vec<NamedSecret>) {
        let Ok(inherited) = self.inherited(key) else {
            return;
        };
        let server = inherited.server();
        if let Some(reference) = &server.password {
            push_named(into, &reference.secret, &SecretOwner::Server(key.clone()));
        }
        let Some(name) = server
            .tunnel
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty() && !name.contains('$'))
        else {
            return;
        };
        let Ok(found) = self.find_profile(key.folder.as_ref(), name) else {
            return;
        };
        let way = found.profile.way_as_written();
        if let Some(reference) = way.proxy.as_ref().and_then(|p| p.password.as_ref()) {
            let owner = SecretOwner::ProfileProxy {
                layer: found.layer.clone(),
                profile: found.name.clone(),
            };
            push_named(into, &reference.secret, &owner);
        }
        for (hop, entry) in way.hops.iter().enumerate() {
            if let Some(reference) = &entry.password {
                let owner = SecretOwner::ProfileHop {
                    layer: found.layer.clone(),
                    profile: found.name.clone(),
                    hop,
                };
                push_named(into, &reference.secret, &owner);
            }
        }
    }

    /// Every named secret the connections this person can use name: the personal ones, and
    /// those of each open team folder that is trusted and unchanged (a folder's names are not
    /// looked at before). Sorted by entry, each once.
    pub fn named_secrets(&self) -> Vec<NamedSecret> {
        let mut found = Vec::new();
        for entry in &self.servers {
            let usable = match &entry.key.folder {
                None => true,
                Some(root) => matches!(
                    self.folder_trust(root),
                    FolderTrust::Trusted { review } if review.is_empty()
                ),
            };
            if usable {
                self.named_secrets_of(&entry.key, &mut found);
            }
        }
        found.sort_by(|a, b| a.entry.cmp(&b.entry));
        found.dedup_by(|a, b| a.entry == b.entry);
        found
    }

    /// What agents may do on `key` (ADR-011): from the person's `ssh/agents.toml` only, off for
    /// a server that is not there and for every server while that file does not load. Nothing
    /// is resolved to answer. Off for a local shell, whatever the file says (SSH-108).
    pub fn agent_access(&self, key: &ConnectionKey) -> AgentAccess {
        if self.entry(key).is_none() || self.is_local_shell(key) {
            return AgentAccess::default();
        }
        self.agents.access(&AgentTarget::Server(key.clone()))
    }

    /// What agents may do in the containers of `key`'s host (CONT-12): from the person's
    /// `ssh/agents.toml` only, apart from what they may do on the server itself. Off for a
    /// server that is not there, a local shell, and while that file does not load.
    pub fn agent_container_access(&self, key: &ConnectionKey) -> AgentAccess {
        if self.entry(key).is_none() || self.is_local_shell(key) {
            return AgentAccess::default();
        }
        self.agents.access(&AgentTarget::Containers(key.clone()))
    }

    /// What agents may do in the pods of the cluster entry `key` (CONT-12): from the person's
    /// `ssh/agents.toml` only. Off for an entry that is not there, and while that file does not
    /// load.
    pub fn agent_cluster_access(&self, key: &ClusterKey) -> AgentAccess {
        if self.cluster_entry(key).is_none() {
            return AgentAccess::default();
        }
        self.agents.access(&AgentTarget::Cluster(key.clone()))
    }

    /// The hosts whose containers agents can see, sorted by key: every server the person's
    /// file turns at least one capability on for, for its containers.
    pub fn agent_container_hosts(&self) -> Vec<(ConnectionKey, AgentAccess)> {
        self.servers
            .iter()
            .map(|entry| (entry.key.clone(), self.agent_container_access(&entry.key)))
            .filter(|(_, access)| access.any())
            .collect()
    }

    /// The cluster entries whose pods agents can see, sorted by key.
    pub fn agent_cluster_list(&self) -> Vec<(ClusterKey, AgentAccess)> {
        self.cluster_entries()
            .iter()
            .map(|entry| (entry.key.clone(), self.agent_cluster_access(&entry.key)))
            .filter(|(_, access)| access.any())
            .collect()
    }

    /// Every cluster entry, with what agents may do in its pods and whether turning it on must
    /// be asked twice (MCP-8). An entry whose environment type cannot be told now (it does not
    /// resolve) counts as guarded.
    pub fn agent_clusters(&self) -> Vec<AgentCluster> {
        self.cluster_entries()
            .iter()
            .map(|entry| {
                let (guarded, environment) = match self.resolve_cluster(&entry.key) {
                    Ok(resolved) => match resolved.environment {
                        Some(environment) => (environment.guarded, Some(environment.name)),
                        None => (false, None),
                    },
                    Err(_) => (true, None),
                };
                AgentCluster {
                    key: entry.key.clone(),
                    access: self.agents.access(&AgentTarget::Cluster(entry.key.clone())),
                    guarded,
                    environment,
                }
            })
            .collect()
    }

    /// The connections agents can see: every server there is that the person's file turns at
    /// least one capability on for, sorted by key. The rest are invisible to agents.
    pub fn agent_connections(&self) -> Vec<(ConnectionKey, AgentAccess)> {
        self.servers
            .iter()
            // A local shell is never an agent's (SSH-108), whatever `agents.toml` says of it.
            .filter(|entry| !self.is_local_shell(&entry.key))
            .map(|entry| {
                let access = self.agents.access(&AgentTarget::Server(entry.key.clone()));
                (entry.key.clone(), access)
            })
            .filter(|(_, access)| access.any())
            .collect()
    }

    /// Every server, with what agents may do on it and whether turning it on must be asked
    /// twice (MCP-8): what the agents page lists. A server whose environment type cannot be
    /// told now (it does not resolve) counts as guarded.
    pub fn agent_servers(&self) -> Vec<AgentServer> {
        self.servers
            .iter()
            .filter(|entry| !self.is_local_shell(&entry.key))
            .map(|entry| {
                let (guarded, environment) = match self.resolve(&entry.key) {
                    Ok(resolved) => (
                        resolved.guarded(),
                        resolved.environment.map(|environment| environment.name),
                    ),
                    Err(_) => (true, None),
                };
                AgentServer {
                    key: entry.key.clone(),
                    access: self.agents.access(&AgentTarget::Server(entry.key.clone())),
                    containers: self
                        .agents
                        .access(&AgentTarget::Containers(entry.key.clone())),
                    guarded,
                    environment,
                }
            })
            .collect()
    }

    /// Whether agents may propose new connections (ADR-035): `propose_connections` in the
    /// person's own `ssh/agents.toml`, which must load. Never from a team folder: its
    /// `agents.toml` is not read.
    pub fn agents_may_propose(&self) -> bool {
        self.agents.may_propose()
    }

    /// What the person's own `ssh/agents.toml` says of every agent, wherever it calls (ADR-039):
    /// read-only, asking before every write, how long a call waits and its notification. Never
    /// from a team folder.
    pub fn agent_rules(&self) -> AgentRules {
        self.agents.rules()
    }

    /// Whether the sessions of `target`, or of the servers in it with no nearer entry, show their
    /// server's CPU, memory and disk (ADR-041): from the person's `ssh/server-figures.toml` only,
    /// off while it does not load. Never a quick connection's.
    pub fn shows_server_figures(&self, target: &FiguresTarget) -> bool {
        self.server_figures.on(target)
    }

    /// Why the person's `ssh/server-figures.toml` does not load, when it does not: then nothing
    /// is shown for any server.
    pub fn server_figures_problem(&self) -> Option<&FileProblem> {
        self.server_figures.problem()
    }

    /// Why the person's `ssh/agents.toml` does not load, when it does not: then no agent gets
    /// anything, and it is not written until fixed.
    pub fn agents_problem(&self) -> Option<&FileProblem> {
        match &self.agents {
            AgentsState::Loaded { .. } => None,
            AgentsState::Broken(problem) => Some(problem),
        }
    }

    /// The team folder's reviewed `known_hosts`, for the transport to check before the
    /// person's own (ADR-014): only from a trusted folder, and only the entries the person
    /// trusted; one that is new or changed since waits for review. `None` when the folder is
    /// not trusted or has no file.
    pub fn trusted_known_hosts(&self, root: &FolderRoot) -> Option<TeamKnownHosts> {
        let trusted = self.trust.folder(root)?;
        let file = team_known_hosts_file(root);
        let text = std::fs::read_to_string(&file).ok()?;
        let entries = trusted.known_hosts.as_deref().unwrap_or_default();
        Some(TeamKnownHosts {
            text: trusted_text(&text, entries),
            file,
        })
    }

    /// The personal folder's network profiles, sorted by name, each read or with why it does
    /// not load: what the profile editor lists. Team folders' profiles are not edited here.
    pub fn personal_profiles(&self) -> Vec<ProfileSummary> {
        self.profiles
            .iter()
            .filter(|entry| entry.layer.is_none())
            .map(|entry| ProfileSummary {
                name: entry.name.clone(),
                file: entry.file.clone(),
                state: entry.state.clone(),
            })
            .collect()
    }

    /// The personal network profile `name` as its file says it, for the editor: `None` when
    /// there is none or it does not load.
    pub fn personal_profile(&self, name: &str) -> Option<&ProfileFile> {
        self.profiles
            .iter()
            .find(|entry| entry.layer.is_none() && entry.name == name)
            .and_then(|entry| entry.state.as_ref().ok())
    }

    /// The personal network profile `name` as a route, for its connection test: its variables
    /// replaced (all the missing ones together, before anything else), checked as a server's
    /// route is, with the network options it gives the whole route.
    pub fn resolve_personal_profile(
        &self,
        name: &str,
    ) -> Result<(ResolvedRoute, NetworkOptions), ProfileResolveError> {
        self.resolve_personal_profile_with(name, &|variable| std::env::var(variable).ok())
    }

    /// [`resolve_personal_profile`](Self::resolve_personal_profile), with `${env:<NAME>}` read
    /// from `environment`.
    pub fn resolve_personal_profile_with(
        &self,
        name: &str,
        environment: &dyn Fn(&str) -> Option<String>,
    ) -> Result<(ResolvedRoute, NetworkOptions), ProfileResolveError> {
        let entry = self
            .profiles
            .iter()
            .find(|entry| entry.layer.is_none() && entry.name == name)
            .ok_or_else(|| ProfileResolveError::NotFound {
                name: name.to_owned(),
            })?;
        let profile = match &entry.state {
            Ok(profile) => profile,
            Err(problem) => {
                return Err(ProfileResolveError::Invalid {
                    problem: InvalidProfile::DoesNotLoad(Box::new(problem.clone())),
                });
            }
        };
        let mut replacer = Replacer {
            user: &self.user,
            environment,
            missing: Vec::new(),
            problems: Vec::new(),
        };
        let (profile, before) = profile_before_connect::with_variables(
            profile,
            None,
            ServerOf::Person,
            &mut |field, text| replacer.replace(profile_label(name, field), None, text),
        );
        if !replacer.missing.is_empty() {
            return Err(ProfileResolveError::MissingVariables {
                names: replacer.missing,
            });
        }
        if !replacer.problems.is_empty() {
            return Err(ProfileResolveError::Invalid {
                problem: InvalidProfile::Variables {
                    file: entry.file.clone(),
                    problems: replacer.problems,
                },
            });
        }
        profiles::route_of(
            &profile,
            &self.personal,
            None,
            ServerOf::Person,
            &entry.name,
            before.as_ref(),
        )
        .map_err(|problems| ProfileResolveError::Invalid {
            problem: InvalidProfile::Route {
                file: entry.file.clone(),
                problems,
            },
        })
    }

    /// The servers whose route is the personal network profile `name`: every personal server
    /// whose `tunnel` (with its folders' defaults) is `name`, and every team server that names
    /// it and whose own folder has no profile of that name. A `tunnel` with a variable is not
    /// known until it is replaced, and is not counted.
    pub fn servers_naming_profile(&self, name: &str) -> Vec<ConnectionKey> {
        self.servers
            .iter()
            .filter(|entry| {
                let Ok(inherited) = self.inherited(&entry.key) else {
                    return false;
                };
                if inherited.server().tunnel.as_deref().map(str::trim) != Some(name) {
                    return false;
                }
                match &entry.key.folder {
                    None => true,
                    Some(folder) => !self.profiles.iter().any(|profile| {
                        profile.layer.as_ref() == Some(folder) && profile.name == name
                    }),
                }
            })
            .map(|entry| entry.key.clone())
            .collect()
    }

    /// Deletes the personal network profile `name`, unless a server names it: then it is
    /// refused, naming them. Returns the file deleted. Its saved passwords are the core's to
    /// forget: only `Core::delete_profile` calls this.
    pub fn delete_personal_profile(&self, name: &str) -> Result<PathBuf, ProfileError> {
        let file = profiles::profile_path(&self.personal, name)?;
        let servers = self.servers_naming_profile(name);
        if !servers.is_empty() {
            return Err(ProfileError::InUse {
                name: name.to_owned(),
                servers: servers.iter().map(ToString::to_string).collect(),
            });
        }
        match std::fs::remove_file(&file) {
            Ok(()) => Ok(file),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(ProfileError::NotFound {
                    name: name.to_owned(),
                })
            }
            Err(source) => Err(ProfileError::Io { file, source }),
        }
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

/// Why a server was not saved, moved or deleted. Nothing was written.
#[derive(Debug, thiserror::Error)]
pub enum LayerError {
    #[error("the team folder {0} is not open")]
    NotOpen(FolderRoot),
    #[error("the team folder {0} is open read-only: nothing is saved in it from here")]
    ReadOnly(FolderRoot),
    #[error("the team folder {0} cannot be reached")]
    Unreachable(FolderRoot),
    #[error(transparent)]
    Trust(#[from] TrustError),
    /// The server changed in its team folder since it was trusted: saving over it would accept
    /// a change nobody reviewed.
    #[error("{item} changed in its team folder since you trusted it: review the change first")]
    NeedsReview { item: String },
    #[error("{}: a server is already there", file.display())]
    Taken { file: PathBuf },
    /// An edit of a server or a cluster whose file is gone: a new one is created, never saved.
    #[error("{}: nothing is there any more", file.display())]
    NotThere { file: PathBuf },
    /// A new server would start with agent access left at its path, which was not removed.
    #[error(
        "agent access left by an earlier server at this path could not be removed, so nothing \
         was saved: {0}"
    )]
    Agents(#[from] AgentsWriteError),
    #[error("there is no connection {0}")]
    NotFound(ConnectionKey),
    #[error(transparent)]
    Save(#[from] SaveError),
    #[error("{}: {source}", file.display())]
    Io {
        file: PathBuf,
        source: std::io::Error,
    },
}

pub(crate) fn valid_id(id: &str) -> Result<(), SaveError> {
    match invalid_id(id) {
        Some(reason) => Err(SaveError::InvalidId {
            id: id.to_owned(),
            reason,
        }),
        None => Ok(()),
    }
}

/// Whether a server's or a cluster's file is written for the first time or changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Writing {
    /// Only by [`crate::left::create`], which cleared the path.
    New,
    Edit,
}

impl Writing {
    /// Refuses an edit of `file` when it is not there: written again it would be a new server,
    /// with whatever was left at its path.
    fn allows(self, file: &Path) -> Result<(), LayerError> {
        match self {
            Self::New => Ok(()),
            Self::Edit => match crate::left::is_free(file) {
                Ok(true) => Err(LayerError::NotThere {
                    file: file.to_path_buf(),
                }),
                // Not told whether it is there: writing says why.
                Ok(false) | Err(_) => Ok(()),
            },
        }
    }
}

/// Saving servers in any layer (SSH-88, TEAM-10); moving and deleting one is in `folders.rs`, by
/// the rules of a folder's. In a team folder, only
/// one that is open and not read-only, reachable and trusted; and a server there only while it
/// is as it was trusted. What the app writes there is the person's own: its snapshot is
/// recorded, so it needs no review (ADR-014), and nothing else's is.
impl Config {
    /// `servers/` of a layer.
    pub(crate) fn servers_dir(&self, folder: Option<&FolderRoot>) -> PathBuf {
        match folder {
            None => self.personal.join(SERVERS_DIR),
            Some(root) => root.as_path().join(TEAM_DIR).join(SERVERS_DIR),
        }
    }

    /// The trust file on disk, for a write into the team folder `root`: refused when the
    /// folder is not open, read-only, out of reach or not trusted.
    pub(crate) fn writable(&self, root: &FolderRoot) -> Result<TrustFile, LayerError> {
        if self.is_unreachable(root) {
            return Err(LayerError::Unreachable(root.clone()));
        }
        if !self.team_types.iter().any(|(open, _)| open == root) {
            return Err(LayerError::NotOpen(root.clone()));
        }
        match is_read_only(&self.personal, root) {
            Some(false) => {}
            Some(true) => return Err(LayerError::ReadOnly(root.clone())),
            None => return Err(LayerError::NotOpen(root.clone())),
        }
        let trust = self.trust_on_disk()?;
        if !trust
            .folders
            .iter()
            .any(|folder| folder.root == root.as_path().display().to_string())
        {
            return Err(TrustError::NotTrusted(root.clone()).into());
        }
        Ok(trust)
    }

    /// Refuses a team server that is not as it was trusted: one that changed, or is new and
    /// never reviewed. A server that is not there is free.
    pub(crate) fn unchanged(
        &self,
        trust: &TrustFile,
        key: &ConnectionKey,
    ) -> Result<(), LayerError> {
        let Some(root) = &key.folder else {
            return Ok(());
        };
        let Some(entry) = self.entry(key) else {
            return Ok(());
        };
        let snapshot = trust
            .folders
            .iter()
            .find(|folder| folder.root == root.as_path().display().to_string())
            .and_then(|folder| folder.servers.get(key.id.as_str()));
        let as_trusted = match &entry.state {
            EntryState::Loaded(server) => snapshot == Some(&snapshot_of_server(server)),
            // A file that does not load is never written over (`save_server` refuses it); one
            // can be deleted or moved only if it was not trusted as something else.
            EntryState::Broken(_) => snapshot.is_none(),
            EntryState::Unreachable { .. } => return Err(LayerError::Unreachable(root.clone())),
        };
        if as_trusted {
            Ok(())
        } else {
            Err(LayerError::NeedsReview {
                item: ReviewItem::Server(key.id.clone()).label(),
            })
        }
    }

    /// Records (or forgets) one team server's snapshot in `trust`.
    pub(crate) fn record(trust: &mut TrustFile, key: &ConnectionKey, server: Option<&ServerFile>) {
        let Some(root) = &key.folder else {
            return;
        };
        if let Some(folder) = trust
            .folders
            .iter_mut()
            .find(|folder| folder.root == root.as_path().display().to_string())
        {
            set_snapshot(
                &mut folder.servers,
                key.id.to_string(),
                server.map(snapshot_of_server),
            );
        }
    }

    /// The servers of the folder `path` of a layer, in it and below, loaded or not.
    pub(crate) fn servers_under(
        &self,
        layer: Option<&FolderRoot>,
        path: &str,
    ) -> Vec<ConnectionKey> {
        self.servers
            .iter()
            .filter(|entry| {
                entry.key.folder.as_ref() == layer && folder::is_under(entry.key.id.as_str(), path)
            })
            .map(|entry| entry.key.clone())
            .collect()
    }

    /// The folders of a layer with a `_folder.toml` among `path` and those below it.
    pub(crate) fn folder_files_under(&self, layer: Option<&FolderRoot>, path: &str) -> Vec<String> {
        self.folders
            .iter()
            .filter(|entry| {
                entry.layer.as_ref() == layer
                    && (entry.path == path || folder::is_under(&entry.path, path))
            })
            .map(|entry| entry.path.clone())
            .collect()
    }

    /// The `_folder.toml` of the folder `path`, or why it does not load; `None` without one.
    pub(crate) fn folder_file(
        &self,
        layer: Option<&FolderRoot>,
        path: &str,
    ) -> Option<Result<&FolderFile, &FileProblem>> {
        self.folder(layer, path).map(|entry| match &entry.state {
            FolderState::Loaded(file) => Ok(&**file),
            FolderState::Broken(problem) => Err(problem),
        })
    }

    /// The open team folders this was loaded with.
    pub(crate) fn open_layers(&self) -> Vec<FolderRoot> {
        self.team_types
            .iter()
            .map(|(root, _)| root.clone())
            .collect()
    }

    /// What the folder `path` gives a server that says nothing itself: the merged values of the
    /// `_folder.toml` files above it, its own left out, each with the file it comes from.
    /// `None` when one of them does not load.
    pub fn folder_inherited(
        &self,
        layer: Option<&FolderRoot>,
        path: &str,
    ) -> Option<InheritedServer> {
        // The folders above `prod/eu` are those above a server `prod/eu`.
        let id = ConnectionId::new(path);
        let entry = Entry {
            key: ConnectionKey {
                folder: layer.cloned(),
                id: id.clone(),
            },
            file: PathBuf::new(),
            state: EntryState::Unreachable { host: None },
        };
        self.inherit(&entry, &ServerFile::new(String::new())).ok()
    }

    /// Refuses the `_folder.toml` of the team folder's directory `path` when it is not as it was
    /// trusted, as [`Self::unchanged`] refuses a server.
    pub(crate) fn folder_file_unchanged(
        &self,
        trust: &TrustFile,
        root: &FolderRoot,
        path: &str,
    ) -> Result<(), LayerError> {
        let Some(found) = self.folder(Some(root), path) else {
            return Ok(());
        };
        let snapshot = trusted_in(trust, root).and_then(|folder| folder.folder_files.get(path));
        let as_trusted = match &found.state {
            FolderState::Loaded(file) => snapshot == Some(&snapshot_of_folder(file)),
            FolderState::Broken(_) => snapshot.is_none(),
        };
        if as_trusted {
            Ok(())
        } else {
            Err(LayerError::NeedsReview {
                item: ReviewItem::FolderFile(path.to_owned()).label(),
            })
        }
    }

    /// Refuses the folder `path` of a team folder unless everything in it is as it was trusted:
    /// a server or `_folder.toml` that changed, is new, or is gone, is reviewed first, so a
    /// change of the whole folder never accepts one nobody looked at.
    pub(crate) fn everything_unchanged(
        &self,
        trust: &TrustFile,
        root: &FolderRoot,
        path: &str,
    ) -> Result<(), LayerError> {
        for key in self.servers_under(Some(root), path) {
            self.unchanged(trust, &key)?;
        }
        for file in self.folder_files_under(Some(root), path) {
            self.folder_file_unchanged(trust, root, &file)?;
        }
        let Some(trusted) = trusted_in(trust, root) else {
            return Ok(());
        };
        let gone = trusted
            .servers
            .keys()
            .filter(|id| folder::is_under(id, path))
            .map(|id| ConnectionId::new(id.clone()))
            .find(|id| {
                self.entry(&ConnectionKey::in_folder(root.clone(), id.clone()))
                    .is_none()
            })
            .map(ReviewItem::Server)
            .or_else(|| {
                trusted
                    .folder_files
                    .keys()
                    .filter(|file| *file == path || folder::is_under(file, path))
                    .find(|file| self.folder(Some(root), file).is_none())
                    .map(|file| ReviewItem::FolderFile(file.clone()))
            });
        match gone {
            Some(item) => Err(LayerError::NeedsReview { item: item.label() }),
            None => Ok(()),
        }
    }

    /// Saves `server` as `key`, which is there already, in its layer, keeping its comments and
    /// order. In a team folder, the snapshot of what was written is recorded. A new one is
    /// [`create_server`](Self::create_server)'s: with no file at its path this is refused. The
    /// password saved at its path may be of the server it was: only `Core::save_server` calls this,
    /// by [`own_password_after`](Self::own_password_after).
    pub fn save_server(
        &self,
        key: &ConnectionKey,
        server: &ServerFile,
    ) -> Result<PathBuf, LayerError> {
        self.write_server(key, server, Writing::Edit)
    }

    pub(crate) fn write_server(
        &self,
        key: &ConnectionKey,
        server: &ServerFile,
        writing: Writing,
    ) -> Result<PathBuf, LayerError> {
        valid_id(key.id.as_str())?;
        writing.allows(&server_path(
            &self.servers_dir(key.folder.as_ref()),
            &key.id,
        ))?;
        let Some(root) = &key.folder else {
            return Ok(save::save_server(&self.servers_dir(None), &key.id, server)?);
        };
        let mut trust = self.writable(root)?;
        self.unchanged(&trust, key)?;
        let file = save::save_server(&self.servers_dir(Some(root)), &key.id, server)?;
        Self::record(&mut trust, key, Some(server));
        self.record_written(&trust, &file, writing)?;
        Ok(file)
    }

    /// Records what was written in a team folder. A new file whose snapshot is not recorded does
    /// not stay: it was not created.
    fn record_written(
        &self,
        trust: &TrustFile,
        file: &Path,
        writing: Writing,
    ) -> Result<(), LayerError> {
        save_trust(&self.personal, trust).inspect_err(|_| match writing {
            Writing::New => {
                let _ = std::fs::remove_file(file);
            }
            Writing::Edit => {}
        })?;
        Ok(())
    }

    /// Saves `cluster` as `key`, in its layer, as [`save_server`](Self::save_server) saves a
    /// server (SSH-199): the one that is there, keeping its comments and order. In a
    /// team folder it is refused unless the folder is open, writable and trusted and the entry
    /// is as it was trusted (or new); the snapshot of what was written is recorded, so the
    /// person's own save needs no review.
    pub fn save_cluster(
        &self,
        key: &ClusterKey,
        cluster: &ClusterFile,
    ) -> Result<PathBuf, LayerError> {
        self.write_cluster(key, cluster, Writing::Edit)
    }

    pub(crate) fn write_cluster(
        &self,
        key: &ClusterKey,
        cluster: &ClusterFile,
        writing: Writing,
    ) -> Result<PathBuf, LayerError> {
        valid_id(&key.id)?;
        writing.allows(&server_path(
            &self.clusters_dir(key.folder.as_ref()),
            &ConnectionId::new(key.id.clone()),
        ))?;
        let Some(root) = &key.folder else {
            return Ok(save::save_cluster(
                &self.clusters_dir(None),
                &key.id,
                cluster,
            )?);
        };
        let mut trust = self.writable(root)?;
        self.cluster_unchanged(&trust, key)?;
        let file = save::save_cluster(&self.clusters_dir(Some(root)), &key.id, cluster)?;
        let text = root.as_path().display().to_string();
        if let Some(folder) = trust.folders.iter_mut().find(|folder| folder.root == text) {
            set_snapshot(
                &mut folder.clusters,
                key.id.clone(),
                Some(snapshot_of_cluster(cluster)),
            );
        }
        self.record_written(&trust, &file, writing)?;
        Ok(file)
    }

    /// The `clusters/` of the layer `folder`: the personal folder (`None`) or a team folder's.
    pub(crate) fn clusters_dir(&self, folder: Option<&FolderRoot>) -> PathBuf {
        match folder {
            None => self.personal.join(CLUSTERS_DIR),
            Some(root) => root.as_path().join(TEAM_DIR).join(CLUSTERS_DIR),
        }
    }

    /// Refuses a team cluster that is not as it was trusted, as [`Self::unchanged`] refuses a
    /// server: one that changed, or is new and never reviewed. One that is not there is free.
    pub(crate) fn cluster_unchanged(
        &self,
        trust: &TrustFile,
        key: &ClusterKey,
    ) -> Result<(), LayerError> {
        let Some(root) = &key.folder else {
            return Ok(());
        };
        let Some(entry) = self.cluster_entry(key) else {
            return Ok(());
        };
        let snapshot = trust
            .folders
            .iter()
            .find(|folder| folder.root == root.as_path().display().to_string())
            .and_then(|folder| folder.clusters.get(&key.id));
        let as_trusted = match &entry.state {
            ClusterState::Loaded(cluster) => snapshot == Some(&snapshot_of_cluster(cluster)),
            ClusterState::Broken(_) => snapshot.is_none(),
            ClusterState::Unreachable => return Err(LayerError::Unreachable(root.clone())),
        };
        if as_trusted {
            Ok(())
        } else {
            Err(LayerError::NeedsReview {
                item: ReviewItem::Cluster(key.id.clone()).label(),
            })
        }
    }
}

/// The servers and clusters of the team folder `root` that `after` records and `before` did not:
/// new in it, or back after their removal was accepted.
fn new_in(root: &FolderRoot, before: &TrustedFolder, after: &TrustedFolder) -> Vec<ItemPath> {
    let servers = after
        .servers
        .keys()
        .filter(|id| !before.servers.contains_key(*id))
        .map(|id| {
            ItemPath::Server(ConnectionKey::in_folder(
                root.clone(),
                ConnectionId::new(id.clone()),
            ))
        });
    let clusters = after
        .clusters
        .keys()
        .filter(|id| !before.clusters.contains_key(*id))
        .map(|id| ItemPath::Cluster(ClusterKey::in_folder(root.clone(), id.clone())));
    servers.chain(clusters).collect()
}

/// What was trusted of the team folder `root`.
pub(crate) fn trusted_in<'a>(trust: &'a TrustFile, root: &FolderRoot) -> Option<&'a TrustedFolder> {
    let text = root.as_path().display().to_string();
    trust.folders.iter().find(|folder| folder.root == text)
}

/// [`trusted_in`], to record what a change of the app's leaves there.
pub(crate) fn trusted_in_mut<'a>(
    trust: &'a mut TrustFile,
    root: &FolderRoot,
) -> Option<&'a mut TrustedFolder> {
    let text = root.as_path().display().to_string();
    trust.folders.iter_mut().find(|folder| folder.root == text)
}

/// A server's snapshot: every field but its display name and description.
pub(crate) fn snapshot_of_server(server: &ServerFile) -> Snapshot {
    snapshot_of(server, &["name", "description", "schema_version"])
}

/// A folder file's snapshot: every field but its display name and description.
pub(crate) fn snapshot_of_folder(folder: &FolderFile) -> Snapshot {
    snapshot_of(folder, &["name", "description", "schema_version"])
}

/// A network profile's snapshot: every field.
fn snapshot_of_profile(profile: &ProfileFile) -> Snapshot {
    snapshot_of(profile, &["schema_version"])
}

/// `text`'s named secret, if it names one (`keychain:<name>`) that `owner`'s layer may name; a
/// refused name is the resolution's problem, not a need.
fn push_named(into: &mut Vec<NamedSecret>, text: &str, owner: &SecretOwner) {
    let Some(("keychain", name)) = text.trim().split_once(':') else {
        return;
    };
    if let Ok(SecretRef::Keychain { entry }) = secret_reference(text, owner)
        && !into.iter().any(|known| known.entry == entry)
    {
        into.push(NamedSecret {
            name: name.trim().to_owned(),
            entry,
        });
    }
}

fn push_review(review: &mut Vec<ItemReview>, item: ReviewItem, changes: Vec<FieldChange>) {
    if !changes.is_empty() {
        review.push(ItemReview { item, changes });
    }
}

fn set_snapshot(into: &mut BTreeMap<String, Snapshot>, key: String, now: Option<Snapshot>) {
    match now {
        Some(snapshot) => {
            into.insert(key, snapshot);
        }
        None => {
            into.remove(&key);
        }
    }
}

fn record_accepted_known_hosts(folder: &mut TrustedFolder, snapshot: Option<Vec<String>>) {
    folder.known_hosts = snapshot;
}

/// The directories of `servers/` whose `_folder.toml` applies to server `id`, from `servers/`
/// itself (`""`) down to its own: `""`, `prod`, `prod/eu` for `prod/eu/web-1`.
pub(crate) fn folders_above(id: &ConnectionId) -> Vec<String> {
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

/// The folder file `field`'s value came from when it came from a folder above, else `None`: a
/// problem names the file to change.
fn origin_of(inherited: &InheritedServer, field: &Field) -> Option<PathBuf> {
    match inherited.origin(field) {
        Some(origin) if inherited.is_inherited(field) => Some(origin.to_path_buf()),
        Some(_) | None => None,
    }
}

/// A problem about `field` that names no folder file.
fn own_problem(field: Field, problem: ServerProblem) -> ConnectionProblem {
    ConnectionProblem {
        field: Some(field),
        from: None,
        problem,
    }
}

/// The reasons a server is not valid, each naming the folder file its value came from when it
/// is not the server's own, with the field it is about (`check` points at its line).
struct Problems<'a> {
    inherited: &'a InheritedServer,
    list: Vec<ConnectionProblem>,
}

impl Problems<'_> {
    /// A problem about `field`, naming the folder file its value came from.
    fn push(&mut self, field: Field, problem: ServerProblem) {
        let from = origin_of(self.inherited, &field);
        self.list.push(ConnectionProblem {
            field: Some(field),
            from,
            problem,
        });
    }

    /// A problem about no one field (a table, the file as a whole).
    fn push_unowned(&mut self, problem: ServerProblem) {
        self.list.push(ConnectionProblem {
            field: None,
            from: None,
            problem,
        });
    }
}

/// The text values of a server that a connection uses, where variables are replaced. Not
/// `password`: a secret reference is read as written (as SpelaionDB does), so a variable can
/// never choose what it names, nor a program to run. Not `description` nor `tags` either:
/// they are for people, and shown as written.
pub(crate) fn texts_mut(server: &mut ServerFile) -> Vec<(Field, &mut String)> {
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
        texts.extend(
            session
                .start_directory
                .as_mut()
                .map(|text| (Field::SessionStartDirectory, text)),
        );
        for (name, value) in session.env.iter_mut().flatten() {
            texts.push((Field::SessionEnv(name.clone()), value));
        }
        for line in session.login_commands.iter_mut().flatten() {
            texts.push((Field::SessionLoginCommands, line));
        }
    }
    texts
}

/// A network profile found for a server, with what its route needs.
struct FoundRoute<'a> {
    profile: &'a ProfileFile,
    file: PathBuf,
    /// The folder its relative paths hang from.
    base: PathBuf,
    /// Its team folder; `None` for the personal one.
    layer: Option<FolderRoot>,
    name: String,
}

/// The text `text` of the network profile `name`, as a problem of its variables names it.
fn profile_label(name: &str, text: ProfileText) -> VariableLabel {
    VariableLabel::Profile {
        name: name.to_owned(),
        text,
    }
}

/// Replaces the variables of one text value after another, gathering the missing `${user.…}`
/// (in order, each once) and every other problem, so they are all given together.
pub(crate) struct Replacer<'a> {
    user: &'a UserVariables,
    environment: &'a dyn Fn(&str) -> Option<String>,
    /// `user.<name>`.
    pub(crate) missing: Vec<String>,
    pub(crate) problems: Vec<VariableProblem>,
}

impl<'a> Replacer<'a> {
    pub(crate) fn new(
        user: &'a UserVariables,
        environment: &'a dyn Fn(&str) -> Option<String>,
    ) -> Self {
        Replacer {
            user,
            environment,
            missing: Vec::new(),
            problems: Vec::new(),
        }
    }

    /// `text` with its variables replaced, once: a value is never read again as a variable.
    /// `None` when one is missing or the text is malformed (said in `missing` or `problems`).
    /// `label` names the field; `from` is the folder file it came from, if not its own.
    pub(crate) fn replace(
        &mut self,
        label: VariableLabel,
        from: Option<PathBuf>,
        text: &str,
    ) -> Option<String> {
        let malformed = |error| VariableProblem::Malformed {
            label: label.clone(),
            from: from.clone(),
            error,
        };
        let variables = match vars::variables(text) {
            Ok(variables) => variables,
            Err(error) => {
                self.problems.push(malformed(error));
                return None;
            }
        };
        let no_values = BTreeMap::new();
        let user = match self.user {
            UserVariables::Loaded(values) => values,
            UserVariables::Broken(_) => &no_values,
        };
        let mut environment = BTreeMap::new();
        let mut complete = true;
        for variable in variables {
            match variable {
                Variable::User(name) => match self.user {
                    UserVariables::Loaded(values) if values.contains_key(&name) => {}
                    UserVariables::Loaded(_) => {
                        complete = false;
                        let name = format!("user.{name}");
                        if !self.missing.contains(&name) {
                            self.missing.push(name);
                        }
                    }
                    UserVariables::Broken(problem) => {
                        complete = false;
                        self.problems.push(VariableProblem::UserFileDoesNotLoad {
                            label: label.clone(),
                            from: from.clone(),
                            name,
                            problem: Box::new(problem.clone()),
                        });
                    }
                },
                Variable::Env(name) => {
                    match (self.environment)(&name).filter(|value| !value.is_empty()) {
                        Some(value) => {
                            environment.insert(name, value);
                        }
                        None => {
                            complete = false;
                            self.problems.push(VariableProblem::NotInEnvironment {
                                label: label.clone(),
                                from: from.clone(),
                                name,
                            });
                        }
                    }
                }
            }
        }
        if !complete {
            return None;
        }
        match vars::expand(text, user, &environment) {
            Ok(replaced) => Some(replaced),
            Err(error) => {
                self.problems.push(malformed(error));
                None
            }
        }
    }
}

/// The inherited server with every variable of [`texts_mut`] that could be replaced replaced,
/// and the fields that could not (their reason is in `replacer`).
fn replace_variables(
    inherited: &InheritedServer,
    replacer: &mut Replacer<'_>,
) -> (ServerFile, Vec<Field>) {
    let mut server = inherited.server().clone();
    let mut incomplete = Vec::new();
    for (field, text) in texts_mut(&mut server) {
        let from = origin_of(inherited, &field);
        match replacer.replace(VariableLabel::Server(field.clone()), from, text) {
            Some(value) => *text = value,
            None => incomplete.push(field),
        }
    }
    (server, incomplete)
}

/// A server's route as [`check_server`] takes it: the network profile's, or why it cannot be one.
pub(crate) type RouteOutcome = Result<(ResolvedRoute, NetworkOptions), Vec<ServerProblem>>;

/// A server with its folders' defaults applied and its variables replaced, or every reason it
/// is not valid, each with its field when it is about one (`check` points at the line that
/// says it). `types` is the personal layer of environment types, `team_types` the layers of the
/// trusted folders the server sees.
pub(crate) fn check_server(
    key: &ConnectionKey,
    inherited: &InheritedServer,
    team_types: &[&TypesLayer],
    types: &TypesLayer,
    route: Option<RouteOutcome>,
    network_defaults: NetworkOptions,
) -> Result<ResolvedConnection, Vec<ConnectionProblem>> {
    let server = inherited.server();
    let mut problems = Problems {
        inherited,
        list: Vec::new(),
    };
    let protocol = match server.protocol.unwrap_or_default() {
        Protocol::Ssh => RemoteProtocol::Ssh,
        Protocol::Telnet => RemoteProtocol::Telnet,
        // A local shell is opened by `Config::resolve_local`, never as a server: only a team
        // folder's reaches this (`check`), and a team folder cannot hold one.
        Protocol::Local => {
            return Err(vec![own_problem(
                Field::Protocol,
                ServerProblem::LocalInTeamFolder,
            )]);
        }
    };

    let environment = match server.env.as_deref() {
        None => None,
        Some(label) => match resolve_type(label, team_types, types) {
            Ok(environment) => environment,
            Err(TypeRefusal::Unknown { id, known }) => {
                problems.push(
                    Field::Env,
                    ServerProblem::EnvUnknown {
                        label: label.to_owned(),
                        id,
                        known,
                    },
                );
                None
            }
            Err(TypeRefusal::Broken(problem)) => {
                problems.push(
                    Field::Env,
                    ServerProblem::EnvTypesDoNotLoadYet {
                        label: label.to_owned(),
                        problem: Box::new(problem),
                    },
                );
                None
            }
        },
    };

    let host = server.host.trim();
    if host.is_empty() {
        problems.push(Field::Host, ServerProblem::Empty { field: Field::Host });
    }
    let port = match server.port {
        Some(0) => {
            problems.push(Field::Port, ServerProblem::Zero { field: Field::Port });
            0
        }
        Some(port) => port,
        None => match protocol {
            RemoteProtocol::Ssh => 22,
            RemoteProtocol::Telnet => 23,
        },
    };

    let terminal = terminal_options(server, &mut problems);
    let files = match protocol {
        RemoteProtocol::Ssh => file_options(server, &mut problems),
        RemoteProtocol::Telnet => FileOptions::default(),
    };
    // A server's own keep-alive and timeout apply when it has no network profile; with one,
    // the profile's apply to every hop (ADR-017). `tunnel = ""` is no profile, whatever a
    // folder above says.
    let own_network = network_options(server, network_defaults, &mut problems);
    let (route, network) = match route {
        None => (ResolvedRoute::default(), own_network),
        Some(Ok((route, network))) => (route, network),
        Some(Err(route_problems)) => {
            for problem in route_problems {
                problems.push(Field::Tunnel, problem);
            }
            (ResolvedRoute::default(), own_network)
        }
    };
    let knock = port_knock(server, &route, &mut problems);
    let tools = tool_uses(server, &mut problems);
    let before_connect = before_connect(server, &mut problems);
    let container = saved_container(server, protocol.into(), &mut problems);
    // A server that opens in a tool needs no SSH on its target (ADR-018): no user is asked of
    // it, and its terminal is never opened.
    let opens_in_tool = tools.iter().any(|tool| tool.opens);
    let forwards = checked_forwards(server, protocol.into(), &mut problems);

    let endpoint = match protocol {
        RemoteProtocol::Ssh => ssh_endpoint(key, server, host, port, opens_in_tool, &mut problems),
        RemoteProtocol::Telnet => {
            // Only the server's own file can say these here: a folder's SSH-only defaults do
            // not reach a Telnet server.
            for (field, written) in [
                (Field::User, server.user.is_some()),
                (Field::Auth, server.auth.is_some()),
                (Field::IdentityFile, server.identity_file.is_some()),
                (Field::Certificate, server.certificate.is_some()),
                (Field::Password, server.password.is_some()),
                (Field::LegacyAlgorithms, server.legacy_algorithms.is_some()),
            ] {
                if written {
                    problems.push(field.clone(), ServerProblem::NotForTelnet { field });
                }
            }
            if server.session.is_some() {
                problems.push_unowned(ServerProblem::SessionNotForTelnet);
            }
            if server.files.is_some() {
                problems.push_unowned(ServerProblem::FilesNotForTelnet);
            }
            ResolvedEndpoint::Telnet {
                host: host.to_owned(),
                port,
            }
        }
    };
    let start_directory = server
        .session
        .as_ref()
        .and_then(|session| session.start_directory.as_deref());
    if start_directory.is_some_and(str::is_empty) {
        problems.push(
            Field::SessionStartDirectory,
            ServerProblem::StartDirectoryEmpty,
        );
    }
    let login_commands = server
        .session
        .as_ref()
        .and_then(|session| session.login_commands.clone())
        .unwrap_or_default();
    for (index, line) in login_commands.iter().enumerate() {
        if line.trim().is_empty() {
            problems.push(
                Field::SessionLoginCommands,
                ServerProblem::LoginCommandEmpty { number: index + 1 },
            );
        } else if line.chars().any(|c| c.is_control() && c != '\t') {
            problems.push(
                Field::SessionLoginCommands,
                ServerProblem::LoginCommandControlCharacter { number: index + 1 },
            );
        }
    }
    let session = match &server.session {
        Some(session) => SessionOptions {
            command: session.command.clone(),
            start_directory: start_directory.map(str::to_owned),
            env: session
                .env
                .iter()
                .flatten()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            agent_forwarding: session.agent_forwarding.unwrap_or(false),
            x11: session.x11.unwrap_or(false),
            x11_display: None,
            login_commands,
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
        files,
        tools,
        before_connect,
        network,
        knock,
        forwards,
        // A folder's reaches only SSH servers (`ssh_only`), and a Telnet server's own is
        // refused above.
        legacy_algorithms: protocol == RemoteProtocol::Ssh
            && server.legacy_algorithms.unwrap_or(false),
        // Only the person's `ssh/agents.toml` turns it on (SSH-60): never a server's file,
        // nor a folder's.
        agent_access: AgentAccess::default(),
        // Set by `resolve_with`, from the trust of the folders.
        team_known_hosts: Vec::new(),
        container,
        log: None,
    })
}

/// What a local shell's own file says that is not for one: everything only a server has.
fn local_shell_problems(own: &ServerFile, problems: &mut Problems<'_>) {
    for (field, written) in [
        (Field::Host, !own.host.trim().is_empty()),
        (Field::Port, own.port.is_some()),
        (Field::User, own.user.is_some()),
        (Field::Auth, own.auth.is_some()),
        (Field::IdentityFile, own.identity_file.is_some()),
        (Field::Certificate, own.certificate.is_some()),
        (Field::Password, own.password.is_some()),
        (Field::Tunnel, own.tunnel.is_some()),
        (Field::KeepaliveInterval, own.keepalive_interval.is_some()),
        (Field::KeepaliveCount, own.keepalive_count.is_some()),
        (Field::ConnectTimeout, own.connect_timeout.is_some()),
        (Field::Knock, own.knock.is_some()),
        (Field::KnockPauseMs, own.knock_pause_ms.is_some()),
        (Field::LegacyAlgorithms, own.legacy_algorithms.is_some()),
        (Field::Tools, own.tools.is_some()),
        (Field::BeforeConnect, own.before_connect.is_some()),
        (Field::Forwards, own.forwards.is_some()),
    ] {
        if written {
            problems.push(field.clone(), ServerProblem::NotForLocal { field });
        }
    }
    for (section, written) in [
        (Section::Session, own.session.is_some()),
        (Section::Files, own.files.is_some()),
        (Section::Container, own.container.is_some()),
    ] {
        if written {
            problems.push_unowned(ServerProblem::SectionNotForLocal { section });
        }
    }
    match own.program.as_deref().map(str::trim) {
        Some("") => problems.push_unowned(ServerProblem::ProgramEmpty),
        Some(program) if program.chars().any(char::is_control) => {
            problems.push_unowned(ServerProblem::ProgramControlCharacter);
        }
        Some(_) => {}
        None if own.args.is_some() => problems.push_unowned(ServerProblem::ArgsWithoutProgram),
        None => {}
    }
    if own
        .args
        .iter()
        .flatten()
        .any(|arg| arg.chars().any(char::is_control))
    {
        problems.push_unowned(ServerProblem::ArgControlCharacter);
    }
}

fn ssh_endpoint(
    key: &ConnectionKey,
    server: &ServerFile,
    host: &str,
    port: u16,
    opens_in_tool: bool,
    problems: &mut Problems<'_>,
) -> ResolvedEndpoint {
    let user = match server.user.as_deref().map(str::trim) {
        Some(user) if !user.is_empty() => user.to_owned(),
        Some(_) => {
            problems.push(Field::User, ServerProblem::Empty { field: Field::User });
            String::new()
        }
        None if opens_in_tool => String::new(),
        None => {
            problems.push(Field::User, ServerProblem::NoUser);
            String::new()
        }
    };
    let auth = server
        .auth
        .clone()
        .unwrap_or_else(|| vec![AuthMethod::Agent]);
    if auth.is_empty() {
        problems.push(Field::Auth, ServerProblem::NoAuth);
    }
    let identity_file = server.identity_file.as_deref().and_then(|path| {
        match expand_home(path, Field::IdentityFile) {
            Ok(path) => Some(path),
            Err(problem) => {
                problems.push(Field::IdentityFile, problem);
                None
            }
        }
    });
    // The server's own file alone names a certificate (a folder's would sign every server's
    // key with one certificate); without one it is looked for beside the key.
    let certificate = server.certificate.as_deref().and_then(|path| {
        match expand_home(path, Field::Certificate) {
            Ok(path) => Some(path),
            Err(problem) => {
                problems.push(Field::Certificate, problem);
                None
            }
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
            certificate,
        },
    }
}

/// Where a server's own password is (ADR-017, `references.rs`). The message never repeats what
/// is written: a password typed there by mistake would be shown.
fn password_reference(
    key: &ConnectionKey,
    reference: &PasswordRef,
    problems: &mut Problems<'_>,
) -> Option<SecretRef> {
    match secret_reference(&reference.secret, &SecretOwner::Server(key.clone())) {
        Ok(reference) => Some(reference),
        Err(problem) => {
            problems.push(Field::Password, ServerProblem::Password(problem));
            None
        }
    }
}

fn expand_home(path: &str, field: Field) -> Result<PathBuf, ServerProblem> {
    if path.trim().is_empty() {
        return Err(ServerProblem::Empty { field });
    }
    match path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        Some(rest) => folder::home_dir()
            .map(|home| home.join(rest))
            .ok_or(ServerProblem::NoHomeFolder { field }),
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
            Some("") => problems.push(field.clone(), ServerProblem::Empty { field }),
            Some(value) => *target = value.to_owned(),
            None => {}
        }
    }
    match terminal.scheme.as_deref().map(str::trim) {
        Some("") => problems.push(
            Field::TerminalScheme,
            ServerProblem::Empty {
                field: Field::TerminalScheme,
            },
        ),
        Some(name) => options.scheme = Some(name.to_owned()),
        None => {}
    }
    options
}

fn file_options(server: &ServerFile, problems: &mut Problems<'_>) -> FileOptions {
    let mut options = FileOptions::default();
    let Some(files) = &server.files else {
        return options;
    };
    options.protocol = files.protocol;
    match files.port {
        Some(0) => problems.push(
            Field::FilesPort,
            ServerProblem::Zero {
                field: Field::FilesPort,
            },
        ),
        port => options.port = port,
    }
    match files.name_encoding.as_deref().map(str::trim) {
        Some("") => problems.push(
            Field::FilesNameEncoding,
            ServerProblem::Empty {
                field: Field::FilesNameEncoding,
            },
        ),
        Some(label) => options.name_encoding = label.to_owned(),
        None => {}
    }
    options
}

/// The longest container name or label part `[container]` takes.
const MAX_CONTAINER_TEXT: usize = 128;

/// Whether `text` is a container's name as Docker and Podman allow it: letters, digits, `_`,
/// `.` and `-`, starting with a letter or a digit (ADR-022's allowlist: nothing a shell reads).
fn container_name_ok(text: &str) -> bool {
    text.len() <= MAX_CONTAINER_TEXT
        && text
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// Whether `text` is a label's key or value `[container]` takes: letters, digits and `_`, `.`,
/// `-`, `/`, `:`, starting with a letter or a digit; none of them means anything to a shell.
fn label_part_ok(text: &str) -> bool {
    text.len() <= MAX_CONTAINER_TEXT
        && text
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '/' | ':'))
}

/// A server's `[container]` (SSH-96), checked: an SSH server, exactly one of `name` and
/// `label`, and each as a container's name or a label may be. `None` for a server without one.
fn saved_container(
    server: &ServerFile,
    protocol: Protocol,
    problems: &mut Problems<'_>,
) -> Option<crate::SavedContainer> {
    let section = server.container.as_ref()?;
    let mut refuse = |problem: ServerProblem| problems.push_unowned(problem);
    if protocol == Protocol::Telnet {
        refuse(ServerProblem::ContainerNotForTelnet);
        return None;
    }
    let find = match (section.name.as_deref(), section.label.as_deref()) {
        (Some(_), Some(_)) => {
            refuse(ServerProblem::ContainerNameAndLabel);
            return None;
        }
        (None, None) => {
            refuse(ServerProblem::ContainerNoNameNorLabel);
            return None;
        }
        (Some(name), None) => {
            if !container_name_ok(name) {
                refuse(ServerProblem::ContainerName {
                    name: name.to_owned(),
                });
                return None;
            }
            crate::ContainerFind::Name(name.to_owned())
        }
        (None, Some(label)) => match label.split_once('=') {
            Some((key, value)) if label_part_ok(key) && label_part_ok(value) => {
                crate::ContainerFind::Label {
                    key: key.to_owned(),
                    value: value.to_owned(),
                }
            }
            _ => {
                refuse(ServerProblem::ContainerLabel {
                    label: label.to_owned(),
                });
                return None;
            }
        },
    };
    Some(crate::SavedContainer {
        engine: section.engine,
        find,
        session: section.session.unwrap_or_default(),
    })
}

/// The tools a server names (ADR-018), checked: a name a tool can have, each once, a port that
/// is one, and at most one that opens instead of a terminal. What each starts is looked up
/// later, in the person's tools: a name the machine has not is not an error here.
fn tool_uses(server: &ServerFile, problems: &mut Problems<'_>) -> Vec<crate::ResolvedTool> {
    let mut tools: Vec<crate::ResolvedTool> = Vec::new();
    for tool in server.tools.iter().flatten() {
        let name = tool.name.trim();
        if !crate::tools::valid_tool_name(name) {
            problems.push(
                Field::Tools,
                ServerProblem::ToolName {
                    name: name.to_owned(),
                },
            );
            continue;
        }
        if tools.iter().any(|known| known.name == name) {
            problems.push(
                Field::Tools,
                ServerProblem::ToolListedTwice {
                    name: name.to_owned(),
                },
            );
            continue;
        }
        if tool.port == Some(0) {
            problems.push(
                Field::Tools,
                ServerProblem::ToolPortZero {
                    name: name.to_owned(),
                },
            );
            continue;
        }
        let path = tool.path.as_deref().map(str::trim).unwrap_or("/");
        if let Some(problem) = crate::tools::web_path_problem(path) {
            problems.push(
                Field::Tools,
                ServerProblem::ToolPath {
                    name: name.to_owned(),
                    problem,
                },
            );
            continue;
        }
        tools.push(crate::ResolvedTool {
            name: name.to_owned(),
            port: tool.port,
            opens: tool.open.unwrap_or(false),
            scheme: tool.scheme.unwrap_or_default(),
            path: path.to_owned(),
            definition: None,
        });
    }
    if tools.iter().filter(|tool| tool.opens).count() > 1 {
        problems.push(Field::Tools, ServerProblem::SeveralToolsOpen);
    }
    tools
}

/// The person's tool a server runs before it connects (ADR-018), checked: a name a tool can
/// have, or `""` for none. Its definition is looked up later, in the person's own tools.
fn before_connect(
    server: &ServerFile,
    problems: &mut Problems<'_>,
) -> Option<crate::ResolvedBeforeConnect> {
    let name = server.before_connect.as_deref()?.trim();
    if name.is_empty() {
        return None;
    }
    if !crate::tools::valid_tool_name(name) {
        problems.push(
            Field::BeforeConnect,
            ServerProblem::ToolName {
                name: name.to_owned(),
            },
        );
        return None;
    }
    Some(crate::ResolvedBeforeConnect {
        name: name.to_owned(),
        definition: None,
    })
}

/// The server's forwards (SSH-68), each with what its kind needs: a local or remote forward
/// says where it goes (`to_host`, `to_port` from 1), a dynamic one does not. A Telnet server has
/// none: its own `[[forwards]]` is refused.
fn checked_forwards(
    server: &ServerFile,
    protocol: Protocol,
    problems: &mut Problems,
) -> Vec<ForwardEntry> {
    let Some(forwards) = server
        .forwards
        .as_ref()
        .filter(|forwards| !forwards.is_empty())
    else {
        return Vec::new();
    };
    if protocol == Protocol::Telnet {
        problems.push(Field::Forwards, ServerProblem::ForwardsNotForTelnet);
        return Vec::new();
    }
    let mut checked = Vec::new();
    for (number, forward) in forwards.iter().enumerate() {
        let number = number + 1;
        let target = forward
            .to_host
            .as_deref()
            .map(str::trim)
            .filter(|host| !host.is_empty());
        match (forward.kind, target, forward.to_port) {
            (ForwardKind::Local | ForwardKind::Remote, Some(_), Some(port)) if port > 0 => {
                checked.push(forward.clone());
            }
            (ForwardKind::Local | ForwardKind::Remote, _, _) => problems.push(
                Field::Forwards,
                ServerProblem::ForwardNeedsTarget { number },
            ),
            (ForwardKind::Dynamic, None, None) => checked.push(forward.clone()),
            (ForwardKind::Dynamic, _, _) => problems.push(
                Field::Forwards,
                ServerProblem::DynamicForwardTarget { number },
            ),
        }
    }
    checked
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
                ServerProblem::KnockPause {
                    max: PortKnock::MAX_PAUSE_MS,
                },
            );
            PortKnock::DEFAULT_PAUSE_MS
        }
        Some(ms) => ms,
        None => PortKnock::DEFAULT_PAUSE_MS,
    };
    if steps.iter().any(|step| step.port == 0) {
        problems.push(Field::Knock, ServerProblem::KnockPortZero);
    }
    if route.proxy.is_some() {
        problems.push(Field::Knock, ServerProblem::KnockThroughProxy);
    }
    if route.hops.first().is_some_and(|hop| hop.command.is_some()) {
        problems.push(Field::Knock, ServerProblem::KnockByCommand);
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

fn network_options(
    server: &ServerFile,
    defaults: NetworkOptions,
    problems: &mut Problems<'_>,
) -> NetworkOptions {
    let connect_timeout = match server.connect_timeout {
        Some(0) => {
            problems.push(Field::ConnectTimeout, ServerProblem::ConnectTimeoutZero);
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

/// A team folder's `known_hosts`.
fn team_known_hosts_file(root: &FolderRoot) -> PathBuf {
    root.as_path().join(TEAM_DIR).join("known_hosts")
}

/// The entries of a team folder's `known_hosts` now; `None` when it has none (or it cannot be
/// read as text).
fn team_known_hosts_entries(root: &FolderRoot) -> Option<Vec<String>> {
    std::fs::read_to_string(team_known_hosts_file(root))
        .ok()
        .map(|text| known_hosts_entries(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_host_keys_keep_the_snapshot_revalidated_before_a_concurrent_file_change() {
        let reviewed = vec!["host ssh-ed25519 reviewed-key".to_owned()];
        let changed_after_review = ["host ssh-ed25519 replacement-key".to_owned()];
        let root_dir = tempfile::tempdir().unwrap();
        let root = FolderRoot::new(root_dir.path());
        let file = team_known_hosts_file(&root);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, format!("{}\n", reviewed[0])).unwrap();
        let captured = team_known_hosts_entries(&root);
        std::fs::write(&file, format!("{}\n", changed_after_review[0])).unwrap();
        let mut trusted = TrustedFolder::default();

        // Review validation captured the old bytes; the repository file changes before the
        // trust file is persisted. Keep the approved snapshot so the replacement is reviewed.
        record_accepted_known_hosts(&mut trusted, captured);
        assert_eq!(trusted.known_hosts, Some(reviewed));
        assert!(
            !known_hosts_changes(
                trusted.known_hosts.as_deref(),
                team_known_hosts_entries(&root).as_deref(),
            )
            .is_empty()
        );

        // Missing and present-but-empty files remain distinguishable in the persisted state.
        record_accepted_known_hosts(&mut trusted, None);
        assert_eq!(trusted.known_hosts, None);
        record_accepted_known_hosts(&mut trusted, Some(Vec::new()));
        assert_eq!(trusted.known_hosts, Some(Vec::new()));
    }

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
            certificate: None,
        };
        let through_proxy = ResolvedRoute {
            before: None,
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
            before: None,
            proxy: None,
            hops: vec![ResolvedHop {
                command: Some("connect-somehow %h %p".into()),
                certificate: None,
                ..hop.clone()
            }],
        };
        let direct = ResolvedRoute {
            before: None,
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
                    assert!(
                        problems.list[0].to_string().contains(expected),
                        "{:?}",
                        problems.list
                    );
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
