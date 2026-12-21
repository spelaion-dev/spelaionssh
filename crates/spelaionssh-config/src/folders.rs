//! Creating, renaming, moving, duplicating and deleting the folders of the connection tree, and
//! editing their defaults (CONN-6, CONN-2, SSH-304), in any layer.
//!
//! A folder is a directory of `servers/`. Everything that names a server inside it by its path
//! follows a move or a rename, or the change is refused before anything is written: the cluster
//! entries of its layer that reach their cluster through one, and what agents may do on it. What
//! lives outside the files (the keychain, the pinned and recent servers, the open tabs) is the
//! core's and the app's to move, from the list of servers a change returns.
//!
//! What this keeps:
//!
//! - A name is one part of a path, by the rules of a server's id, so a folder is never made or
//!   moved outside its `servers/`. No link is followed on the way to it, and a folder that holds
//!   one is not moved or copied: it could lead anywhere, or stop leading where it did.
//! - Nothing is ever merged into, or written over, a folder that holds something.
//! - Agent access (ADR-011) stays with a server only while it is the same one: the same layer,
//!   and the same settings once its new folders' defaults apply. A copy never has it, and
//!   whatever the person's file said of the paths a folder leaves or takes is taken out before
//!   the folder is there.
//! - In a team folder (ADR-014), only one that is open, writable and trusted, and only while all
//!   that is in the folder is as it was trusted. What a move leaves recorded is what was trusted,
//!   at its new path, never what is on disk now.
//! - What the app does not read (a `README.md`) goes with a folder that moves inside its layer,
//!   and is never deleted: otherwise it is left where it is.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::agents::{give_folder_access, take_folder_access};
use crate::clusters::{ClusterState, snapshot_of_cluster};
use crate::config::{snapshot_of_folder, snapshot_of_server, trusted_in_mut};
use crate::folder::{SERVERS_DIR, invalid_folder_path, is_under};
use crate::model::{FOLDER_FILE, FolderFile, parse_folder, parse_server};
use crate::naming::id_from_name;
use crate::save::{self, SaveError};
use crate::trust::{Snapshot, TrustFile, save_trust, snapshot_of};
use crate::{
    AgentTarget, AgentsWriteError, ClusterKey, Config, ConnectionId, ConnectionKey, FileProblem,
    FolderRoot, IdProblem, LayerError,
};

/// A folder of the connection tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TreeFolder {
    /// Its team folder; `None` for the personal one.
    pub layer: Option<FolderRoot>,
    /// Its directory under `servers/`, with `/` between folders; `""` for `servers/` itself,
    /// which is only a place to put folders in.
    pub path: String,
}

impl TreeFolder {
    pub fn personal(path: impl Into<String>) -> Self {
        Self {
            layer: None,
            path: path.into(),
        }
    }

    pub fn in_folder(layer: FolderRoot, path: impl Into<String>) -> Self {
        Self {
            layer: Some(layer),
            path: path.into(),
        }
    }

    fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// The path of the folder it is in: `""` for one at the top.
    fn parent(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(parent, _)| parent)
    }

    fn child(&self, name: &str) -> TreeFolder {
        TreeFolder {
            layer: self.layer.clone(),
            path: if self.path.is_empty() {
                name.to_owned()
            } else {
                format!("{}/{name}", self.path)
            },
        }
    }

    fn holds(&self, key: &ConnectionKey) -> bool {
        key.folder == self.layer && is_under(key.id.as_str(), &self.path)
    }
}

/// How much is in a folder: what deleting it takes with it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FolderContents {
    /// The servers in it and in the folders below, loaded or not.
    pub servers: usize,
    /// The folders below it, at any depth.
    pub folders: usize,
}

/// Where a folder that moved is, and what followed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderMoved {
    pub folder: TreeFolder,
    /// Every server that was in it, and what it is now.
    pub servers: Vec<(ConnectionKey, ConnectionKey)>,
    /// The servers (by their new keys) agents had access to and have no more: their new folders
    /// give them other settings, or they are in another layer. The person turns it on again.
    pub agents_off: Vec<ConnectionKey>,
}

/// Why a folder was not created, changed, moved or deleted. Its files are as they were, except
/// where a variant says otherwise.
#[derive(Debug, thiserror::Error)]
pub enum FolderError {
    #[error(transparent)]
    Layer(#[from] LayerError),
    #[error("`{name}` cannot be a folder's name: {reason}")]
    InvalidName { name: String, reason: IdProblem },
    #[error("there is no folder `{path}`")]
    NotFound { path: String },
    #[error("there is already a folder `{path}`")]
    Taken { path: String },
    #[error("a folder cannot be moved into itself")]
    IntoItself,
    /// A link on the way to the folder, or inside one to move or copy.
    #[error("{}: it is a link, and a folder with one is not changed from here", file.display())]
    Link { file: PathBuf },
    /// Cluster entries reach their cluster through a server inside, by its path.
    #[error(
        "these clusters are reached through a server inside: {}",
        names(clusters)
    )]
    UsedByClusters { clusters: Vec<ClusterKey> },
    /// What agents may do there cannot be told or changed.
    #[error(transparent)]
    Agents(#[from] AgentsWriteError),
    /// It holds something else than the person was told: nothing was deleted.
    #[error("the folder changed since it was shown: look at it again")]
    Changed { now: FolderContents },
}

