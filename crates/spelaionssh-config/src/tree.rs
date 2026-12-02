//! What the connection tree needs beyond [`Config::list`] (SSH-35): a server's environment type
//! as its badge, and moving a server's file to another folder.

use std::io;
use std::path::{Path, PathBuf};

use crate::folder::{SERVERS_DIR, invalid_id_reason, server_path};
use crate::problem::FileProblem;
use crate::types::{TypeRefusal, resolve_type};
use crate::{Config, ConnectionId, Environment};

/// What the tree shows for a server's `env`: always the type's name as text, never only a
/// color.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentBadge {
    /// A built-in type or one of the files', with its name, tone and safeguard.
    Type(Environment),
    /// No type has this id: the label as written, which the server cannot be opened with.
    Unknown { label: String },
    /// A file of types does not load, so no type is named until it does.
    Broken(FileProblem),
}

impl Config {
    /// The badge of an `env` label, as a server of the personal folder sees the types: the
    /// built-in ones and the personal `connection-types.toml` (team folders' types count once
    /// they are trusted, SSH-39). `None` for an empty label.
    pub fn environment_badge(&self, label: &str) -> Option<EnvironmentBadge> {
        match resolve_type(label, &[], self.personal_types()) {
            Ok(environment) => environment.map(EnvironmentBadge::Type),
            Err(TypeRefusal::Unknown { .. }) => Some(EnvironmentBadge::Unknown {
                label: label.to_owned(),
            }),
            Err(TypeRefusal::Broken(problem)) => Some(EnvironmentBadge::Broken(problem)),
        }
    }
}

/// Why a server was not moved. Its file is where it was.
#[derive(Debug, thiserror::Error)]
pub enum MoveError {
    #[error("`{id}` cannot be a server's id: {reason}")]
    InvalidId { id: String, reason: &'static str },

    #[error("{}: there is no such server", file.display())]
    NotFound { file: PathBuf },

    #[error("{}: a server is already there", file.display())]
    Taken { file: PathBuf },

    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
}

/// Moves server `from` of the personal folder to `to`: its file, `servers/<from>.toml`, renamed
/// to `servers/<to>.toml`, as it is, with the folders `to` needs. A server already at `to`
/// (letter case aside, as Windows compares names) is never overwritten. The folders `from`
/// leaves stay. Returns the new file.
///
/// The folder it lands in may give it other defaults (ADR-017): that is the point of a move.
pub fn move_personal_server(
    personal: &Path,
    from: &ConnectionId,
    to: &ConnectionId,
) -> Result<PathBuf, MoveError> {
    for id in [from, to] {
        if let Some(reason) = invalid_id_reason(id.as_str()) {
            return Err(MoveError::InvalidId {
                id: id.as_str().to_owned(),
                reason,
            });
        }
    }
    let servers = personal.join(SERVERS_DIR);
    let source = server_path(&servers, from);
    let target = server_path(&servers, to);
    if !source.is_file() {
        return Err(MoveError::NotFound { file: source });
    }
    if from == to {
        return Ok(target);
    }
    // On Windows `Web.toml` exists when `web.toml` does: only a change of case of the same
    // file may go on.
    let same_file_new_case = from.as_str().to_lowercase() == to.as_str().to_lowercase();
    if target.exists() && !same_file_new_case {
        return Err(MoveError::Taken { file: target });
    }
    let io_error = |source| MoveError::Io {
        file: target.clone(),
        source,
    };
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    std::fs::rename(&source, &target).map_err(io_error)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::Tone;

    fn id(id: &str) -> ConnectionId {
        ConnectionId::new(id)
    }

    fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn a_move_renames_the_file_as_it_is_and_keeps_its_old_folder() {
        let dir = tempfile::tempdir().unwrap();
        let text = "# kept\nschema_version = 1\nhost = \"h\"\n";
        let old = write(dir.path(), "servers/lab/web.toml", text);
        write(
            dir.path(),
            "servers/lab/_folder.toml",
            "schema_version = 1\n",
        );
        let new = move_personal_server(dir.path(), &id("lab/web"), &id("prod/eu/web")).unwrap();
        assert_eq!(new, dir.path().join("servers/prod/eu/web.toml"));
        assert_eq!(fs::read_to_string(&new).unwrap(), text);
        assert!(!old.exists());
        assert!(dir.path().join("servers/lab/_folder.toml").exists());
        // Back to the top.
        move_personal_server(dir.path(), &id("prod/eu/web"), &id("web")).unwrap();
        assert!(dir.path().join("servers/web.toml").exists());
    }

    #[test]
    fn a_move_never_overwrites_nor_leaves_servers() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "servers/a/web.toml",
            "schema_version = 1\nhost = \"a\"\n",
        );
        let other = write(
            dir.path(),
            "servers/b/WEB.toml",
            "schema_version = 1\nhost = \"b\"\n",
        );
        let error = move_personal_server(dir.path(), &id("a/web"), &id("b/WEB")).unwrap_err();
        assert!(matches!(error, MoveError::Taken { .. }), "{error}");
        assert!(fs::read_to_string(&other).unwrap().contains("\"b\""));
        let error = move_personal_server(dir.path(), &id("a/web"), &id("../web")).unwrap_err();
        assert!(matches!(error, MoveError::InvalidId { .. }), "{error}");
        let error = move_personal_server(dir.path(), &id("gone"), &id("x")).unwrap_err();
        assert!(matches!(error, MoveError::NotFound { .. }), "{error}");
        assert!(dir.path().join("servers/a/web.toml").exists());
    }

    #[test]
    fn a_badge_names_the_type_or_says_why_not() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load(dir.path(), &[]);
        match config.environment_badge("prod") {
            Some(EnvironmentBadge::Type(environment)) => {
                assert_eq!(environment.id, "prod");
                assert_eq!(environment.tone, Tone::Red);
                assert!(environment.guarded);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(config.environment_badge(""), None);
        assert_eq!(
            config.environment_badge("staging"),
            Some(EnvironmentBadge::Unknown {
                label: "staging".into()
            })
        );
        write(dir.path(), "connection-types.toml", "not toml [");
        let config = Config::load(dir.path(), &[]);
        assert!(matches!(
            config.environment_badge("prod"),
            Some(EnvironmentBadge::Broken(_))
        ));
    }
}
