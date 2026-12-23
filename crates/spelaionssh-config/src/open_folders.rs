//! The team folders the person has open (ADR-014, TEAM-1): SpelaionSSH's own
//! `ssh/team-folders.toml` in the personal folder, where a repository cannot write. Opening a
//! folder trusts nothing: it only lists it (`trust.rs` decides what is used).
//!
//! And the files' fingerprint: what the app compares, a few times a minute, to notice that
//! someone changed a folder (a pull, a share) while it is open, with no watcher of its own (a
//! share's changes reach no watcher).

use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::atomic;
use crate::clusters::CLUSTERS_DIR;
use crate::folder::{SERVERS_DIR, TEAM_DIR};
use crate::model::SCHEMA_VERSION;
use crate::problem::{FileProblem, ProblemReason};
use crate::profiles::TUNNELS_DIR;
use crate::server_figures::SERVER_FIGURES_FILE;
use crate::trust::TRUST_FILE;
use crate::types::CONNECTION_TYPES_FILE;
use crate::vars::USER_FILE;
use crate::{FolderRoot, settings::SETTINGS_FILE};

/// The file of the open team folders, under the personal folder.
pub const OPEN_FOLDERS_FILE: &str = "ssh/team-folders.toml";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenFoldersFile {
    schema_version: u32,
    #[serde(default, rename = "folder", skip_serializing_if = "Vec::is_empty")]
    folders: Vec<OpenFolder>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenFolder {
    /// Its root, canonical: the directory that holds `.spelaion/`.
    root: String,
    /// The person's choice: nothing is saved in it from the app.
    #[serde(default, skip_serializing_if = "is_false")]
    read_only: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// An open team folder, as the person opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTeamFolder {
    pub root: FolderRoot,
    /// Never offered as a place to save, and nothing in it is changed from the app.
    pub read_only: bool,
}

/// The team folders the person has open, with how each was opened. A file that does not load
/// opens none, and is the problem returned.
pub fn open_team_folder_entries(personal: &Path) -> Result<Vec<OpenTeamFolder>, FileProblem> {
    Ok(load(personal)?
        .folders
        .into_iter()
        .map(|folder| OpenTeamFolder {
            root: FolderRoot::new(folder.root),
            read_only: folder.read_only,
        })
        .collect())
}

/// Whether the open team folder `root` is read-only; `None` when it is not open or the list
/// does not load (then nothing is saved in it either).
pub(crate) fn is_read_only(personal: &Path, root: &FolderRoot) -> Option<bool> {
    let text = root.as_path().display().to_string();
    load(personal)
        .ok()?
        .folders
        .into_iter()
        .find(|folder| folder.root == text)
        .map(|folder| folder.read_only)
}

/// Opens an open team folder read-only, or not: the person's choice for that folder.
pub fn set_team_folder_read_only(
    personal: &Path,
    root: &FolderRoot,
    read_only: bool,
) -> Result<(), OpenFolderError> {
    let mut file = load(personal).map_err(OpenFolderError::Refused)?;
    let text = root.as_path().display().to_string();
    let Some(folder) = file.folders.iter_mut().find(|folder| folder.root == text) else {
        return Err(OpenFolderError::NotOpen { root: root.clone() });
    };
    if folder.read_only != read_only {
        folder.read_only = read_only;
        save(personal, &file)?;
    }
    Ok(())
}

/// Why a folder was not opened or closed. The file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum OpenFolderError {
    #[error("{} is not a team folder: it has no `.spelaion` directory", path.display())]
    NotTeamFolder { path: PathBuf },
    #[error("{}: {source}", path.display())]
    Unreachable { path: PathBuf, source: io::Error },
    #[error("{0}; nothing was changed, so as not to write over it")]
    Refused(FileProblem),
    #[error("the team folder {root} is not open")]
    NotOpen { root: FolderRoot },
    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
}

/// The team folders the person has open, in the order they were opened. A file that does not
/// load opens none, and is the problem returned.
pub fn open_team_folders(personal: &Path) -> Result<Vec<FolderRoot>, FileProblem> {
    Ok(load(personal)?
        .folders
        .into_iter()
        .map(|folder| FolderRoot::new(folder.root))
        .collect())
}

