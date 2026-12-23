//! The names a team folder's keychain entries had before ADR-042, and when one may be read.
//!
//! An entry is `repo:<folder>//<own part>` or `ssh-repo:<folder>//<own part>` (`references.rs`).
//! Before, one `/` followed the folder, so on Linux and macOS a name did not say where its folder
//! ended: `/work/a`'s server `sub/web` and `/work/a/sub`'s `web` had the same one. An old name is
//! given out only when no other folder can have written it, which is SpelaionDB's rule
//! (`legacy_account` in its `accounts.rs`, its ADR-113). Otherwise nothing reads, moves or deletes
//! it, and the password is asked.
//!
//! The answer is looked for on disk and in the lists each time: it is only good for the moment.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::folder::TEAM_DIR;
use crate::open_folders::plain;
use crate::trust::{TrustState, load_trust};

/// SpelaionDB's name for a repository's folder before `.spelaion/`.
const EARLIER_TEAM_DIR: &str = ".spelunk";

/// SpelaionDB's list of trusted folders, in the personal folder both products share.
const SPELAIONDB_TRUST_FILE: &str = "trusted-workspaces.toml";

/// The newest format of that file whose folders are known to be where they are looked for.
const SPELAIONDB_TRUST_VERSION: u32 = 2;

/// The older names `entry` may still be under, in the order to look: SpelaionDB's before its 0.22
/// (for what both products read), then SpelaionSSH's own. Only those that no other folder can
/// have written; none for an entry that is not a team folder's, whose name did not change.
///
/// `entry` is a name the configuration gave. Its first `//` is where its folder ends: a full path
/// holds none, and no file can name an entry that starts as these do.
pub fn old_entries(personal: &Path, entry: &str) -> Vec<String> {
    let (kind, shared, rest) = if let Some(rest) = entry.strip_prefix("repo:") {
        ("repo:", true, rest)
    } else if let Some(rest) = entry.strip_prefix("ssh-repo:") {
        ("ssh-repo:", false, rest)
    } else {
        return Vec::new();
    };
    let Some((folder, own)) = rest.split_once("//") else {
        return Vec::new();
    };
    // On Windows, SpelaionSSH named a folder on a drive without the `\\?\` of its full form.
    let ours = plain(PathBuf::from(folder)).display().to_string();
    let mut folders = Vec::new();
    if shared && folder != ours {
        folders.push(folder.to_owned());
    }
    folders.push(ours);
    folders
        .into_iter()
        .filter(|folder| only_of(personal, folder, own))
        .map(|folder| format!("{kind}{folder}/{own}"))
        .collect()
}

/// Whether `<folder>/<own>` can only be `folder`'s: it holds no `//`, so it is no entry's name
/// now, and no other folder it could be cut at is a team folder, or may have been one.
fn only_of(personal: &Path, folder: &str, own: &str) -> bool {
    let name = format!("{folder}/{own}");
    if name.contains("//") {
        return false;
    }
    let others: Vec<&str> = name
        .match_indices('/')
        .map(|(at, _)| &name[..at])
        .filter(|other| *other != folder && could_be_a_folder(other))
        .collect();
    if others.is_empty() {
        return true;
    }
    if others.iter().any(|other| may_be_a_team_folder(other)) {
        return false;
    }
    trusted_somewhere(personal).is_some_and(|trusted| {
        !others
            .iter()
            .any(|other| trusted.contains(Path::new(other)))
    })
}

/// Whether a text could be a full path: on Windows none holds a `/`.
fn could_be_a_folder(text: &str) -> bool {
    !text.is_empty() && !(cfg!(windows) && text.contains('/'))
}

/// Whether `folder` is a team folder of either product. One that cannot be looked at counts as
/// one, and so does a text that may stand for a path that is not UTF-8, whose name has U+FFFD in
/// place of what it is.
fn may_be_a_team_folder(folder: &str) -> bool {
    folder.contains(char::REPLACEMENT_CHARACTER)
        || [TEAM_DIR, EARLIER_TEAM_DIR].iter().any(|dir| {
            match std::fs::symlink_metadata(Path::new(folder).join(dir)) {
                Ok(_) => true,
                Err(error) => !matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ),
            }
        })
}

/// Every folder that either product's list of trusted folders names, one that is not on disk now
/// among them; `None` when a list is there and cannot be read.
fn trusted_somewhere(personal: &Path) -> Option<BTreeSet<PathBuf>> {
    let mut folders = spelaiondb_folders(personal)?;
    match load_trust(personal) {
        TrustState::Loaded(file) => {
            folders.extend(file.folders.into_iter().map(|folder| folder.root.into()));
            Some(folders)
        }
        TrustState::Broken(_) => None,
    }
}

/// What is read of SpelaionDB's list: the folders' paths. Nothing is trusted because of it, and
/// it is never written (ADR-042).
#[derive(Deserialize)]
struct SpelaionDbTrust {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    trusted: Vec<PathBuf>,
    #[serde(default)]
    legacy: Vec<PathBuf>,
    #[serde(default)]
    pinned: Vec<SpelaionDbPin>,
}

#[derive(Deserialize)]
struct SpelaionDbPin {
    root: PathBuf,
}

fn spelaiondb_folders(personal: &Path) -> Option<BTreeSet<PathBuf>> {
    let text = match std::fs::read_to_string(personal.join(SPELAIONDB_TRUST_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(BTreeSet::new()),
        Err(_) => return None,
    };
    let file: SpelaionDbTrust = toml::from_str(&text).ok()?;
    (file.version <= SPELAIONDB_TRUST_VERSION).then(|| {
        file.trusted
            .into_iter()
            .chain(file.legacy)
            .chain(file.pinned.into_iter().map(|pin| pin.root))
            .collect()
    })
}
