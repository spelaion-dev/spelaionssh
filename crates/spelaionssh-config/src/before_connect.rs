//! The person's answers to a team folder asking for one of their tools to run before its
//! servers connect (ADR-018, SSH-129): SpelaionSSH's own `ssh/before-connect.toml` in the
//! personal folder, where a repository cannot write.
//!
//! A server names one of the person's own tools (`before_connect`), never a program. A
//! personal server's is the person's own choice; the first time a team folder asks for a given
//! tool, the person is asked, and a yes is kept here, by the folder's root and the tool's name.
//! A no is not kept: the next connection asks again.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::FolderRoot;
use crate::atomic;
use crate::model::SCHEMA_VERSION;
use crate::problem::{FileProblem, ProblemKind};

/// The file of the tools team folders may run before connecting, under the personal folder.
pub const BEFORE_CONNECT_FILE: &str = "ssh/before-connect.toml";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BeforeConnectFile {
    schema_version: u32,
    #[serde(default, rename = "allowed", skip_serializing_if = "Vec::is_empty")]
    allowed: Vec<Allowed>,
}

/// A team folder's root, and one of the person's tools it may run before connecting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Allowed {
    folder: String,
    tool: String,
}

/// Why an answer was not kept. The file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum BeforeConnectError {
    #[error("{0}; nothing was changed, so as not to write over it")]
    Refused(FileProblem),
    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
}

/// Whether the person let the team folder `root` run their tool `tool` before its servers
/// connect. A file that does not load lets none, and is the problem returned.
pub fn before_connect_allowed(
    personal: &Path,
    root: &FolderRoot,
    tool: &str,
) -> Result<bool, FileProblem> {
    let folder = root.as_path().display().to_string();
    Ok(load(personal)?
        .allowed
        .iter()
        .any(|allowed| allowed.folder == folder && allowed.tool == tool))
}

/// Keeps the person's yes: the team folder `root` may run their tool `tool` before its servers
/// connect. Returns the file.
pub fn allow_before_connect(
    personal: &Path,
    root: &FolderRoot,
    tool: &str,
) -> Result<PathBuf, BeforeConnectError> {
    let mut file = load(personal).map_err(BeforeConnectError::Refused)?;
    let folder = root.as_path().display().to_string();
    let path = personal.join(BEFORE_CONNECT_FILE);
    if file
        .allowed
        .iter()
        .any(|allowed| allowed.folder == folder && allowed.tool == tool)
    {
        return Ok(path);
    }
    file.allowed.push(Allowed {
        folder,
        tool: tool.to_owned(),
    });
    let io_error = |source| BeforeConnectError::Io {
        file: path.clone(),
        source,
    };
    let text =
        toml::to_string(&file).map_err(|error| io_error(io::Error::other(error.to_string())))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(&path, text.as_bytes()).map_err(io_error)?;
    Ok(path)
}

fn load(personal: &Path) -> Result<BeforeConnectFile, FileProblem> {
    let file = personal.join(BEFORE_CONNECT_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(BeforeConnectFile {
                schema_version: SCHEMA_VERSION,
                allowed: Vec::new(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_is_kept_by_folder_and_tool_and_a_broken_file_lets_none() {
        let personal = tempfile::tempdir().unwrap();
        let team = FolderRoot::new(PathBuf::from("/teams/ops"));
        let other = FolderRoot::new(PathBuf::from("/teams/dev"));
        assert!(!before_connect_allowed(personal.path(), &team, "vpn").unwrap());
        let file = allow_before_connect(personal.path(), &team, "vpn").unwrap();
        assert_eq!(file, personal.path().join(BEFORE_CONNECT_FILE));
        allow_before_connect(personal.path(), &team, "vpn").unwrap();
        assert!(before_connect_allowed(personal.path(), &team, "vpn").unwrap());
        assert!(!before_connect_allowed(personal.path(), &team, "fetch").unwrap());
        assert!(!before_connect_allowed(personal.path(), &other, "vpn").unwrap());
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text.matches("[[allowed]]").count(), 1, "{text}");

        std::fs::write(&file, "schema_version = 1\n[[allowed]]\nfolder = 1\n").unwrap();
        assert!(before_connect_allowed(personal.path(), &team, "vpn").is_err());
        assert!(matches!(
            allow_before_connect(personal.path(), &team, "vpn"),
            Err(BeforeConnectError::Refused(_))
        ));
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("folder = 1")
        );
    }
}
