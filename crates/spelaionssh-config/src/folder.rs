//! Where the files are: the personal folder, which is the brand's and SpelaionDB's too
//! (ADR-017), and the servers under `servers/` of a layer, each with its id.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::ConnectionId;
use crate::model::FOLDER_FILE;
use crate::problem::{FileProblem, ProblemKind};

/// The environment variable that puts the personal folder somewhere else. SpelaionDB reads
/// the same one.
pub const USER_DIR_VARIABLE: &str = "SPELAION_USER_DIR";

/// A team folder's directory inside its repository.
pub const TEAM_DIR: &str = ".spelaion";

/// The directory of a layer that holds its servers.
pub const SERVERS_DIR: &str = "servers";

/// The personal folder: `SPELAION_USER_DIR`, else [`default_personal_folder`]. `None` when
/// the system names no folder for it (no `APPDATA`, no home).
pub fn personal_folder() -> Option<PathBuf> {
    personal_folder_from(&|name| std::env::var_os(name))
}

/// The personal folder when `SPELAION_USER_DIR` does not say otherwise, the one SpelaionDB
/// uses: `%APPDATA%\spelaion` on Windows, `~/Library/Application Support/spelaion` on macOS,
/// `$XDG_CONFIG_HOME/spelaion` or `~/.config/spelaion` on Linux.
pub fn default_personal_folder() -> Option<PathBuf> {
    default_personal_folder_from(&|name| std::env::var_os(name))
}

type Lookup<'a> = &'a dyn Fn(&str) -> Option<OsString>;

pub(crate) fn personal_folder_from(env: Lookup<'_>) -> Option<PathBuf> {
    env(USER_DIR_VARIABLE)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| default_personal_folder_from(env))
}

fn default_personal_folder_from(env: Lookup<'_>) -> Option<PathBuf> {
    let absolute = |name: &str| env(name).map(PathBuf::from).filter(|p| p.is_absolute());
    #[cfg(windows)]
    let base = absolute("APPDATA");
    #[cfg(target_os = "macos")]
    let base = home_dir_from(env).map(|home| home.join("Library/Application Support"));
    #[cfg(all(unix, not(target_os = "macos")))]
    let base =
        absolute("XDG_CONFIG_HOME").or_else(|| home_dir_from(env).map(|h| h.join(".config")));
    #[cfg(target_os = "macos")]
    let _ = absolute;
    // The brand's folder: both products share it (ADR-017).
    base.map(|dir| dir.join("spelaion"))
}

/// The person's home folder, for `~/` in a path: `USERPROFILE` on Windows, `HOME` elsewhere,
/// as SpelaionDB reads it.
pub(crate) fn home_dir() -> Option<PathBuf> {
    home_dir_from(&|name| std::env::var_os(name))
}

fn home_dir_from(env: Lookup<'_>) -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// The file of server `id` under a layer's `servers/` directory.
pub(crate) fn server_path(servers: &Path, id: &ConnectionId) -> PathBuf {
    let mut path = servers.to_path_buf();
    let mut parts = id.as_str().split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_some() {
            path.push(part);
        } else {
            path.push(format!("{part}.toml"));
        }
    }
    path
}

/// Why an id cannot be a server's: a reason with no value, for the interface to word in its
/// language (SSH-153); its `Display` is the English sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdProblem {
    Empty,
    EmptyPart,
    DotName,
    BadCharacter,
    SpaceOrDot,
    Reserved,
    Underscore,
    /// A folder's name that starts with `.`: the tree does not look inside one.
    Hidden,
}

impl std::fmt::Display for IdProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text())
    }
}

impl std::error::Error for IdProblem {}

impl IdProblem {
    /// The English sentence, as [`invalid_id_reason`] gives it.
    pub fn text(self) -> &'static str {
        match self {
            Self::Empty => "it is empty",
            Self::EmptyPart => "a part between `/` is empty",
            Self::DotName => "`.` and `..` are not names",
            Self::BadCharacter => {
                "it has a character a file's name cannot have (\\ : * ? \" < > |)"
            }
            Self::SpaceOrDot => "a name cannot start or end with a space, or end with `.`",
            Self::Reserved => "Windows reserves that name",
            Self::Underscore => "a name that starts with `_` is not a server",
            Self::Hidden => "a folder whose name starts with `.` is not shown",
        }
    }
}

