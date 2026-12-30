//! What an earlier server left at a path, and that a new one never starts with it (ADR-040).
//!
//! Agent access and a saved password belong to a server by its path, and a server can go without
//! the app: its file deleted by hand, a pull, another branch. So whatever puts a server or a
//! cluster at a path where there was none goes through [`clearing`]: it removes the password
//! saved there, then the path's entries of the person's `ssh/agents.toml`, and only then writes.
//! That is the one place of each clearing. Whatever fails, all is as it was: the new one is not
//! there, and what was left still is.
//!
//! - **Agent access is strict**: when it cannot be removed, or its file does not load, nothing is
//!   written.
//! - **The password is not**: a keychain that does not answer is said ([`LeftPassword::MayRemain`]).
//!   This crate never sees a secret: whoever asks for a new server brings the [`SavedPasswords`]
//!   that remove one, so no caller can forget them.
//!
//! What is left where there is no server is listed by [`Config::access_left`] and removed one by
//! one, by the person, with [`Config::remove_left_access`]. Nothing goes by itself, and a folder
//! that cannot be read is never taken for one with no servers ([`LeftPlace::Unavailable`]).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::agents::{AgentsState, changing_access, load_agents, take_access_at};
use crate::config::{Writing, valid_id};
use crate::folder::{TEAM_DIR, invalid_id, server_path};
use crate::open_folders::open_team_folders;
use crate::server_figures::{self, FiguresTarget};
use crate::{
    AgentAccess, AgentTarget, AgentsWriteError, ClusterFile, ClusterKey, Config, ConnectionKey,
    FolderRoot, LayerError, PasswordPlace, ServerFile, TrustError,
};

/// The path of a server or a cluster entry in its layer: what agent access is written by.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemPath {
    Server(ConnectionKey),
    Cluster(ClusterKey),
}

impl ItemPath {
    pub fn folder(&self) -> Option<&FolderRoot> {
        match self {
            Self::Server(key) => key.folder.as_ref(),
            Self::Cluster(key) => key.folder.as_ref(),
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Server(key) => key.id.as_str(),
            Self::Cluster(key) => &key.id,
        }
    }
}

impl From<&AgentTarget> for ItemPath {
    fn from(target: &AgentTarget) -> Self {
        match target {
            AgentTarget::Server(key) | AgentTarget::Containers(key) => Self::Server(key.clone()),
            AgentTarget::Cluster(key) => Self::Cluster(key.clone()),
        }
    }
}

/// What was done about the password saved at a path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LeftPassword {
    /// There was none.
    #[default]
    None,
    Removed,
    /// The keychain did not answer: an old password may still be there.
    MayRemain,
}

/// The passwords saved for servers by their paths, and for a network profile's by their places:
/// the core's, over the keychain.
pub trait SavedPasswords {
    /// Removes the password saved at `server`'s path.
    fn remove(&mut self, server: &ConnectionKey) -> LeftPassword;
    /// Puts back the one [`remove`](Self::remove) took from `server`'s path: the new server was
    /// not written after all.
    fn put_back(&mut self, server: &ConnectionKey);
    /// Removes the password saved at `place` of the personal network profile `profile`, which is
    /// new. Whether none is there now: one that may be is of an earlier profile of its name.
    fn remove_from_profile(&mut self, profile: &str, place: PasswordPlace) -> bool;
}

/// What was left at a path and removed from it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cleared {
    /// Agents could do something there, on the server or in its containers.
    pub agents: bool,
    pub password: LeftPassword,
}

impl Cleared {
    /// There is nothing to tell the person.
    pub fn is_nothing(&self) -> bool {
        *self == Self::default()
    }
}

/// [`Cleared`], and where: only the paths with something to tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearedAt {
    pub path: ItemPath,
    pub cleared: Cleared,
}

/// A new server or cluster, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub file: PathBuf,
    pub cleared: Cleared,
}

/// What was accepted of a team folder (its trust file), and what was cleared for what is new.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub file: PathBuf,
    pub cleared: Vec<ClearedAt>,
}

/// Where the path of an entry of agent access with no server is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftPlace {
    /// Its folder is read, and there is no such server.
    NoServer,
    /// Its folder is closed, out of reach or cannot be read: the server may still be there.
    Unavailable,
}

/// What agents could do at a path with no server: its entries, joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftAccess {
    pub path: ItemPath,
    /// On the server itself, or in the cluster's pods.
    pub access: AgentAccess,
    /// In the server's containers.
    pub containers: AgentAccess,
    pub place: LeftPlace,
}

