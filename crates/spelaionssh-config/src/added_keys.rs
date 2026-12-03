//! The key files the person added to the keys page (SSH-163): `ssh/keys.toml` in the personal
//! folder, SpelaionSSH's own file (never a shared one, never a team folder's). Each is a path
//! the person typed: a key the page lists, and may load into an agent, though no server names
//! it. It holds no secret.
//!
//! ```toml
//! schema_version = 1
//!
//! [[key]]
//! path = '~/.ssh/deploy'
//! ```

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::atomic;
use crate::problem::{FileProblem, ProblemKind};

/// The file, under the personal folder.
pub const KEYS_FILE: &str = "ssh/keys.toml";

const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct KeysFile {
    schema_version: u32,
    #[serde(default, rename = "key", skip_serializing_if = "Vec::is_empty")]
    keys: Vec<AddedKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AddedKey {
    path: String,
}

/// Why the list was not changed. The file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum AddedKeysError {
    #[error("{0}; nothing was changed, so as not to write over it")]
    Refused(FileProblem),
    #[error("a key file's path is empty")]
    Empty,
    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
}

fn read(personal: &Path) -> Result<KeysFile, FileProblem> {
    let file = personal.join(KEYS_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(KeysFile {
                schema_version: SCHEMA_VERSION,
                keys: Vec::new(),
            });
        }
        Err(error) => {
            return Err(FileProblem::new(
                &file,
                ProblemKind::Unreadable,
                format!("it could not be read: {error}"),
            ));
        }
    };
    crate::model::check_version(&file, &text)?;
    toml::from_str(&text).map_err(|error| FileProblem::from_toml(&file, &text, &error))
}

/// The key files the person added, as typed (`~/` is the home folder), in the order added.
/// A file that does not load is its problem: nothing of it is listed.
pub fn added_keys(personal: &Path) -> Result<Vec<PathBuf>, FileProblem> {
    Ok(read(personal)?
        .keys
        .into_iter()
        .map(|key| expand(&key.path))
        .collect())
}

fn expand(path: &str) -> PathBuf {
    expand_home(path)
}

/// `path` with a leading `~/` (or `~\`) as the person's home folder; any other path as it is.
pub fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        Some(rest) => {
            crate::folder::home_dir().map_or_else(|| PathBuf::from(path), |home| home.join(rest))
        }
        None => PathBuf::from(path),
    }
}

fn write(personal: &Path, keys: &KeysFile) -> Result<PathBuf, AddedKeysError> {
    let file = personal.join(KEYS_FILE);
    let io_error = |source| AddedKeysError::Io {
        file: file.clone(),
        source,
    };
    let text =
        toml::to_string(keys).map_err(|error| io_error(io::Error::other(error.to_string())))?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(&file, text.as_bytes()).map_err(io_error)?;
    Ok(file)
}

/// Adds `path` to the list (once). Returns the file.
pub fn add_key_file(personal: &Path, path: &str) -> Result<PathBuf, AddedKeysError> {
    let path = path.trim();
    if path.is_empty() {
        return Err(AddedKeysError::Empty);
    }
    let mut keys = read(personal).map_err(AddedKeysError::Refused)?;
    if !keys
        .keys
        .iter()
        .any(|key| expand(&key.path) == expand(path))
    {
        keys.keys.push(AddedKey {
            path: path.to_owned(),
        });
    }
    write(personal, &keys)
}

/// Removes `path` from the list (the key file itself is not touched). Returns the file.
pub fn remove_key_file(personal: &Path, path: &Path) -> Result<PathBuf, AddedKeysError> {
    let mut keys = read(personal).map_err(AddedKeysError::Refused)?;
    keys.keys.retain(|key| expand(&key.path) != path);
    write(personal, &keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_added_stays_listed_once_until_removed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(added_keys(dir.path()).unwrap().is_empty());
        add_key_file(dir.path(), " /keys/deploy ").unwrap();
        add_key_file(dir.path(), "/keys/deploy").unwrap();
        add_key_file(dir.path(), "/keys/other").unwrap();
        // Read again, as after a restart.
        assert_eq!(
            added_keys(dir.path()).unwrap(),
            [PathBuf::from("/keys/deploy"), PathBuf::from("/keys/other")]
        );
        remove_key_file(dir.path(), Path::new("/keys/deploy")).unwrap();
        assert_eq!(
            added_keys(dir.path()).unwrap(),
            [PathBuf::from("/keys/other")]
        );
        assert!(matches!(
            add_key_file(dir.path(), "  "),
            Err(AddedKeysError::Empty)
        ));
    }

    #[test]
    fn a_home_path_is_the_home_folder() {
        let dir = tempfile::tempdir().unwrap();
        add_key_file(dir.path(), "~/.ssh/deploy").unwrap();
        let listed = added_keys(dir.path()).unwrap();
        if let Some(home) = crate::folder::home_dir() {
            assert_eq!(listed, [home.join(".ssh/deploy")]);
        }
    }

    #[test]
    fn a_list_that_does_not_load_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(KEYS_FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "schema_version = 1\n[[key]]\npath = 3\n").unwrap();
        assert!(added_keys(dir.path()).is_err());
        assert!(matches!(
            add_key_file(dir.path(), "/keys/x"),
            Err(AddedKeysError::Refused(_))
        ));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "schema_version = 1\n[[key]]\npath = 3\n"
        );
    }
}
