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
//! written as TOML. It holds no secret: a file holds none (a password is a reference).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::atomic;
use crate::model::SCHEMA_VERSION;
use crate::problem::FileProblem;
use crate::{FieldChange, FolderRoot};

/// The file of trust, under the personal folder.
pub const TRUST_FILE: &str = "ssh/trusted-folders.toml";

/// One item's fields, as its file says them: `field` → its value as TOML.
pub(crate) type Snapshot = BTreeMap<String, String>;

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
/// top-level fields in `skip`.
pub(crate) fn snapshot_of(value: &impl Serialize, skip: &[&str]) -> Snapshot {
    let mut snapshot = Snapshot::new();
    if let Ok(toml::Value::Table(table)) = toml::Value::try_from(value) {
        for (key, value) in table {
            if !skip.contains(&key.as_str()) {
                flatten(&key, value, &mut snapshot);
            }
        }
    }
    snapshot
}

fn flatten(prefix: &str, value: toml::Value, into: &mut Snapshot) {
    match value {
        toml::Value::Table(table) => {
            for (key, value) in table {
                flatten(&format!("{prefix}.{key}"), value, into);
            }
        }
        // `[[hops]]`: each table by its place, counted from 1, so a change names the hop.
        toml::Value::Array(items)
            if items.iter().all(toml::Value::is_table) && !items.is_empty() =>
        {
            for (index, item) in items.into_iter().enumerate() {
                flatten(&format!("{prefix}.{}", index + 1), item, into);
            }
        }
        other => {
            into.insert(prefix.to_owned(), other.to_string());
        }
    }
}

/// The entries of a `known_hosts` text, each line as written, comments and blank lines aside.
pub(crate) fn known_hosts_entries(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// `text` with every entry that is not in `trusted` left out as an empty line, comments and
/// blank lines as they are: what of a team's `known_hosts` is used. Lines keep their numbers.
pub(crate) fn trusted_text(text: &str, trusted: &[String]) -> String {
    let mut kept = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let entry = line.trim();
        if entry.is_empty() || entry.starts_with('#') || trusted.iter().any(|t| t == entry) {
            kept.push_str(line);
        } else if line.ends_with('\n') {
            kept.push('\n');
        }
    }
    kept
}

/// What differs between the trusted entries of a team's `known_hosts` and its entries now
/// (`None`: no file), entry by entry: each one gone, each one new. A changed key is both.
pub(crate) fn known_hosts_changes(
    before: Option<&[String]>,
    now: Option<&[String]>,
) -> Vec<FieldChange> {
    let (before, now) = (before.unwrap_or_default(), now.unwrap_or_default());
    // Named by its hosts (and its marker), so a changed key shows as one field.
    let field = |entry: &str| {
        let mut words = entry.split_whitespace();
        let first = words.next().unwrap_or_default();
        let hosts = if first.starts_with('@') {
            format!("{first} {}", words.next().unwrap_or_default())
        } else {
            first.to_owned()
        };
        format!("known_hosts: {hosts}")
    };
    let gone = before
        .iter()
        .filter(|entry| !now.contains(entry))
        .map(|entry| FieldChange {
            field: field(entry),
            before: Some(entry.clone()),
            after: None,
        });
    let new = now
        .iter()
        .filter(|entry| !before.contains(entry))
        .map(|entry| FieldChange {
            field: field(entry),
            before: None,
            after: Some(entry.clone()),
        });
    let mut changes: Vec<FieldChange> = gone.chain(new).collect();
    changes.sort_by(|a, b| a.field.cmp(&b.field));
    changes
}