/// Why access left at a path was not removed. Nothing was.
#[derive(Debug, thiserror::Error)]
pub enum LeftAccessError {
    /// A server is there now, its folder came or went, or what agents could do changed.
    #[error("what is at that path changed since it was shown: look at the list again")]
    ChangedSinceShown,
    #[error(transparent)]
    Agents(#[from] AgentsWriteError),
}

/// Whether an entry says anything: a capability, or that each call is approved.
fn says_something(access: AgentAccess) -> bool {
    access.any() || access.approve_in_app
}

/// Clears `paths`, where something new goes, then does `write`. The caller holds
/// [`changing_access`]. When `write` fails, what was cleared is put back, unless `is_there` says
/// that the new server is there in spite of it: it never gets what was left. Whether the figures
/// of a server left at a path are shown (ADR-041) goes too, once `write` is done.
///
/// Whatever else is kept by a server's path in the person's files is cleared here too.
pub(crate) fn clearing<T, E: From<AgentsWriteError>>(
    personal: &Path,
    paths: &[ItemPath],
    passwords: &mut dyn SavedPasswords,
    write: impl FnOnce() -> Result<T, E>,
    is_there: impl FnOnce() -> bool,
) -> Result<(T, Vec<ClearedAt>), E> {
    if paths.is_empty() {
        return Ok((write()?, Vec::new()));
    }
    let agents = load_agents(personal);
    if let AgentsState::Broken(problem) = agents {
        return Err(AgentsWriteError::Broken(problem).into());
    }
    let cleared: Vec<ClearedAt> = paths
        .iter()
        .map(|path| ClearedAt {
            path: path.clone(),
            cleared: match path {
                ItemPath::Server(key) => Cleared {
                    agents: says_something(agents.access(&AgentTarget::Server(key.clone())))
                        || says_something(agents.access(&AgentTarget::Containers(key.clone()))),
                    password: passwords.remove(key),
                },
                ItemPath::Cluster(key) => Cleared {
                    agents: says_something(agents.access(&AgentTarget::Cluster(key.clone()))),
                    password: LeftPassword::None,
                },
            },
        })
        .collect();
    let mut access = None;
    let done = take_access_at(personal, &|path| paths.contains(path))
        .map_err(E::from)
        .and_then(|taken| {
            access = taken;
            write()
        });
    match done {
        Ok(done) => {
            server_figures::follow(personal, &|target| match target {
                FiguresTarget::Server(key) if paths.contains(&ItemPath::Server(key.clone())) => {
                    None
                }
                FiguresTarget::Server(_) | FiguresTarget::Folder(_) => Some(target.clone()),
            });
            Ok((
                done,
                cleared
                    .into_iter()
                    .filter(|at| !at.cleared.is_nothing())
                    .collect(),
            ))
        }
        Err(error) => {
            if !is_there() {
                if let Some(access) = access {
                    // Not written back, there is less than there was: never more.
                    let _ = access.put_back(personal);
                }
                for path in paths {
                    if let ItemPath::Server(key) = path {
                        passwords.put_back(key);
                    }
                }
            }
            Err(error)
        }
    }
}

/// Whether nothing is at `file`; why, when it cannot be told.
pub(crate) fn is_free(file: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(file) {
        Ok(_) => Ok(false),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(true)
        }
        Err(error) => Err(error),
    }
}

/// Why nothing new can go at a path.
#[derive(Debug)]
pub(crate) enum NotFree {
    Taken { file: PathBuf },
    Io { file: PathBuf, source: io::Error },
}

impl From<NotFree> for LayerError {
    fn from(why: NotFree) -> Self {
        match why {
            NotFree::Taken { file } => Self::Taken { file },
            NotFree::Io { file, source } => Self::Io { file, source },
        }
    }
}

/// Puts a new server or cluster at `path`, whose file is `file`, which `write` writes: the only
/// way one is created. Refused when something is at `file`, which loses nothing. A `write` that
/// fails leaves no file.
pub(crate) fn create<T, E: From<AgentsWriteError> + From<NotFree>>(
    personal: &Path,
    path: &ItemPath,
    file: &Path,
    passwords: &mut dyn SavedPasswords,
    write: impl FnOnce() -> Result<T, E>,
) -> Result<(T, Cleared), E> {
    let _changing = changing_access();
    match is_free(file) {
        Ok(true) => {}
        Ok(false) => {
            return Err(NotFree::Taken {
                file: file.to_path_buf(),
            }
            .into());
        }
        Err(source) => {
            return Err(NotFree::Io {
                file: file.to_path_buf(),
                source,
            }
            .into());
        }
    }
    let (done, cleared) = clearing(
        personal,
        std::slice::from_ref(path),
        passwords,
        write,
        || !is_free(file).unwrap_or(false),
    )?;
    Ok((
        done,
        cleared
            .into_iter()
            .next()
            .map(|at| at.cleared)
            .unwrap_or_default(),
    ))
}