fn names(clusters: &[ClusterKey]) -> String {
    clusters
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

impl From<SaveError> for FolderError {
    fn from(error: SaveError) -> Self {
        Self::Layer(error.into())
    }
}

impl From<crate::TrustError> for FolderError {
    fn from(error: crate::TrustError) -> Self {
        Self::Layer(error.into())
    }
}

fn io_error(file: &Path) -> impl Fn(io::Error) -> FolderError {
    move |source| {
        FolderError::Layer(LayerError::Io {
            file: file.to_path_buf(),
            source,
        })
    }
}

/// The files of a folder, by their paths under it with `/`.
#[derive(Debug, Default)]
struct Files {
    /// Servers' files, by id under the folder.
    servers: Vec<String>,
    /// The directories with a `_folder.toml` (`""`: the folder itself).
    folder_files: Vec<String>,
    /// Every directory below it that the tree looks inside, each before those in it.
    directories: Vec<String>,
    /// What the app does not read is here too.
    others: bool,
    link: Option<PathBuf>,
}

impl Files {
    fn of(directory: &Path) -> Result<Files, FolderError> {
        let mut files = Files::default();
        files.walk(directory, "")?;
        files.servers.sort();
        files.folder_files.sort();
        Ok(files)
    }

    fn walk(&mut self, directory: &Path, prefix: &str) -> Result<(), FolderError> {
        let failed = io_error(directory);
        for entry in fs::read_dir(directory).map_err(&failed)? {
            let entry = entry.map_err(&failed)?;
            let kind = entry.file_type().map_err(&failed)?;
            if kind.is_symlink() {
                self.link.get_or_insert_with(|| entry.path());
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                self.others = true;
                continue;
            };
            let path = format!("{prefix}{name}");
            if kind.is_dir() {
                if name.starts_with('.') {
                    self.others = true;
                } else {
                    self.directories.push(path.clone());
                    self.walk(&entry.path(), &format!("{path}/"))?;
                }
            } else if name == FOLDER_FILE {
                self.folder_files
                    .push(prefix.trim_end_matches('/').to_owned());
            } else if let Some(id) = path
                .strip_suffix(".toml")
                .filter(|id| crate::invalid_id(id).is_none())
            {
                self.servers.push(id.to_owned());
            } else {
                self.others = true;
            }
        }
        Ok(())
    }

    fn no_links(&self) -> Result<(), FolderError> {
        match &self.link {
            Some(file) => Err(FolderError::Link { file: file.clone() }),
            None => Ok(()),
        }
    }

    /// Nothing at all in it but directories.
    fn is_empty(&self) -> bool {
        self.servers.is_empty()
            && self.folder_files.is_empty()
            && !self.others
            && self.link.is_none()
    }
}

/// One file to write in a new folder, by its path there.
struct Copied {
    path: String,
    bytes: Vec<u8>,
}

/// A copy of a folder's servers and folder files, ready to be written, and their snapshots.
#[derive(Default)]
struct Copy {
    files: Vec<Copied>,
    /// By id under the folder.
    servers: Vec<(String, Snapshot)>,
    /// By path under the folder.
    folder_files: Vec<(String, Snapshot)>,
}

impl Config {
    /// What is in `folder`: its servers and the folders below it, as the tree shows them.
    pub fn folder_contents(&self, folder: &TreeFolder) -> Result<FolderContents, FolderError> {
        self.listed(folder)?;
        let layer = folder.layer.as_ref();
        let servers = self.servers_under(layer, &folder.path);
        let mut folders: BTreeSet<String> = self
            .folder_files_under(layer, &folder.path)
            .into_iter()
            .flat_map(|path| crate::config::folders_above(&ConnectionId::new(format!("{path}/x"))))
            .collect();
        folders.extend(
            servers
                .iter()
                .flat_map(|key| crate::config::folders_above(&key.id)),
        );
        folders.retain(|path| is_under(path, &folder.path) && !path.is_empty());
        Ok(FolderContents {
            servers: servers.len(),
            folders: folders.len(),
        })
    }

    /// The defaults `folder`'s own `_folder.toml` gives, for the editor; none said when it has no
    /// file. One that does not load is refused.
    pub fn folder_defaults(&self, folder: &TreeFolder) -> Result<FolderFile, FolderError> {
        self.listed(folder)?;
        match self.folder_file(folder.layer.as_ref(), &folder.path) {
            None => Ok(FolderFile::new()),
            Some(Ok(file)) => Ok(file.clone()),
            Some(Err(problem)) => Err(SaveError::Refused(problem.clone()).into()),
        }
    }

    /// Saves `defaults` as `folder`'s `_folder.toml`, keeping its comments and order. In a team
    /// folder, only while the file is as it was trusted, and what was written is recorded.
    pub fn save_folder_defaults(
        &self,
        folder: &TreeFolder,
        defaults: &FolderFile,
    ) -> Result<(), FolderError> {
        self.listed(folder)?;
        let mut trust = self.trust_to_write(folder.layer.as_ref())?;
        if let (Some(trust), Some(root)) = (&trust, &folder.layer) {
            self.folder_file_unchanged(trust, root, &folder.path)?;
        }
        let directory = self.directory(folder)?;
        save::save_folder_file(&directory, defaults)?;
        if let (Some(trust), Some(root)) = (&mut trust, &folder.layer) {
            if let Some(trusted) = trusted_in_mut(trust, root) {
                trusted
                    .folder_files
                    .insert(folder.path.clone(), snapshot_of_folder(defaults));
            }
            save_trust(self.personal_folder(), trust)?;
        }
        Ok(())
    }

    /// Creates the folder `name` in `parent`: its directory and a `_folder.toml` that says
    /// nothing yet, which is what makes the tree show it while it is empty.
    pub fn create_folder(
        &self,
        parent: &TreeFolder,
        name: &str,
    ) -> Result<TreeFolder, FolderError> {
        self.is_place(parent)?;
        let folder = named(parent, name)?;
        let mut trust = self.trust_to_write(parent.layer.as_ref())?;
        if parent.path.is_empty() {
            let servers = self.servers_dir(parent.layer.as_ref());
            fs::create_dir_all(&servers).map_err(io_error(&servers))?;
        }
        let into = self.directory(parent)?;
        // A directory the tree does not show (its servers are gone, or only a README is left)
        // becomes the folder, with what it holds.
        let target = match self.sibling(&into, folder.name(), None)? {
            Some(there) => {
                let shown = Files::of(&there)?;
                if !shown.servers.is_empty()
                    || !shown.folder_files.is_empty()
                    || there.file_name() != Some(folder.name().as_ref())
                {
                    return Err(FolderError::Taken { path: folder.path });
                }
                there
            }
            None => {
                let target = into.join(folder.name());
                fs::create_dir(&target).map_err(io_error(&target))?;
                target
            }
        };
        let file = FolderFile::new();
        save::save_folder_file(&target, &file)?;
        if let (Some(trust), Some(root)) = (&mut trust, &folder.layer) {
            if let Some(trusted) = trusted_in_mut(trust, root) {
                trusted
                    .folder_files
                    .insert(folder.path.clone(), snapshot_of_folder(&file));
            }
            save_trust(self.personal_folder(), trust)?;
        }
        Ok(folder)
    }

    /// Renames `folder` to `name`, in the same place: its directory, and the `name` its
    /// `_folder.toml` showed instead, if it had one.
    pub fn rename_folder(
        &self,
        folder: &TreeFolder,
        name: &str,
    ) -> Result<FolderMoved, FolderError> {
        self.listed(folder)?;
        let parent = TreeFolder {
            layer: folder.layer.clone(),
            path: folder.parent().to_owned(),
        };
        self.move_inside(folder, &named(&parent, name)?)
    }

    /// Moves `folder`, with all that is in it, into `parent`, of the same layer or another.
    pub fn move_folder(
        &self,
        folder: &TreeFolder,
        parent: &TreeFolder,
    ) -> Result<FolderMoved, FolderError> {
        self.listed(folder)?;
        self.is_place(parent)?;
        let to = named(parent, folder.name())?;
        if folder.layer != to.layer {
            return self.move_across(folder, &to);
        }
        if parent.path == folder.path || is_under(&parent.path, &folder.path) {
            return Err(FolderError::IntoItself);
        }
        self.move_inside(folder, &to)
    }

    /// Copies `folder`, its servers and the folders below it with their defaults, beside it,
    /// under `name` or the first name after it that is free. Agents get no access to the copies.
    pub fn duplicate_folder(
        &self,
        folder: &TreeFolder,
        name: &str,
    ) -> Result<(TreeFolder, Vec<ConnectionKey>), FolderError> {
        self.listed(folder)?;
        let mut trust = self.trust_to_write(folder.layer.as_ref())?;
        let source = self.directory(folder)?;
        let files = Files::of(&source)?;
        files.no_links()?;
        let mut copy = self.copy_of(folder, &source, &files, trust.as_ref(), trust.is_some())?;
        copy.rename(name.trim());
        let into = source.parent().unwrap_or(&source).to_path_buf();
        let base = id_from_name(name);
        let mut last = base.clone();
        let mut n = 2u32;
        while invalid_folder_path(&last).is_some() || self.sibling(&into, &last, None)?.is_some() {
            last = format!("{base}-{n}");
            n += 1;
        }
        let to = TreeFolder {
            layer: folder.layer.clone(),
            path: folder.parent().to_owned(),
        }
        .child(&last);
        // Nothing the person's file still said of those paths reaches the copies.
        take_folder_access(self.personal_folder(), &[(to.layer.as_ref(), &to.path)])?;
        write_new(&into.join(&last), &copy.files)?;
        if let Some(trust) = &mut trust {
            copy.record(trust, &to);
            save_trust(self.personal_folder(), trust)?;
        }
        let servers = files
            .servers
            .iter()
            .map(|id| ConnectionKey {
                folder: to.layer.clone(),
                id: ConnectionId::new(format!("{}/{id}", to.path)),
            })
            .collect();
        Ok((to, servers))
    }

    /// Deletes `folder`: the servers in it and in the folders below, and their `_folder.toml`
    /// files; what the app does not read stays, with the directories it is in. `shown` is what
    /// the person was told goes with it: refused, deleting nothing, when it is not what is there
    /// now. Refused too, naming them, when a cluster outside is reached through a server inside.
    /// Returns the servers deleted.
    pub fn delete_folder(
        &self,
        folder: &TreeFolder,
        shown: FolderContents,
    ) -> Result<Vec<ConnectionKey>, FolderError> {
        let now = self.folder_contents(folder)?;
        if now != shown {
            return Err(FolderError::Changed { now });
        }
        let mut trust = self.trust_to_write(folder.layer.as_ref())?;
        if let (Some(trust), Some(root)) = (&trust, &folder.layer) {
            self.everything_unchanged(trust, root, &folder.path)?;
        }
        self.not_used_by_clusters(folder)?;
        let directory = self.directory(folder)?;
        let files = Files::of(&directory)?;
        // What appeared since the configuration was loaded was not shown either.
        if files.servers.len() != now.servers {
            return Err(FolderError::Changed {
                now: FolderContents {
                    servers: files.servers.len(),
                    ..now
                },
            });
        }
        take_folder_access(
            self.personal_folder(),
            &[(folder.layer.as_ref(), &folder.path)],
        )?;
        let removed = remove(&directory, &files);
        let gone: Vec<ConnectionKey> = files
            .servers
            .iter()
            .map(|id| ConnectionKey {
                folder: folder.layer.clone(),
                id: ConnectionId::new(format!("{}/{id}", folder.path)),
            })
            .collect();
        if let Some(trust) = &mut trust {
            // Those that could not be deleted are still there, as they were trusted.
            forget(trust, folder, &|path| !directory_has(&directory, path));
            save_trust(self.personal_folder(), trust)?;
        }
        removed?;
        Ok(gone)
    }

    /// A folder the tree shows, by its exact path: every change starts from one.
    fn listed(&self, folder: &TreeFolder) -> Result<(), FolderError> {
        let layer = folder.layer.as_ref();
        if let Some(root) = layer
            && self.is_unreachable(root)
        {
            return Err(LayerError::Unreachable(root.clone()).into());
        }
        let shown = !folder.path.is_empty()
            && (!self.folder_files_under(layer, &folder.path).is_empty()
                || !self.servers_under(layer, &folder.path).is_empty());
        if shown {
            Ok(())
        } else {
            Err(FolderError::NotFound {
                path: folder.path.clone(),
            })
        }
    }

    /// A place a folder can be put in: a layer's top, or a folder the tree shows.
    fn is_place(&self, parent: &TreeFolder) -> Result<(), FolderError> {
        if parent.path.is_empty() {
            return Ok(());
        }
        self.listed(parent)
    }

    /// The trust file to record a change in, when `layer` is a team folder that can be changed;
    /// `None` for the personal one.
    fn trust_to_write(&self, layer: Option<&FolderRoot>) -> Result<Option<TrustFile>, FolderError> {
        Ok(match layer {
            Some(root) => Some(self.writable(root)?),
            None => None,
        })
    }

    /// The directory of a folder, following no link below its `servers/`.
    fn directory(&self, folder: &TreeFolder) -> Result<PathBuf, FolderError> {
        let mut directory = self.servers_dir(folder.layer.as_ref());
        for part in folder.path.split('/').filter(|part| !part.is_empty()) {
            directory.push(part);
            let kind = match fs::symlink_metadata(&directory) {
                Ok(meta) => meta.file_type(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(FolderError::NotFound {
                        path: folder.path.clone(),
                    });
                }
                Err(error) => return Err(io_error(&directory)(error)),
            };
            if kind.is_symlink() {
                return Err(FolderError::Link { file: directory });
            }
            // `..` and the like never name a folder the tree shows; this is the last word.
            if !kind.is_dir() || part == ".." || part == "." {
                return Err(FolderError::NotFound {
                    path: folder.path.clone(),
                });
            }
        }
        Ok(directory)
    }

    /// What is in the directory `into` under `name`, letter case aside (as Windows and macOS
    /// compare names), other than `own`: a folder being renamed is not in its own way.
    fn sibling(
        &self,
        into: &Path,
        name: &str,
        own: Option<&str>,
    ) -> Result<Option<PathBuf>, FolderError> {
        let failed = io_error(into);
        let wanted = name.to_lowercase();
        for entry in fs::read_dir(into).map_err(&failed)? {
            let entry = entry.map_err(&failed)?;
            let there = entry.file_name();
            let Some(there) = there.to_str() else {
                continue;
            };
            if there.to_lowercase() == wanted && Some(there) != own {
                let kind = entry.file_type().map_err(&failed)?;
                if !kind.is_dir() {
                    return Err(FolderError::Taken { path: name.into() });
                }
                return Ok(Some(entry.path()));
            }
        }
        Ok(None)
    }

    /// Makes sure nothing is at `to` in the directory `into`. A directory left there with
    /// nothing in it, which the tree does not show, is removed; anything else is in the way.
    fn make_free(
        &self,
        into: &Path,
        to: &TreeFolder,
        own: Option<&str>,
    ) -> Result<PathBuf, FolderError> {
        if let Some(there) = self.sibling(into, to.name(), own)? {
            let files = Files::of(&there)?;
            if !files.is_empty() {
                return Err(FolderError::Taken {
                    path: to.path.clone(),
                });
            }
            remove_directories(&there, &files);
            if there.exists() {
                return Err(FolderError::Taken {
                    path: to.path.clone(),
                });
            }
        }
        Ok(into.join(to.name()))
    }

    /// The cluster entries of `folder`'s layer reached through a server inside it, with the
    /// server each names. One whose file does not load counts by what its `server` says.
    fn clusters_through(
        &self,
        folder: &TreeFolder,
    ) -> Vec<(ClusterKey, String, Option<FileProblem>)> {
        self.cluster_entries()
            .iter()
            .filter(|entry| entry.key.folder == folder.layer)
            .filter_map(|entry| {
                let (server, problem) = match &entry.state {
                    ClusterState::Loaded(cluster) => (cluster.server.clone()?, None),
                    ClusterState::Broken(problem) => {
                        let text = fs::read_to_string(&entry.file).ok()?;
                        let table: toml::Table = toml::from_str(&text).ok()?;
                        let server = table.get("server")?.as_str()?.to_owned();
                        (server, Some(problem.clone()))
                    }
                    ClusterState::Unreachable => return None,
                };
                let server = server.trim().to_owned();
                is_under(&server, &folder.path).then(|| (entry.key.clone(), server, problem))
            })
            .collect()
    }

    fn not_used_by_clusters(&self, folder: &TreeFolder) -> Result<(), FolderError> {
        let clusters: Vec<ClusterKey> = self
            .clusters_through(folder)
            .into_iter()
            .map(|(key, ..)| key)
            .collect();
        if clusters.is_empty() {
            Ok(())
        } else {
            Err(FolderError::UsedByClusters { clusters })
        }
    }

    /// What a server is once its folders' defaults apply, but for what is only for people to
    /// read: how a move tells whether it is still the server the person let agents use. `None`
    /// when it, or a folder file above it, does not load.
    fn settings_of(&self, key: &ConnectionKey) -> Option<Snapshot> {
        let inherited = self.inherited(key).ok()?;
        Some(snapshot_of(
            inherited.server(),
            &["name", "description", "tags", "schema_version"],
        ))
    }

    /// Whether agents may do something on the server `key`, or in its containers.
    fn open_to_agents(&self, key: &ConnectionKey) -> bool {
        let on = |target| self.agents_state().access(&target).any();
        on(AgentTarget::Server(key.clone())) || on(AgentTarget::Containers(key.clone()))
    }

    /// Moves `from` to `to` in the same layer: the directory renamed, whole.
    fn move_inside(&self, from: &TreeFolder, to: &TreeFolder) -> Result<FolderMoved, FolderError> {
        let mut trust = self.trust_to_write(from.layer.as_ref())?;
        if let (Some(trust), Some(root)) = (&trust, &from.layer) {
            self.everything_unchanged(trust, root, &from.path)?;
        }
        let source = self.directory(from)?;
        Files::of(&source)?.no_links()?;
        let into = self.directory(&TreeFolder {
            layer: to.layer.clone(),
            path: to.parent().to_owned(),
        })?;
        let same_place = from.parent() == to.parent();
        let clusters = self.clusters_through(from);
        for (key, _, problem) in &clusters {
            if let Some(problem) = problem {
                return Err(SaveError::Refused(problem.clone()).into());
            }
            if let Some(trust) = &trust {
                self.cluster_unchanged(trust, key)?;
            }
        }
        let own = same_place.then(|| from.name());
        let target = if from.path == to.path {
            source.clone()
        } else {
            self.make_free(&into, to, own)?
        };

        let servers: Vec<(ConnectionKey, ConnectionKey)> = self
            .servers_under(from.layer.as_ref(), &from.path)
            .into_iter()
            .map(|key| {
                let id = moved_path(key.id.as_str(), &from.path, &to.path);
                let now = ConnectionKey {
                    folder: key.folder.clone(),
                    id: ConnectionId::new(id),
                };
                (key, now)
            })
            .collect();

        // From here on, whatever fails is undone. Access goes first and comes back last.
        let access = take_folder_access(
            self.personal_folder(),
            &[
                (from.layer.as_ref(), &from.path),
                (to.layer.as_ref(), &to.path),
            ],
        )?;
        let mut undo = Undo::default();
        let done = (|| -> Result<(), FolderError> {
            if source != target {
                fs::rename(&source, &target).map_err(io_error(&source))?;
                undo.renamed = Some((target.clone(), source.clone()));
            }
            if same_place {
                clear_shown_name(&target, &mut undo)?;
            }
            for (key, server, _) in &clusters {
                let Some(entry) = self.cluster_entry(key) else {
                    continue;
                };
                let ClusterState::Loaded(cluster) = &entry.state else {
                    continue;
                };
                let mut cluster = (**cluster).clone();
                cluster.server = Some(moved_path(server, &from.path, &to.path));
                undo.remember(&entry.file)?;
                save::save_cluster(&self.clusters_dir(key.folder.as_ref()), &key.id, &cluster)?;
                if let (Some(trust), Some(root)) = (&mut trust, &key.folder)
                    && let Some(trusted) = trusted_in_mut(trust, root)
                {
                    trusted
                        .clusters
                        .insert(key.id.clone(), snapshot_of_cluster(&cluster));
                }
            }
            if let (Some(trust), Some(root)) = (&mut trust, &from.layer) {
                if let Some(trusted) = trusted_in_mut(trust, root) {
                    rename_keys(&mut trusted.servers, &from.path, &to.path);
                    rename_keys(&mut trusted.folder_files, &from.path, &to.path);
                }
                save_trust(self.personal_folder(), trust)?;
            }
            Ok(())
        })();
        if let Err(error) = done {
            let back = undo.run();
            if let Some(access) = access.filter(|_| back) {
                // Every server is where it was, and so is what agents may do on it.
                let _ = give_folder_access(self.personal_folder(), &access, &|key| {
                    (from.holds(key) || !to.holds(key)).then(|| key.id.clone())
                });
            }
            return Err(error);
        }

        let mut agents_off = Vec::new();
        if let Some(access) = access {
            // The same place gives the same defaults; another one is read to see what it gives.
            let now =
                (!same_place).then(|| Config::load(self.personal_folder(), &self.open_layers()));
            let same = |before: &ConnectionKey, after: &ConnectionKey| match &now {
                None => true,
                Some(now) => {
                    let settings = self.settings_of(before);
                    settings.is_some() && settings == now.settings_of(after)
                }
            };
            let kept: Vec<&(ConnectionKey, ConnectionKey)> = servers
                .iter()
                .filter(|(before, after)| {
                    let same = same(before, after);
                    if !same && self.open_to_agents(before) {
                        agents_off.push(after.clone());
                    }
                    same
                })
                .collect();
            give_folder_access(self.personal_folder(), &access, &|key| {
                if !from.holds(key) && !to.holds(key) {
                    return Some(key.id.clone());
                }
                kept.iter()
                    .find(|(before, _)| before == key)
                    .map(|(_, after)| after.id.clone())
            })?;
        }
        Ok(FolderMoved {
            folder: to.clone(),
            servers,
            agents_off,
        })
    }

    /// Moves `from` to `to` in another layer: its servers and folder files copied there, then
    /// deleted here. Agents have no access to them afterwards: a team folder's server is the
    /// team's, and a personal one the person's.
    fn move_across(&self, from: &TreeFolder, to: &TreeFolder) -> Result<FolderMoved, FolderError> {
        // One trust file for both: the source's is checked, the target's (or it) written.
        let source_trust = self.trust_to_write(from.layer.as_ref())?;
        let target_trust = self.trust_to_write(to.layer.as_ref())?;
        if let (Some(trust), Some(root)) = (&source_trust, &from.layer) {
            self.everything_unchanged(trust, root, &from.path)?;
        }
        self.not_used_by_clusters(from)?;
        let source = self.directory(from)?;
        let files = Files::of(&source)?;
        files.no_links()?;
        let copy = self.copy_of(
            from,
            &source,
            &files,
            source_trust.as_ref(),
            to.layer.is_some(),
        )?;
        if to.parent().is_empty() {
            let servers = self.servers_dir(to.layer.as_ref());
            fs::create_dir_all(&servers).map_err(io_error(&servers))?;
        }
        let into = self.directory(&TreeFolder {
            layer: to.layer.clone(),
            path: to.parent().to_owned(),
        })?;
        let target = self.make_free(&into, to, None)?;
        let servers: Vec<(ConnectionKey, ConnectionKey)> = files
            .servers
            .iter()
            .map(|id| {
                let key = |folder: &TreeFolder| ConnectionKey {
                    folder: folder.layer.clone(),
                    id: ConnectionId::new(format!("{}/{id}", folder.path)),
                };
                (key(from), key(to))
            })
            .collect();
        let agents_off = servers
            .iter()
            .filter(|(before, _)| self.open_to_agents(before))
            .map(|(_, after)| after.clone())
            .collect();
        take_folder_access(
            self.personal_folder(),
            &[
                (from.layer.as_ref(), &from.path),
                (to.layer.as_ref(), &to.path),
            ],
        )?;
        write_new(&target, &copy.files)?;
        if let Err(error) = remove(&source, &files) {
            // Both hold servers now, each its own file: the copy goes, unless something of the
            // folder is already only there.
            if files
                .servers
                .iter()
                .all(|id| directory_has(&source, &format!("{id}.toml")))
            {
                let _ = remove(&target, &files);
            }
            return Err(error);
        }
        if let Some(mut trust) = target_trust.or(source_trust) {
            forget(&mut trust, from, &|_| true);
            copy.record(&mut trust, to);
            save_trust(self.personal_folder(), &trust)?;
        }
        Ok(FolderMoved {
            folder: to.clone(),
            servers,
            agents_off,
        })
    }

    /// Reads `folder`'s files to copy them. Into a team folder (`must_load`) only files that
    /// load: their snapshots are what is recorded. Out of one, only what was trusted: `trust`
    /// says what each was, and one that changed since is reviewed first.
    fn copy_of(
        &self,
        folder: &TreeFolder,
        directory: &Path,
        files: &Files,
        trust: Option<&TrustFile>,
        must_load: bool,
    ) -> Result<Copy, FolderError> {
        if let (Some(trust), Some(root)) = (trust, &folder.layer) {
            self.everything_unchanged(trust, root, &folder.path)?;
        }
        let mut trust = trust.cloned();
        let trusted = match (&mut trust, &folder.layer) {
            (Some(trust), Some(root)) => trusted_in_mut(trust, root).map(|folder| &*folder),
            _ => None,
        };
        let full = |path: &str| {
            if path.is_empty() {
                folder.path.clone()
            } else {
                format!("{}/{path}", folder.path)
            }
        };
        let changed = |path: String| {
            FolderError::Layer(LayerError::NeedsReview {
                item: format!("{SERVERS_DIR}/{path}"),
            })
        };
        let read = |path: &str| {
            let file = joined(directory, path);
            fs::read(&file)
                .map_err(io_error(&file))
                .map(|bytes| (file, bytes))
        };
        let mut copy = Copy::default();
        for id in &files.servers {
            let path = format!("{id}.toml");
            let (file, bytes) = read(&path)?;
            let snapshot = loaded(&file, &bytes, parse_server).map(|s| snapshot_of_server(&s));
            if let Some(trusted) = trusted
                && trusted.servers.get(&full(id)) != snapshot.as_ref().ok()
            {
                return Err(changed(full(&path)));
            }
            match snapshot {
                Ok(snapshot) => copy.servers.push((id.clone(), snapshot)),
                Err(problem) if must_load => return Err(SaveError::Refused(problem).into()),
                Err(_) => {}
            }
            copy.files.push(Copied { path, bytes });
        }
        for below in &files.folder_files {
            let path = if below.is_empty() {
                FOLDER_FILE.to_owned()
            } else {
                format!("{below}/{FOLDER_FILE}")
            };
            let (file, bytes) = read(&path)?;
            let snapshot = loaded(&file, &bytes, parse_folder).map(|f| snapshot_of_folder(&f));
            if let Some(trusted) = trusted
                && trusted.folder_files.get(&full(below)) != snapshot.as_ref().ok()
            {
                return Err(changed(full(&path)));
            }
            match snapshot {
                Ok(snapshot) => copy.folder_files.push((below.clone(), snapshot)),
                Err(problem) if must_load => return Err(SaveError::Refused(problem).into()),
                Err(_) => {}
            }
            copy.files.push(Copied { path, bytes });
        }
        Ok(copy)
    }
}

impl Copy {
    /// Records the copy's snapshots as `to`'s, when it is a team folder's.
    fn record(&self, trust: &mut TrustFile, to: &TreeFolder) {
        let Some(trusted) = to
            .layer
            .as_ref()
            .and_then(|root| trusted_in_mut(trust, root))
        else {
            return;
        };
        for (id, snapshot) in &self.servers {
            trusted
                .servers
                .insert(format!("{}/{id}", to.path), snapshot.clone());
        }
        for (path, snapshot) in &self.folder_files {
            let path = if path.is_empty() {
                to.path.clone()
            } else {
                format!("{}/{path}", to.path)
            };
            trusted.folder_files.insert(path, snapshot.clone());
        }
    }

    /// Shows the copy as `name` when the folder's own file gave the original one: two folders
    /// with the same name could not be told apart.
    fn rename(&mut self, name: &str) {
        for file in self
            .files
            .iter_mut()
            .filter(|file| file.path == FOLDER_FILE)
        {
            if let Some(text) = with_shown_name(&file.bytes, Some(name)) {
                file.bytes = text.into_bytes();
            }
        }
    }
}

/// What a move did, to undo it when a later step fails.
#[derive(Default)]
struct Undo {
    /// The directory as it is now, and as it was.
    renamed: Option<(PathBuf, PathBuf)>,
    /// Files changed, with what they held.
    files: Vec<(PathBuf, Vec<u8>)>,
}

impl Undo {
    fn remember(&mut self, file: &Path) -> Result<(), FolderError> {
        let bytes = fs::read(file).map_err(io_error(file))?;
        self.files.push((file.to_path_buf(), bytes));
        Ok(())
    }

    /// Whether everything is as it was.
    fn run(self) -> bool {
        let mut back = true;
        for (file, bytes) in self.files.into_iter().rev() {
            back &= crate::atomic::replace(&file, &bytes).is_ok();
        }
        if let Some((now, before)) = self.renamed {
            back &= fs::rename(now, before).is_ok();
        }
        back
    }
}

/// The folder `name` of `parent`, when it can be one: one part, never a path.
fn named(parent: &TreeFolder, name: &str) -> Result<TreeFolder, FolderError> {
    let name = name.trim();
    let reason = if name.contains('/') {
        Some(IdProblem::BadCharacter)
    } else {
        invalid_folder_path(name)
    };
    match reason {
        Some(reason) => Err(FolderError::InvalidName {
            name: name.to_owned(),
            reason,
        }),
        None => Ok(parent.child(name)),
    }
}

/// `path`, inside `from`, where it is once `from` is `to`.
fn moved_path(path: &str, from: &str, to: &str) -> String {
    match path.strip_prefix(from) {
        Some(rest) => format!("{to}{rest}"),
        None => path.to_owned(),
    }
}

/// `path`, with `/`, under `directory`.
fn joined(directory: &Path, path: &str) -> PathBuf {
    path.split('/')
        .filter(|part| !part.is_empty())
        .fold(directory.to_path_buf(), |full, part| full.join(part))
}

fn directory_has(directory: &Path, path: &str) -> bool {
    fs::symlink_metadata(joined(directory, path)).is_ok()
}

fn loaded<T>(
    file: &Path,
    bytes: &[u8],
    parse: fn(&Path, &str) -> Result<T, FileProblem>,
) -> Result<T, FileProblem> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        FileProblem::unreadable(file, &io::Error::new(io::ErrorKind::InvalidData, error))
    })?;
    parse(file, text)
}

