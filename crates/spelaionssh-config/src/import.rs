//! What an import from another program gives (CONN-7): the servers and network profiles it
//! would write into the personal folder, and the report of everything it does not import.
//! OpenSSH's `config` (`import_openssh`), PuTTY's saved sessions (`import_putty`) and
//! WinSSHTerm's connections file (`import_winsshterm`) all give one, and `save_import` writes
//! any of them the same way: only new files, never replacing one already there.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::folder::server_path;
use crate::profiles::{ProfileFile, profile_path, save_personal_profile};
use crate::save::save_personal_server;
use crate::{ConnectionId, SERVERS_DIR, ServerFile};

/// The user an imported server logs in as when the source names none: the person's own name in
/// `user.toml`, asked for once if it is not there (OpenSSH would take the local account's).
pub const DEFAULT_USER: &str = "${user.name}";

/// What a source gives: the servers and network profiles to write, and the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionImport {
    pub servers: Vec<ImportedServer>,
    pub profiles: Vec<ImportedProfile>,
    /// Everything not imported, or imported differently from what the source says, in the
    /// source's order.
    pub notes: Vec<ImportNote>,
}

/// One server of the source, as a personal server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedServer {
    /// Under the folder the import was asked for (`openssh/web-1`, `putty/web-1`).
    pub id: ConnectionId,
    /// The name the source gives it (`Host web-1`, a PuTTY session's name).
    pub alias: String,
    /// The line of the source it starts on, when the source has lines.
    pub line: Option<usize>,
    pub server: ServerFile,
}

/// A way to reach servers (a jump server, a proxy), as a network profile of `tunnels/`
/// (SpelaionDB's format, no field added). Servers that went the same way share one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedProfile {
    /// Its path under `tunnels/` without `.toml` (`openssh/via-bastion`).
    pub name: String,
    pub profile: ProfileFile,
}

/// A line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportNote {
    /// The line of the source it is about; `None` for the source as a whole, or for a source
    /// with no lines.
    pub line: Option<usize>,
    /// The server it is about, by the name the source gives it, when it is one server's.
    pub host: Option<String>,
    pub message: String,
}

impl fmt::Display for ImportNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.line, &self.host) {
            (Some(line), Some(host)) => write!(f, "line {line} ({host}): {}", self.message),
            (Some(line), None) => write!(f, "line {line}: {}", self.message),
            (None, Some(host)) => write!(f, "{host}: {}", self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

pub(crate) fn note(line: Option<usize>, host: Option<&str>, message: &str) -> ImportNote {
    ImportNote {
        line,
        host: host.map(str::to_owned),
        message: message.to_owned(),
    }
}

/// A name for a file from free text: what a file name cannot have becomes `-`.
pub(crate) fn file_name(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|@,[]= "#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '-' || c == '.' || c == '_');
    if trimmed.is_empty() {
        "host".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The name of the profile for `profile`: the one already made for the same profile, or a new
/// one named `base` (`openssh/via-bastion`), with a number after it when that name is taken.
pub(crate) fn profile_name(
    profiles: &mut Vec<ImportedProfile>,
    base: &str,
    profile: ProfileFile,
) -> String {
    if let Some(same) = profiles.iter().find(|known| known.profile == profile) {
        return same.name.clone();
    }
    let mut name = base.to_owned();
    let mut number = 2;
    while profiles.iter().any(|known| known.name == name) {
        name = format!("{base}-{number}");
        number += 1;
    }
    profiles.push(ImportedProfile {
        name: name.clone(),
        profile,
    });
    name
}

/// What writing an import did, file by file.
#[derive(Debug, Default)]
pub struct ImportWritten {
    pub written: Vec<PathBuf>,
    /// Already there: kept as they are, never replaced.
    pub kept: Vec<PathBuf>,
    /// Not written, with why.
    pub failed: Vec<(PathBuf, String)>,
}

/// Writes `import` into the personal folder `personal`: its profiles in `tunnels/`, its servers
/// in `servers/`. A file that is already there is kept and listed, never replaced; a server
/// whose profile could not be written is not written either.
pub fn save_import(personal: &Path, import: &ConnectionImport) -> ImportWritten {
    let mut done = ImportWritten::default();
    let mut missing_profiles: HashSet<&str> = HashSet::new();
    for imported in &import.profiles {
        let file = match profile_path(personal, &imported.name) {
            Ok(file) => file,
            Err(error) => {
                missing_profiles.insert(imported.name.as_str());
                done.failed
                    .push((personal.join(&imported.name), error.to_string()));
                continue;
            }
        };
        if file.exists() {
            done.kept.push(file);
            continue;
        }
        match save_personal_profile(personal, &imported.name, &imported.profile) {
            Ok(file) => done.written.push(file),
            Err(error) => {
                missing_profiles.insert(imported.name.as_str());
                done.failed.push((file, error.to_string()));
            }
        }
    }
    for imported in &import.servers {
        let file = server_path(&personal.join(SERVERS_DIR), &imported.id);
        if file.exists() {
            done.kept.push(file);
            continue;
        }
        if let Some(tunnel) = imported.server.tunnel.as_deref()
            && missing_profiles.contains(tunnel)
        {
            done.failed.push((
                file,
                format!("its network profile `{tunnel}` was not written"),
            ));
            continue;
        }
        match save_personal_server(personal, &imported.id, &imported.server) {
            Ok(file) => done.written.push(file),
            Err(error) => done.failed.push((file, error.to_string())),
        }
    }
    done
}