/// A cluster has no password of its own.
struct NoPassword;

impl SavedPasswords for NoPassword {
    fn remove(&mut self, _: &ConnectionKey) -> LeftPassword {
        LeftPassword::None
    }
    fn put_back(&mut self, _: &ConnectionKey) {}
    fn remove_from_profile(&mut self, _: &str, _: PasswordPlace) -> bool {
        true
    }
}

/// What is at a path of a folder that is read, beside what the configuration lists.
enum AtPath {
    Nothing,
    Something,
    CannotTell,
}

/// Looks for `<id>.toml` under `directory` by its exact name, as the configuration does. A folder
/// that cannot be read, or a link that leads nowhere now, may be hiding it.
fn look_at(directory: &Path, id: &str) -> AtPath {
    if invalid_id(id).is_some() {
        return AtPath::Nothing;
    }
    let mut directory = directory.to_path_buf();
    let mut parts = id.split('/').peekable();
    while let Some(part) = parts.next() {
        let last = parts.peek().is_none();
        let wanted = if last {
            format!("{part}.toml")
        } else {
            part.to_owned()
        };
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return AtPath::Nothing;
            }
            Err(_) => return AtPath::CannotTell,
        };
        let mut found = None;
        for entry in entries {
            let Ok(entry) = entry else {
                return AtPath::CannotTell;
            };
            if entry.file_name() == wanted.as_str() {
                found = Some(entry.file_type());
            }
        }
        match found {
            None => return AtPath::Nothing,
            Some(Err(_)) => return AtPath::CannotTell,
            Some(Ok(kind)) if last => {
                return if kind.is_symlink() {
                    AtPath::CannotTell
                } else if kind.is_dir() {
                    AtPath::Nothing
                } else {
                    AtPath::Something
                };
            }
            // A link to a folder is not followed when the servers are listed either.
            Some(Ok(kind)) if !kind.is_dir() => return AtPath::Nothing,
            Some(Ok(_)) => directory.push(part),
        }
    }
    AtPath::Nothing
}

impl Config {
    /// Saves `server` as the new server `key`, in its layer (ADR-040): refused when something is
    /// already at its path, and starting with none of what an earlier server left there, which
    /// `passwords` and the person's `agents.toml` lose first. In a team folder, by the rules of
    /// [`save_server`](Self::save_server), its snapshot recorded.
    pub fn create_server(
        &self,
        key: &ConnectionKey,
        server: &ServerFile,
        passwords: &mut dyn SavedPasswords,
    ) -> Result<Created, LayerError> {
        self.is_there_to_write(key.folder.as_ref())?;
        valid_id(key.id.as_str())?;
        let file = server_path(&self.servers_dir(key.folder.as_ref()), &key.id);
        let (file, cleared) = create(
            self.personal_folder(),
            &ItemPath::Server(key.clone()),
            &file,
            passwords,
            || self.write_server(key, server, Writing::New),
        )?;
        Ok(Created { file, cleared })
    }

    /// Saves `cluster` as the new cluster entry `key`, as
    /// [`create_server`](Self::create_server) does a server; a cluster has no password.
    pub fn create_cluster(
        &self,
        key: &ClusterKey,
        cluster: &ClusterFile,
    ) -> Result<Created, LayerError> {
        self.is_there_to_write(key.folder.as_ref())?;
        valid_id(&key.id)?;
        let file = server_path(
            &self.clusters_dir(key.folder.as_ref()),
            &crate::ConnectionId::new(key.id.clone()),
        );
        let (file, cleared) = create(
            self.personal_folder(),
            &ItemPath::Cluster(key.clone()),
            &file,
            &mut NoPassword,
            || self.write_cluster(key, cluster, Writing::New),
        )?;
        Ok(Created { file, cleared })
    }

    /// A team folder that can be written, and that is there now: one whose drive went since the
    /// files were loaded has no file at any path.
    fn is_there_to_write(&self, folder: Option<&FolderRoot>) -> Result<(), LayerError> {
        if let Some(root) = folder {
            self.writable(root)?;
            if !root.as_path().join(TEAM_DIR).is_dir() {
                return Err(LayerError::Unreachable(root.clone()));
            }
        }
        Ok(())
    }