/// The root of the team folder at `path`: its canonical path, which must hold a `.spelaion`
/// directory. `path` may also be that `.spelaion` directory.
pub fn team_folder_root(path: &Path) -> Result<FolderRoot, OpenFolderError> {
    let path = if path.file_name().is_some_and(|name| name == TEAM_DIR) {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let canonical = std::fs::canonicalize(path).map_err(|source| OpenFolderError::Unreachable {
        path: path.to_path_buf(),
        source,
    })?;
    let root = plain(canonical);
    if !root.join(TEAM_DIR).is_dir() {
        return Err(OpenFolderError::NotTeamFolder { path: root });
    }
    Ok(FolderRoot::new(root))
}

/// Windows' canonical paths start with `\\?\`; a path on a drive is written without it, as the
/// person and every other program writes it. A share keeps its `\\?\UNC\` form.
pub(crate) fn plain(path: PathBuf) -> PathBuf {
    let mut components = path.components();
    if let Some(Component::Prefix(prefix)) = components.next()
        && let std::path::Prefix::VerbatimDisk(letter) = prefix.kind()
    {
        let mut plain = PathBuf::from(format!("{}:\\", char::from(letter)));
        plain.extend(components.skip_while(|c| matches!(c, Component::RootDir)));
        return plain;
    }
    path
}

/// [`plain`] undone: `path` in the system's full form, as `canonicalize` gives it and SpelaionDB
/// writes it. It is built from the path's parts, so two texts of one path give the same: `/work/a/`
/// finds what `/work/a` does.
pub(crate) fn full(path: &Path) -> PathBuf {
    let mut components = path.components();
    if let Some(Component::Prefix(prefix)) = components.next()
        && let std::path::Prefix::Disk(letter) = prefix.kind()
    {
        let mut full = PathBuf::from(format!(r"\\?\{}:\", char::from(letter)));
        full.extend(components.skip_while(|c| matches!(c, Component::RootDir)));
        return full;
    }
    path.components().collect()
}

/// Opens the team folder at `path`, remembered for the next start; its root. Opening one that
/// is open already changes nothing.
pub fn open_team_folder(personal: &Path, path: &Path) -> Result<FolderRoot, OpenFolderError> {
    let root = team_folder_root(path)?;
    let mut file = load(personal).map_err(OpenFolderError::Refused)?;
    let text = root.as_path().display().to_string();
    if !file.folders.iter().any(|folder| folder.root == text) {
        file.folders.push(OpenFolder {
            root: text,
            read_only: false,
        });
        save(personal, &file)?;
    }
    Ok(root)
}

/// Closes an open team folder: it is listed no more. Its trust is kept, so opening it again
/// asks nothing that was accepted.
pub fn close_team_folder(personal: &Path, root: &FolderRoot) -> Result<(), OpenFolderError> {
    let mut file = load(personal).map_err(OpenFolderError::Refused)?;
    let text = root.as_path().display().to_string();
    let before = file.folders.len();
    file.folders.retain(|folder| folder.root != text);
    if file.folders.len() != before {
        save(personal, &file)?;
    }
    Ok(())
}

/// The list, each folder by the canonical path it has now. The one it was opened by may not be:
/// its letters changed case, or it moved and a link was left there. SpelaionDB names keychain
/// entries by the path of the moment, and trust is of a path, so a folder that has another now is
/// asked about again. One that cannot be reached keeps the path it was opened by.
fn load(personal: &Path) -> Result<OpenFoldersFile, FileProblem> {
    let file = personal.join(OPEN_FOLDERS_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(OpenFoldersFile {
                schema_version: SCHEMA_VERSION,
                folders: Vec::new(),
            });
        }
        Err(error) => {
            return Err(FileProblem::unreadable(&file, &error));
        }
    };
    crate::model::check_version(&file, &text)?;
    let listed: OpenFoldersFile =
        toml::from_str(&text).map_err(|error| FileProblem::from_toml(&file, &text, &error))?;
    let mut folders: Vec<OpenFolder> = Vec::new();
    for OpenFolder { root, read_only } in listed.folders {
        let root = std::fs::canonicalize(&root)
            .map_or(root, |canonical| plain(canonical).display().to_string());
        match folders.iter_mut().find(|folder| folder.root == root) {
            Some(same) => same.read_only |= read_only,
            None => folders.push(OpenFolder { root, read_only }),
        }
    }
    Ok(OpenFoldersFile {
        schema_version: listed.schema_version,
        folders,
    })
}

fn save(personal: &Path, open: &OpenFoldersFile) -> Result<(), OpenFolderError> {
    let file = personal.join(OPEN_FOLDERS_FILE);
    let io_error = |source| OpenFolderError::Io {
        file: file.clone(),
        source,
    };
    let text =
        toml::to_string(open).map_err(|error| io_error(io::Error::other(error.to_string())))?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(&file, text.as_bytes()).map_err(io_error)
}

/// A number that changes when a file of the configuration is added, removed or written: every
/// file the personal folder's connections, profiles, variables, types, settings, trust and
/// open folders are read from, and everything under each open team folder's `.spelaion/`. Only
/// names, sizes and times are read, never a file's text.
pub fn files_fingerprint(personal: &Path, folders: &[FolderRoot]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for dir in [SERVERS_DIR, TUNNELS_DIR, CLUSTERS_DIR] {
        walk(&personal.join(dir), &mut hasher);
    }
    for file in [
        USER_FILE,
        CONNECTION_TYPES_FILE,
        TRUST_FILE,
        OPEN_FOLDERS_FILE,
        SETTINGS_FILE,
        SERVER_FIGURES_FILE,
    ] {
        stamp(&personal.join(file), &mut hasher);
    }
    for root in folders {
        walk(&root.as_path().join(TEAM_DIR), &mut hasher);
    }
    hasher.finish()
}

fn stamp(path: &Path, hasher: &mut DefaultHasher) {
    path.hash(hasher);
    match std::fs::metadata(path) {
        Ok(meta) => {
            meta.len().hash(hasher);
            meta.modified().ok().hash(hasher);
        }
        Err(error) => error.kind().hash(hasher),
    }
}

fn walk(dir: &Path, hasher: &mut DefaultHasher) {
    stamp(dir, hasher);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk(&path, hasher),
            Ok(_) | Err(_) => stamp(&path, hasher),
        }
    }
}