/// Renames the snapshots of `from` and what is inside it to `to`: what was trusted, as it was.
fn rename_keys(snapshots: &mut std::collections::BTreeMap<String, Snapshot>, from: &str, to: &str) {
    let inside: Vec<String> = snapshots
        .keys()
        .filter(|path| *path == from || is_under(path, from))
        .cloned()
        .collect();
    let moved: Vec<(String, Snapshot)> = inside
        .iter()
        .filter_map(|path| Some((moved_path(path, from, to), snapshots.remove(path)?)))
        .collect();
    snapshots.extend(moved);
}

/// Takes out of `trust` the snapshots of what was in `folder`, those whose file (its path under
/// the folder) is `gone`.
fn forget(trust: &mut TrustFile, folder: &TreeFolder, gone: &dyn Fn(&str) -> bool) {
    let Some(trusted) = folder
        .layer
        .as_ref()
        .and_then(|root| trusted_in_mut(trust, root))
    else {
        return;
    };
    let under = |path: &str| path[folder.path.len()..].trim_start_matches('/').to_owned();
    trusted
        .servers
        .retain(|id, _| !is_under(id, &folder.path) || !gone(&format!("{}.toml", under(id))));
    trusted.folder_files.retain(|path, _| {
        (*path != folder.path && !is_under(path, &folder.path))
            || !gone(&format!("{}/{FOLDER_FILE}", under(path)))
    });
}