    /// The access the person's `agents.toml` gives where there is no server or cluster, one per
    /// path, sorted by it. A file that is there and does not load is a server with a problem, not
    /// in it. Empty while `agents.toml` does not load.
    pub fn access_left(&self) -> Vec<LeftAccess> {
        let AgentsState::Loaded { entries, .. } = self.agents_state() else {
            return Vec::new();
        };
        let mut paths: Vec<ItemPath> = entries
            .iter()
            .filter(|(_, access)| says_something(*access))
            .map(|(target, _)| ItemPath::from(target))
            .collect();
        paths.sort();
        paths.dedup();
        let access = |target| self.agents_state().access(&target);
        paths
            .into_iter()
            .filter_map(|path| {
                let place = self.left_place(&path)?;
                let (own, containers) = match &path {
                    ItemPath::Server(key) => (
                        access(AgentTarget::Server(key.clone())),
                        access(AgentTarget::Containers(key.clone())),
                    ),
                    ItemPath::Cluster(key) => (
                        access(AgentTarget::Cluster(key.clone())),
                        AgentAccess::default(),
                    ),
                };
                Some(LeftAccess {
                    path,
                    access: own,
                    containers,
                    place,
                })
            })
            .collect()
    }

    /// Whether `path` has no server; `None` when it has one.
    fn left_place(&self, path: &ItemPath) -> Option<LeftPlace> {
        if let Some(root) = path.folder()
            && !self.open_layers().contains(root)
        {
            return Some(LeftPlace::Unavailable);
        }
        let (listed, directory) = match path {
            ItemPath::Server(key) => (self.has_server(key), self.servers_dir(path.folder())),
            ItemPath::Cluster(key) => (
                self.cluster_entry(key).is_some(),
                self.clusters_dir(path.folder()),
            ),
        };
        if listed {
            return None;
        }
        match look_at(&directory, path.id()) {
            AtPath::Nothing => Some(LeftPlace::NoServer),
            AtPath::Something => None,
            AtPath::CannotTell => Some(LeftPlace::Unavailable),
        }
    }

    /// Removes what [`access_left`](Self::access_left) showed as `shown`: its entries of
    /// `agents.toml` and the password saved at its path. The files are read again first, and
    /// nothing is removed unless they still say the same: no server is there by now, and the
    /// person was asked about a folder as it is.
    pub fn remove_left_access(
        &self,
        shown: &LeftAccess,
        passwords: &mut dyn SavedPasswords,
    ) -> Result<Cleared, LeftAccessError> {
        let _changing = changing_access();
        let open = open_team_folders(self.personal_folder()).unwrap_or_default();
        let now = Config::load(self.personal_folder(), &open);
        if let AgentsState::Broken(problem) = now.agents_state() {
            return Err(AgentsWriteError::Broken(problem.clone()).into());
        }
        if !now.access_left().contains(shown) {
            return Err(LeftAccessError::ChangedSinceShown);
        }
        // Where the keychain does not tell letter case apart, the password of a server whose name
        // differs only in it is the same one.
        let another = matches!(&shown.path, ItemPath::Server(key) if now.list().iter().any(|there| {
            there.key.folder == key.folder
                && there.key.id.as_str().to_lowercase() == key.id.as_str().to_lowercase()
        }) && shown.place == LeftPlace::NoServer);
        let passwords: &mut dyn SavedPasswords = if another { &mut NoPassword } else { passwords };
        let ((), cleared) = clearing(
            self.personal_folder(),
            std::slice::from_ref(&shown.path),
            passwords,
            || Ok::<(), LeftAccessError>(()),
            || false,
        )?;
        Ok(cleared
            .into_iter()
            .next()
            .map(|at| at.cleared)
            .unwrap_or_default())
    }

    /// Whether accepting the server or cluster `path` of a team folder, which is new in its
    /// review, removes agent access left at its path: the review says so before.
    pub fn accepting_removes_access(&self, path: &ItemPath) -> bool {
        let Some(root) = path.folder() else {
            return false;
        };
        let is_new = self
            .trust_state()
            .folder(root)
            .is_some_and(|trusted| match path {
                ItemPath::Server(key) => {
                    self.server(key).is_some() && !trusted.servers.contains_key(key.id.as_str())
                }
                ItemPath::Cluster(key) => {
                    self.cluster(key).is_some() && !trusted.clusters.contains_key(&key.id)
                }
            });
        let left = |target| says_something(self.agents_state().access(&target));
        is_new
            && match path {
                ItemPath::Server(key) => {
                    left(AgentTarget::Server(key.clone()))
                        || left(AgentTarget::Containers(key.clone()))
                }
                ItemPath::Cluster(key) => left(AgentTarget::Cluster(key.clone())),
            }
    }
}

/// Accepting is refused, recording nothing, when agent access cannot be removed.
impl From<AgentsWriteError> for TrustError {
    fn from(error: AgentsWriteError) -> Self {
        Self::Agents(error)
    }
}