/// Why `id` cannot be a server's id, or `None` when it can: `/` between folders, each part a
/// name every system accepts for a file, and the last one not starting with `_`, which is not
/// a server (`_folder.toml`).
pub fn invalid_id(id: &str) -> Option<IdProblem> {
    if id.is_empty() {
        return Some(IdProblem::Empty);
    }
    let parts: Vec<&str> = id.split('/').collect();
    for part in &parts {
        if part.is_empty() {
            return Some(IdProblem::EmptyPart);
        }
        if *part == "." || *part == ".." {
            return Some(IdProblem::DotName);
        }
        if part
            .chars()
            .any(|c| c.is_control() || r#"\:*?"<>|"#.contains(c))
        {
            return Some(IdProblem::BadCharacter);
        }
        if part.starts_with(' ') || part.ends_with(' ') || part.ends_with('.') {
            return Some(IdProblem::SpaceOrDot);
        }
        let stem = part.split('.').next().unwrap_or(part).to_ascii_lowercase();
        let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
            || ((stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.len() == 4
                && stem.as_bytes()[3].is_ascii_digit());
        if reserved {
            return Some(IdProblem::Reserved);
        }
    }
    if parts.last().is_some_and(|last| last.starts_with('_')) {
        return Some(IdProblem::Underscore);
    }
    None
}

/// Why `path` cannot be a new folder of `servers/`, or `None` when it can: what a server's id
/// needs ([`invalid_id`]), and no part that starts with `.`, which the tree leaves out.
pub fn invalid_folder_path(path: &str) -> Option<IdProblem> {
    invalid_id(path).or_else(|| {
        path.split('/')
            .any(|part| part.starts_with('.'))
            .then_some(IdProblem::Hidden)
    })
}

/// Whether `path` (a server's id or a folder's path) is inside the folder `folder`, at any
/// depth; `""` holds everything.
pub(crate) fn is_under(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// [`invalid_id`], as its English sentence.
pub fn invalid_id_reason(id: &str) -> Option<&'static str> {
    invalid_id(id).map(IdProblem::text)
}

/// A server file found under `servers/`, by id, read or not.
pub(crate) struct FoundServer {
    pub id: ConnectionId,
    pub file: PathBuf,
    pub text: Result<String, FileProblem>,
}

/// A folder file found under `servers/`, read or not.
pub(crate) struct FoundFolder {
    /// Its directory under `servers/`, with `/` between folders: `""` for `servers/` itself,
    /// `prod/eu` for `servers/prod/eu/_folder.toml`.
    pub path: String,
    pub file: PathBuf,
    pub text: Result<String, FileProblem>,
}

/// What `servers/` holds.
#[derive(Default)]
pub(crate) struct Found {
    /// Every `*.toml` whose name does not start with `_`, in any folder below it (hidden
    /// folders, starting with `.`, aside), sorted by id.
    pub servers: Vec<FoundServer>,
    /// Every `_folder.toml` in it and below, sorted by path.
    pub folders: Vec<FoundFolder>,
    /// What could not be read.
    pub problems: Vec<FileProblem>,
}

/// What `servers/` holds. A layer with no `servers/` has nothing.
pub(crate) fn find_servers(servers: &Path) -> Found {
    let mut found = Found::default();
    if fs::symlink_metadata(servers).is_err() {
        return found;
    }
    walk(servers, "", &mut found);
    found.servers.sort_by(|a, b| a.id.cmp(&b.id));
    found.folders.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

fn read(path: &Path) -> Result<String, FileProblem> {
    fs::read_to_string(path).map_err(|error| FileProblem::unreadable(path, &error))
}

fn walk(dir: &Path, prefix: &str, found: &mut Found) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            found
                .problems
                .push(FileProblem::folder_unreadable(dir, &error));
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                found
                    .problems
                    .push(FileProblem::folder_unreadable(dir, &error));
                continue;
            }
        };
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            found.problems.push(FileProblem::name_not_text(&path));
            continue;
        };
        // A link to a folder is not followed (it could loop); one to a file is read.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let is_dir = file_type.is_dir();
        let is_file = file_type.is_file()
            || (file_type.is_symlink() && fs::metadata(&path).is_ok_and(|m| m.is_file()));
        if is_dir {
            if !name.starts_with('.') {
                walk(&path, &format!("{prefix}{name}/"), found);
            }
            continue;
        }
        if is_file && name == FOLDER_FILE {
            found.folders.push(FoundFolder {
                path: prefix.trim_end_matches('/').to_owned(),
                text: read(&path),
                file: path,
            });
            continue;
        }
        let Some(stem) = name.strip_suffix(".toml") else {
            continue;
        };
        if !is_file || stem.starts_with('_') {
            continue;
        }
        let id = format!("{prefix}{stem}");
        if let Some(reason) = invalid_id_reason(&id) {
            found.problems.push(FileProblem::new(
                &path,
                ProblemKind::Invalid,
                format!("`{id}` cannot be a server's id: {reason}"),
            ));
            continue;
        }
        found.servers.push(FoundServer {
            id: ConnectionId::new(id),
            text: read(&path),
            file: path,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    }

    #[test]
    fn the_variable_moves_the_personal_folder() {
        let lookup = env(&[(USER_DIR_VARIABLE, "/somewhere/else")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from("/somewhere/else"))
        );
        // Empty is the same as unset.
        let lookup = env(&[(USER_DIR_VARIABLE, "")]);
        assert_eq!(personal_folder_from(&lookup), None);
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_personal_folder_is_in_appdata() {
        let lookup = env(&[("APPDATA", r"C:\Users\ana\AppData\Roaming")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from(r"C:\Users\ana\AppData\Roaming\spelaion"))
        );
        // A relative APPDATA is not trusted to mean anything.
        assert_eq!(personal_folder_from(&env(&[("APPDATA", "Roaming")])), None);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn on_linux_the_personal_folder_follows_xdg() {
        let lookup = env(&[("HOME", "/home/ana")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from("/home/ana/.config/spelaion"))
        );
        let lookup = env(&[("HOME", "/home/ana"), ("XDG_CONFIG_HOME", "/cfg")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from("/cfg/spelaion"))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_personal_folder_is_in_application_support() {
        let lookup = env(&[("HOME", "/Users/ana")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from(
                "/Users/ana/Library/Application Support/spelaion"
            ))
        );
    }

    #[test]
    fn an_id_is_a_path_of_names() {
        for good in ["web-1", "prod/web-1", "a/b/c d", "lab/_x/router", "v1.2"] {
            assert_eq!(invalid_id_reason(good), None, "{good}");
        }
        for bad in [
            "", "/web", "web/", "a//b", "../web", "a/./b", "a\\b", "a:b", "_folder", "prod/_x",
            "con", "prod/NUL", "com1", "lpt9.x", " web", "web.", "a\tb",
        ] {
            assert!(invalid_id_reason(bad).is_some(), "{bad:?}");
        }
    }

    #[test]
    fn a_folder_path_is_a_path_of_names_the_tree_shows() {
        for good in ["prod", "prod/eu", "lab/_x/deep", "v1.2"] {
            assert_eq!(invalid_folder_path(good), None, "{good}");
        }
        for bad in [
            "",
            "..",
            "../x",
            "a/../../x",
            "/etc",
            "a\\..\\b",
            "C:",
            "C:/x",
            "nul",
            "COM1.d",
            "prod.",
            "prod ",
            ".git",
            "a/.b",
            "_x",
            "_folder.toml",
            "a//b",
        ] {
            assert!(invalid_folder_path(bad).is_some(), "{bad:?}");
        }
        assert!(is_under("prod/web", "prod"));
        assert!(is_under("web", ""));
        assert!(!is_under("production/web", "prod"));
        assert!(!is_under("prod", "prod"));
    }

    #[test]
    fn an_id_is_its_path_under_servers() {
        let servers = Path::new("servers");
        assert_eq!(
            server_path(servers, &ConnectionId::new("prod/web-1")),
            servers.join("prod").join("web-1.toml")
        );
        assert_eq!(
            server_path(servers, &ConnectionId::new("web.eu")),
            servers.join("web.eu.toml")
        );
    }
}