/// The files the configuration was asked for and could not read, until each can be read again
/// (SSH-374). A program that holds a file for a moment (an antivirus, one that synchronises
/// folders) changes neither its size nor its time, so [`files_fingerprint`] is the same once it
/// lets go, and what was read meanwhile would stay without that file.
#[derive(Debug, Default)]
pub struct UnreadFiles(Mutex<BTreeSet<PathBuf>>);

impl UnreadFiles {
    pub const fn new() -> Self {
        Self(Mutex::new(BTreeSet::new()))
    }

    /// Keeps the files that `problems` says could not be read; one that is not valid is only
    /// noticed again once it is written.
    pub fn keep(&self, problems: &[FileProblem]) {
        let unread = problems
            .iter()
            .filter(|problem| {
                matches!(
                    *problem.reason,
                    ProblemReason::CouldNotRead { .. } | ProblemReason::FolderCouldNotRead { .. }
                )
            })
            .map(|problem| problem.file.clone());
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(unread);
    }

    /// Whether any of them can be read now, or is gone: those are kept no longer, and what was
    /// read without them is to be read again.
    pub fn any_readable(&self) -> bool {
        let mut files = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let before = files.len();
        files.retain(|file| !readable_or_gone(file));
        files.len() < before
    }
}

fn readable_or_gone(path: &Path) -> bool {
    let read = if path.is_dir() {
        std::fs::read_dir(path).map(drop)
    } else {
        // As the configuration reads it: one that is not text does not become readable.
        std::fs::read_to_string(path).map(drop)
    };
    match read {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_verbatim_drive_path_is_written_plain_and_a_share_is_kept() {
        assert_eq!(
            plain(PathBuf::from(r"\\?\C:\repos\team")),
            PathBuf::from(r"C:\repos\team")
        );
        assert_eq!(
            plain(PathBuf::from(r"\\?\UNC\server\share\team")),
            PathBuf::from(r"\\?\UNC\server\share\team")
        );
    }

    #[test]
    fn the_full_form_of_a_plain_path_is_the_one_it_came_from() {
        for path in [
            r"\\?\C:\repos\team",
            r"\\?\C:\",
            r"\\?\UNC\server\share\team",
        ] {
            assert_eq!(full(&plain(PathBuf::from(path))), PathBuf::from(path));
        }
    }
}
