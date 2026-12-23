//! Trust of team folders, pinned to content (ADR-014, ADR-017): SpelaionSSH's own
//! `ssh/trusted-folders.toml` in the personal folder, where a repository cannot write.
//!
//! Trusting a folder records a snapshot of every server and every `_folder.toml` (every field
//! but the display name and the description), every network profile, every cluster entry
//! (SSH-102), every snippet (ADR-031: its name included, its description aside), `known_hosts`
//! entry by entry, and the environment types' safeguards (not their looks). Before a team
//! server is
//! resolved, it, every `_folder.toml` above it, its network profile and the environment types
//! are compared with their snapshots: a change, or an item that is new, is returned field by
//! field and nothing of the server is resolved. Accepting records the new snapshots of what that
//! server's review covered, and only that.
//!
//! A snapshot is the item as its file says it, flattened into `field = value` pairs, each value
//! written as TOML. It holds no secret: a file holds none (a password is a reference), and what is
//! written in place of a reference is not copied. How two are compared is `spelaion-files`'
//! (ADR-043); how one is taken, which items there are and this file are here.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
pub(crate) use spelaion_files::known_hosts::{
    known_hosts_changes, known_hosts_entries, trusted_text,
};
use spelaion_files::reference::shown_reference;
pub(crate) use spelaion_files::trust::{Snapshot, changes};

use crate::FolderRoot;
use crate::atomic;
use crate::model::SCHEMA_VERSION;
use crate::problem::FileProblem;

/// The file of trust, under the personal folder.
pub const TRUST_FILE: &str = "ssh/trusted-folders.toml";

/// `ssh/trusted-folders.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrustFile {
    pub schema_version: u32,
    #[serde(default, rename = "folder", skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<TrustedFolder>,
}

/// A trusted team folder and what it looked like when trusted (or reviewed).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrustedFolder {
    /// The folder's root as the app opened it (its canonical path).
    pub root: String,
    /// By id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub servers: BTreeMap<String, Snapshot>,
    /// By directory under `servers/` (`""` for `servers/` itself).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_files: BTreeMap<String, Snapshot>,
    /// By name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, Snapshot>,
    /// By id under `clusters/` (SSH-102).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub clusters: BTreeMap<String, Snapshot>,
    /// By id under `snippets/` (ADR-031): every field but the description, the name included.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub snippets: BTreeMap<String, Snapshot>,
    /// The safeguards of `connection-types.toml`; absent when it has no file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_types: Option<Snapshot>,
    /// The entries of `known_hosts`, one per line as written; absent when it has no file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_hosts: Option<Vec<String>>,
}

/// The trust file as loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TrustState {
    Loaded(TrustFile),
    /// It does not load: no team folder is trusted until it does, and nothing is written over
    /// it.
    Broken(FileProblem),
}

impl TrustState {
    pub(crate) fn folder(&self, root: &FolderRoot) -> Option<&TrustedFolder> {
        match self {
            TrustState::Loaded(file) => file
                .folders
                .iter()
                .find(|folder| folder.root == root.as_path().display().to_string()),
            TrustState::Broken(_) => None,
        }
    }
}

pub(crate) fn load_trust(personal: &Path) -> TrustState {
    let file = personal.join(TRUST_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return TrustState::Loaded(TrustFile {
                schema_version: SCHEMA_VERSION,
                folders: Vec::new(),
            });
        }
        Err(error) => {
            return TrustState::Broken(FileProblem::unreadable(&file, &error));
        }
    };
    if let Err(problem) = crate::model::check_version(&file, &text) {
        return TrustState::Broken(problem);
    }
    match toml::from_str(&text) {
        Ok(trust) => TrustState::Loaded(trust),
        Err(error) => TrustState::Broken(FileProblem::from_toml(&file, &text, &error)),
    }
}

/// Why trust was not recorded. The file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum TrustError {
    #[error("{0}; nothing was trusted, so as not to write over it")]
    Refused(FileProblem),
    #[error("the folder {0} is not open")]
    NotOpen(FolderRoot),
    #[error("the folder {0} is not trusted yet: trust it first")]
    NotTrusted(FolderRoot),
    /// An item accepted is no longer as the person was shown it: nothing was recorded.
    #[error("{item} is not as it was shown any more: review it again")]
    ChangedSinceShown { item: String },
    /// What is new would start with agent access left at its path, which was not removed.
    #[error(
        "agent access left by an earlier server at the same path could not be removed, so nothing \
         was accepted: {0}"
    )]
    Agents(#[source] crate::AgentsWriteError),
    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
}