/// What differs between `before` (the snapshot; `None` for an item that is new) and `after`
/// (the item now; `None` for one that is gone), each field named `<item>: <field>`.
pub(crate) fn changes(
    item: &str,
    before: Option<&Snapshot>,
    after: Option<&Snapshot>,
) -> Vec<FieldChange> {
    let empty = Snapshot::new();
    let (old, new) = (before.unwrap_or(&empty), after.unwrap_or(&empty));
    let mut fields: Vec<&String> = old.keys().chain(new.keys()).collect();
    fields.sort();
    fields.dedup();
    let mut changes: Vec<FieldChange> = fields
        .into_iter()
        .filter(|field| old.get(*field) != new.get(*field))
        .map(|field| FieldChange {
            field: format!("{item}: {field}"),
            before: old.get(field).cloned(),
            after: new.get(field).cloned(),
        })
        .collect();
    // A new item with no field to show (an empty file), or a gone one, still is a change.
    if changes.is_empty() && before.is_some() != after.is_some() {
        changes.push(FieldChange {
            field: item.to_owned(),
            before: before.map(|_| "trusted".to_owned()),
            after: after.map(|_| "present".to_owned()),
        });
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_flattens_tables_and_leaves_out_what_it_is_told() {
        let value: toml::Value = toml::from_str(
            "name = \"Web\"\nhost = \"h\"\nport = 22\n[session]\nenv = { A = \"1\" }\n",
        )
        .unwrap();
        let snapshot = snapshot_of(&value, &["name"]);
        assert_eq!(
            snapshot.into_iter().collect::<Vec<_>>(),
            [
                ("host".to_owned(), "\"h\"".to_owned()),
                ("port".to_owned(), "22".to_owned()),
                ("session.env.A".to_owned(), "\"1\"".to_owned()),
            ]
        );
    }

    #[test]
    fn changes_are_named_field_by_field() {
        let before: Snapshot = [
            ("host".into(), "\"a\"".into()),
            ("port".into(), "22".into()),
        ]
        .into_iter()
        .collect();
        let after: Snapshot = [
            ("host".into(), "\"b\"".into()),
            ("user".into(), "\"u\"".into()),
        ]
        .into_iter()
        .collect();
        let found = changes("servers/web.toml", Some(&before), Some(&after));
        let fields: Vec<&str> = found.iter().map(|c| c.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "servers/web.toml: host",
                "servers/web.toml: port",
                "servers/web.toml: user"
            ]
        );
        assert!(changes("x", Some(&before), Some(&before)).is_empty());
        assert_eq!(changes("x", None, Some(&Snapshot::new())).len(), 1);
    }

    #[test]
    fn only_trusted_entries_are_kept_and_lines_keep_their_numbers() {
        let text = "# team\r\nweb ssh-ed25519 AAAA\r\n\nnew ssh-ed25519 BBBB\nweb ssh-rsa CCCC";
        let trusted = vec![
            "web ssh-ed25519 AAAA".to_owned(),
            "web ssh-rsa CCCC".to_owned(),
        ];
        assert_eq!(
            trusted_text(text, &trusted),
            "# team\r\nweb ssh-ed25519 AAAA\r\n\n\nweb ssh-rsa CCCC"
        );
        assert_eq!(trusted_text(text, &[]), "# team\r\n\n\n\n");
    }

    #[test]
    fn known_hosts_changes_are_named_entry_by_entry() {
        let before = vec![
            "web ssh-ed25519 AAAA".to_owned(),
            "@cert-authority *.lan ssh-ed25519 CA".to_owned(),
        ];
        let now = vec![
            "web ssh-ed25519 ZZZZ".to_owned(),
            "@cert-authority *.lan ssh-ed25519 CA".to_owned(),
            "db ssh-ed25519 DDDD".to_owned(),
        ];
        let found = known_hosts_changes(Some(&before), Some(&now));
        let shown: Vec<(&str, Option<&str>, Option<&str>)> = found
            .iter()
            .map(|c| (c.field.as_str(), c.before.as_deref(), c.after.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [
                ("known_hosts: db", None, Some("db ssh-ed25519 DDDD")),
                ("known_hosts: web", Some("web ssh-ed25519 AAAA"), None),
                ("known_hosts: web", None, Some("web ssh-ed25519 ZZZZ")),
            ]
        );
        assert!(known_hosts_changes(Some(&before), Some(&before)).is_empty());
        assert!(known_hosts_changes(None, None).is_empty());
        assert_eq!(known_hosts_changes(None, Some(&now)).len(), 3);
    }
}