/// A `_folder.toml` that shows `name` where it showed another, or its directory's (`None`);
/// `None` when it showed none, or does not load.
fn with_shown_name(bytes: &[u8], name: Option<&str>) -> Option<String> {
    let mut document: toml_edit::DocumentMut = std::str::from_utf8(bytes).ok()?.parse().ok()?;
    if !document.contains_key("name") {
        return None;
    }
    match name {
        Some(name) => {
            let value = document.get_mut("name")?.as_value_mut()?;
            let decor = value.decor().clone();
            *value = toml_edit::Value::from(name);
            *value.decor_mut() = decor;
        }
        None => {
            document.remove("name");
        }
    }
    Some(document.to_string())
}

/// Takes the `name` out of a renamed folder's file, so the tree shows the one just given.
fn clear_shown_name(directory: &Path, undo: &mut Undo) -> Result<(), FolderError> {
    let file = directory.join(FOLDER_FILE);
    let bytes = match fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io_error(&file)(error)),
    };
    if let Some(text) = with_shown_name(&bytes, None) {
        // Undone where the directory was, which is put back after its files.
        undo.files.push((file.clone(), bytes));
        crate::atomic::replace(&file, text.as_bytes()).map_err(io_error(&file))?;
    }
    Ok(())
}

/// Writes `files` as the new folder `target`, all of it or nothing: into a directory beside it
/// that the tree leaves out, then renamed.
fn write_new(target: &Path, files: &[Copied]) -> Result<(), FolderError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let failed = io_error(target);
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let temporary = target.with_file_name(format!(
        ".{name}.{}-{}.spelaion-tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&temporary).map_err(&failed)?;
    let written = (|| -> io::Result<()> {
        for file in files {
            let path = joined(&temporary, &file.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = fs::File::create_new(&path)?;
            out.write_all(&file.bytes)?;
            out.sync_all()?;
        }
        fs::rename(&temporary, target)
    })();
    written.map_err(|error| {
        // Only what was just written there, by this call.
        let _ = fs::remove_dir_all(&temporary);
        failed(error)
    })
}

/// Deletes the servers and folder files of `directory`, then the directories left with nothing
/// in them.
fn remove(directory: &Path, files: &Files) -> Result<(), FolderError> {
    let servers = files.servers.iter().map(|id| format!("{id}.toml"));
    let folder_files = files
        .folder_files
        .iter()
        .map(|below| format!("{below}/{FOLDER_FILE}"));
    for path in servers.chain(folder_files) {
        let file = joined(directory, &path);
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(&file)(error)),
        }
    }
    remove_directories(directory, files);
    Ok(())
}

/// Removes `directory` and those below it that hold nothing: one with a file in it stays.
fn remove_directories(directory: &Path, files: &Files) {
    for below in files.directories.iter().rev() {
        let _ = fs::remove_dir(joined(directory, below));
    }
    let _ = fs::remove_dir(directory);
}
