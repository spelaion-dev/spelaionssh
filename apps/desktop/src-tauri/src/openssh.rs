//! "Import from OpenSSH…" (SSH-167, CONN-7): an OpenSSH client configuration read by the
//! configuration (`import_openssh`), previewed in the window before anything is written, and
//! written under the personal folder's `openssh/` folders on request (`save_openssh_import`),
//! keeping every file that is already there. The rules are the configuration's.

use std::path::{Path, PathBuf};

use serde::Serialize;
use specta::Type;
use spelaionssh_config::{OpenSshImport, import_openssh, personal_folder, save_openssh_import};
use spelaionssh_desktop_macros::command;

use crate::error::{CmdResult, CommandError};

/// The folder the servers and profiles go in, under `servers/` and `tunnels/`, as the command
/// line's `spelaionssh import openssh` writes them.
const IMPORT_FOLDER: &str = "openssh";

/// A server the file gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportServerItem {
    /// Its id: the file it is written to, under `servers/`.
    pub id: String,
    /// Its `Host` name in the file.
    pub alias: String,
    /// The file's line of its `Host`.
    pub line: u32,
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    /// The network profile it goes through; `null` for none.
    pub profile: Option<String>,
}

/// A network profile the file's `ProxyJump`s give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportProfileItem {
    pub name: String,
    /// Its hops' hosts, in order.
    pub hops: Vec<String>,
}

/// Something not imported, with its line when it has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportNoteItem {
    pub line: Option<u32>,
    pub host: Option<String>,
    pub message: String,
}

/// What an import would write, before anything is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportPreviewItem {
    /// The file read, as a path of this computer.
    pub file: String,
    pub servers: Vec<ImportServerItem>,
    pub profiles: Vec<ImportProfileItem>,
    pub notes: Vec<ImportNoteItem>,
}

/// What an import wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportWrittenItem {
    pub written: Vec<String>,
    /// Already there: kept, never replaced.
    pub kept: Vec<String>,
    pub failed: Vec<ImportFailedItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportFailedItem {
    pub path: String,
    pub message: String,
}

fn line(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// `path` as typed (`~/` is the home folder), or `~/.ssh/config` when empty.
fn chosen(path: &str) -> PathBuf {
    let path = path.trim();
    let path = if path.is_empty() {
        "~/.ssh/config"
    } else {
        path
    };
    match (
        path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")),
        std::env::home_dir(),
    ) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

fn read(file: &Path) -> CmdResult<OpenSshImport> {
    let text = std::fs::read_to_string(file).map_err(|error| CommandError::Unreadable {
        detail: format!("{}: {error}", file.display()),
    })?;
    Ok(import_openssh(&text, IMPORT_FOLDER))
}

fn preview(file: &Path, found: &OpenSshImport) -> ImportPreviewItem {
    ImportPreviewItem {
        file: file.display().to_string(),
        servers: found
            .servers
            .iter()
            .map(|server| ImportServerItem {
                id: server.id.as_str().to_owned(),
                alias: server.alias.clone(),
                line: line(server.line),
                host: server.server.host.clone(),
                user: server.server.user.clone(),
                port: server.server.port,
                profile: server
                    .server
                    .tunnel
                    .clone()
                    .filter(|profile| !profile.is_empty()),
            })
            .collect(),
        profiles: found
            .profiles
            .iter()
            .map(|profile| ImportProfileItem {
                name: profile.name.clone(),
                hops: profile
                    .profile
                    .hops
                    .iter()
                    .map(|hop| hop.host.clone())
                    .collect(),
            })
            .collect(),
        notes: found
            .notes
            .iter()
            .map(|note| ImportNoteItem {
                line: note.line.map(line),
                host: note.host.clone(),
                message: note.message.clone(),
            })
            .collect(),
    }
}

/// What importing `path` (`~/.ssh/config` when empty) would write, and the report of what it
/// would not import. Nothing is written.
#[command]
pub async fn openssh_import_preview(path: String) -> CmdResult<ImportPreviewItem> {
    let file = chosen(&path);
    let found = read(&file)?;
    Ok(preview(&file, &found))
}

/// Imports `path` (read again, as it is now) into the personal folder: the servers under
/// `servers/openssh/`, the profiles under `tunnels/openssh/`. A file already there is kept.
#[command]
pub async fn openssh_import_write(path: String) -> CmdResult<ImportWrittenItem> {
    let file = chosen(&path);
    let found = read(&file)?;
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let done = save_openssh_import(&personal, &found);
    let shown = |paths: Vec<PathBuf>| paths.iter().map(|p| p.display().to_string()).collect();
    Ok(ImportWrittenItem {
        written: shown(done.written),
        kept: shown(done.kept),
        failed: done
            .failed
            .into_iter()
            .map(|(path, message)| ImportFailedItem {
                path: path.display().to_string(),
                message,
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_names_servers_profiles_and_what_is_not_imported_by_line() {
        let found = import_openssh(
            "Host bastion\n  HostName b.example\n  User ops\n\nHost web\n  HostName w.example\n  \
             ProxyJump bastion\n  Port 2222\n  Compression yes\n\nMatch host *\n  User x\n",
            IMPORT_FOLDER,
        );
        let shown = preview(&PathBuf::from("/home/ana/.ssh/config"), &found);
        let web = shown
            .servers
            .iter()
            .find(|server| server.alias == "web")
            .expect("web");
        assert_eq!(web.host, "w.example");
        assert_eq!(web.port, Some(2222));
        assert_eq!(web.line, 5);
        assert!(web.profile.is_some(), "{web:?}");
        assert_eq!(shown.profiles.len(), 1);
        assert_eq!(shown.profiles[0].hops, ["b.example"]);
        assert!(
            shown.notes.iter().any(|note| note.line == Some(9)),
            "{:?}",
            shown.notes
        );
    }
}