/// Writes `trust` to the personal folder, whole and atomically.
pub(crate) fn save_trust(personal: &Path, trust: &TrustFile) -> Result<PathBuf, TrustError> {
    let file = personal.join(TRUST_FILE);
    let io_error = |source| TrustError::Io {
        file: file.clone(),
        source,
    };
    let text =
        toml::to_string(trust).map_err(|error| io_error(io::Error::other(error.to_string())))?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(&file, text.as_bytes()).map_err(io_error)?;
    Ok(file)
}

/// `value` flattened into `field = value` pairs, tables into dotted fields, leaving out the
/// top-level fields in `skip`. What is written as TOML here is what `ssh/trusted-folders.toml` has
/// had since it exists: a different text would ask for the review of every folder already trusted.
pub(crate) fn snapshot_of(value: &impl Serialize, skip: &[&str]) -> Snapshot {
    let mut snapshot = Snapshot::new();
    if let Ok(toml::Value::Table(table)) = toml::Value::try_from(value) {
        for (key, value) in table {
            if !skip.contains(&key.as_str()) {
                flatten(&key, &key, value, &mut snapshot);
            }
        }
    }
    snapshot
}

/// `prefix` is the field's whole name, and `name` its last key.
fn flatten(prefix: &str, name: &str, value: toml::Value, into: &mut Snapshot) {
    match value {
        toml::Value::Table(mut table) => {
            // `password = { secret = "…" }`: a password written there by mistake is not copied.
            if name == "password"
                && let Some(toml::Value::String(reference)) = table.get_mut("secret")
            {
                *reference = shown_reference(reference).to_owned();
            }
            for (key, value) in table {
                flatten(&format!("{prefix}.{key}"), &key, value, into);
            }
        }
        // `[[hops]]`: each table by its place, counted from 1, so a change names the hop.
        toml::Value::Array(items)
            if items.iter().all(toml::Value::is_table) && !items.is_empty() =>
        {
            for (index, item) in items.into_iter().enumerate() {
                flatten(&format!("{prefix}.{}", index + 1), name, item, into);
            }
        }
        other => {
            into.insert(prefix.to_owned(), other.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(text: &str) -> Vec<(String, String)> {
        let value: toml::Table = toml::from_str(text).unwrap();
        snapshot_of(&value, &["name"]).into_iter().collect()
    }

    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        expected
            .iter()
            .map(|(field, value)| ((*field).to_owned(), (*value).to_owned()))
            .collect()
    }

    /// Every table says what it holds; a password that is no reference is not copied.
    #[test]
    fn only_a_password_that_is_no_reference_is_left_out() {
        assert_eq!(
            snapshot(
                "name = \"x\"\nplain = { secret = \"one\" }\npassword = { secret = \"hunter2\" }\n\
                 [session]\nenv = { secret = \"two\" }\n[a.b]\nsecret = \"three\"\n\
                 [[hops]]\nlabels = { secret = \"four\" }\npassword = { secret = \"hunter2\" }\n\
                 [[hops]]\nsecret = \"five\"\n",
            ),
            pairs(&[
                ("a.b.secret", "\"three\""),
                ("hops.1.labels.secret", "\"four\""),
                ("hops.1.password.secret", "\"(not a secret reference)\""),
                ("hops.2.secret", "\"five\""),
                ("password.secret", "\"(not a secret reference)\""),
                ("plain.secret", "\"one\""),
                ("session.env.secret", "\"two\""),
            ])
        );
    }

    /// Text that only TOML's quotes keep apart, and values that are not text.
    #[test]
    fn a_text_is_written_as_toml_writes_it() {
        assert_eq!(
            snapshot(
                "[env]\nsecret = \"a \\\"b\\\"\\nc\"\n[n]\nsecret = 5\n[l]\nsecret = [\"a\"]\n"
            ),
            pairs(&[
                ("env.secret", "\"\"\"\na \"b\"\nc\"\"\""),
                ("l.secret", "[\"a\"]"),
                ("n.secret", "5"),
            ])
        );
    }
}
