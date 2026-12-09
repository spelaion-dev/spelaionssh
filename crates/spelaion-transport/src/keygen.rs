//! Making and changing key files (AUTH-9, SSH-136): a new Ed25519 key pair, a key's passphrase
//! changed, a PuTTY key saved as an OpenSSH one, and a key's public half.
//!
//! A private key never leaves this machine. Every file written is new: it is written beside the
//! one it replaces, read back, and only then put in its place; nothing is deleted. On Unix a
//! private key's file is readable by its owner alone; on Windows it gets the folder's
//! permissions (a user's profile is theirs).

use std::io::Write as _;
use std::path::{Path, PathBuf};

use russh::keys::ssh_key::LineEnding;
use russh::keys::{Algorithm, PrivateKey};

use crate::Secret;
use crate::auth::{decode_key, public_key_of};

/// Why a key file was not made or changed. Never holds a passphrase or a key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyFileError {
    #[error("{path} exists already: nothing was written over it")]
    Exists { path: String },
    #[error("{path}: {message}")]
    Io { path: String, message: String },
    #[error("{path}: the passphrase does not open it")]
    WrongPassphrase { path: String },
    /// It is not a key the key library reads, or the library could not write it: its words.
    #[error("{path}: {detail}")]
    NotAKey { path: String, detail: String },
    /// Its public half is in no `.pub`, and the key has a passphrase.
    #[error("{path}: its public half cannot be read without its passphrase")]
    NeedsPassphrase { path: String },
    /// The text given is not a public key: the key library's words.
    #[error("the public key: {detail}")]
    NotAPublicKey { detail: String },
    #[error("{path}: what was written does not read back, so nothing was replaced")]
    NotReadBack { path: String },
}

fn io(path: &Path, error: &std::io::Error) -> KeyFileError {
    KeyFileError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    }
}

/// Writes `text` to `path`, which must not exist: readable by its owner alone on Unix.
fn write_new(path: &Path, text: &[u8], private: bool) -> Result<(), KeyFileError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if private { 0o600 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            KeyFileError::Exists {
                path: path.display().to_string(),
            }
        } else {
            io(path, &error)
        }
    })?;
    file.write_all(text).map_err(|error| io(path, &error))?;
    file.sync_all().map_err(|error| io(path, &error))
}

/// `key` in OpenSSH's format, encrypted with `passphrase` when there is one.
fn openssh_text(key: &PrivateKey, passphrase: Option<&Secret>) -> Result<String, String> {
    let key = match passphrase {
        Some(passphrase) => key
            .encrypt(&mut russh::keys::key::safe_rng(), passphrase.expose())
            .map_err(|error| error.to_string())?,
        None => key.clone(),
    };
    key.to_openssh(LineEnding::LF)
        .map(|text| text.to_string())
        .map_err(|error| error.to_string())
}

/// Reads the private key at `path` with `passphrase`.
fn read_private(path: &Path, passphrase: Option<&Secret>) -> Result<PrivateKey, KeyFileError> {
    let text = std::fs::read_to_string(path).map_err(|error| io(path, &error))?;
    decode_key(&text, passphrase.map(Secret::expose)).map_err(|error| match error {
        russh::keys::Error::KeyIsEncrypted => KeyFileError::WrongPassphrase {
            path: path.display().to_string(),
        },
        other if passphrase.is_some() && other.to_string().to_lowercase().contains("crypt") => {
            KeyFileError::WrongPassphrase {
                path: path.display().to_string(),
            }
        }
        other => KeyFileError::NotAKey {
            path: path.display().to_string(),
            detail: other.to_string(),
        },
    })
}

/// Checks that `path` reads back as `key` with `passphrase`.
fn reads_back(
    path: &Path,
    passphrase: Option<&Secret>,
    key: &PrivateKey,
) -> Result<(), KeyFileError> {
    match read_private(path, passphrase) {
        Ok(read) if read.public_key().key_data() == key.public_key().key_data() => Ok(()),
        Ok(_) | Err(_) => Err(KeyFileError::NotReadBack {
            path: path.display().to_string(),
        }),
    }
}

fn public_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".pub");
    PathBuf::from(name)
}

/// Makes a new Ed25519 key pair at `path` (and its public half at `<path>.pub`), with
/// `passphrase` or none, and `comment` in it. Neither file may exist. Returns the public half,
/// as a line of `authorized_keys`.
pub fn generate_key(
    path: &Path,
    passphrase: Option<&Secret>,
    comment: &str,
) -> Result<String, KeyFileError> {
    let not_a_key = |detail: String| KeyFileError::NotAKey {
        path: path.display().to_string(),
        detail,
    };
    let public = public_path(path);
    if public.exists() {
        return Err(KeyFileError::Exists {
            path: public.display().to_string(),
        });
    }
    let mut key = PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519)
        .map_err(|error| not_a_key(error.to_string()))?;
    key.set_comment(comment);
    let text = openssh_text(&key, passphrase).map_err(not_a_key)?;
    write_new(path, text.as_bytes(), true)?;
    reads_back(path, passphrase, &key)?;
    let line = key
        .public_key()
        .to_openssh()
        .map_err(|error| not_a_key(error.to_string()))?;
    write_new(&public, format!("{line}\n").as_bytes(), false)?;
    Ok(line)
}

/// The public half of the key at `path`, as a line of `authorized_keys`: from its `.pub`, or
/// the key's own public part. Nothing is asked.
pub fn public_line(path: &Path) -> Result<String, KeyFileError> {
    let key = public_key_of(path).ok_or_else(|| KeyFileError::NeedsPassphrase {
        path: path.display().to_string(),
    })?;
    key.to_openssh().map_err(|error| KeyFileError::NotAKey {
        path: path.display().to_string(),
        detail: error.to_string(),
    })
}

/// `line` as one line of `authorized_keys`, rewritten from the key it holds: its type, its key
/// and its comment with no control character (nothing that would make it two lines). Refused
/// when it is not a public key.
pub fn canonical_public_line(line: &str) -> Result<String, KeyFileError> {
    let not_a_key = |detail: String| KeyFileError::NotAPublicKey { detail };
    let mut key =
        russh::keys::PublicKey::from_openssh(line.trim()).map_err(|e| not_a_key(e.to_string()))?;
    let comment: String = key
        .comment()
        .as_str_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    key.set_comment(comment.trim());
    key.to_openssh().map_err(|e| not_a_key(e.to_string()))
}

/// Changes the passphrase of the key at `path` from `old` to `new` (`None`: no passphrase). The
/// new file is written beside it, read back with `new`, and only then put in its place.
pub fn change_passphrase(
    path: &Path,
    old: Option<&Secret>,
    new: Option<&Secret>,
) -> Result<(), KeyFileError> {
    let key = read_private(path, old)?;
    let text = openssh_text(&key, new).map_err(|detail| KeyFileError::NotAKey {
        path: path.display().to_string(),
        detail,
    })?;
    let mut beside = path.as_os_str().to_owned();
    beside.push(".spelaion-new");
    let beside = PathBuf::from(beside);
    write_new(&beside, text.as_bytes(), true)?;
    if let Err(error) = reads_back(&beside, new, &key) {
        let _ = std::fs::remove_file(&beside);
        return Err(error);
    }
    std::fs::rename(&beside, path).map_err(|error| io(path, &error))
}

/// Saves the PuTTY (or any readable) key at `from` as an OpenSSH key at `to`, which must not
/// exist, with the same `passphrase`; `from` is kept. Returns the public half.
pub fn save_as_openssh(
    from: &Path,
    passphrase: Option<&Secret>,
    to: &Path,
) -> Result<String, KeyFileError> {
    let key = read_private(from, passphrase)?;
    let text = openssh_text(&key, passphrase).map_err(|detail| KeyFileError::NotAKey {
        path: to.display().to_string(),
        detail,
    })?;
    write_new(to, text.as_bytes(), true)?;
    reads_back(to, passphrase, &key)?;
    key.public_key()
        .to_openssh()
        .map_err(|error| KeyFileError::NotAKey {
            path: to.display().to_string(),
            detail: error.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("spelaion-keygen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_new_key_reads_back_and_nothing_is_written_over() {
        let dir = dir("new");
        let path = dir.join("id_new");
        let secret = Secret::new("open-sesame");
        let line = generate_key(&path, Some(&secret), "me@here").unwrap();
        assert!(
            line.starts_with("ssh-ed25519 ") && line.ends_with(" me@here"),
            "{line}"
        );
        assert_eq!(public_line(&path).unwrap(), line);
        assert!(matches!(
            read_private(&path, None),
            Err(KeyFileError::WrongPassphrase { .. })
        ));
        assert!(read_private(&path, Some(&secret)).is_ok());
        assert!(matches!(
            generate_key(&path, None, "again"),
            Err(KeyFileError::Exists { .. })
        ));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_passphrase_is_changed_only_with_the_old_one() {
        let dir = dir("change");
        let path = dir.join("id_change");
        let (old, new) = (Secret::new("old-one"), Secret::new("new-one"));
        let line = generate_key(&path, Some(&old), "c").unwrap();
        assert!(matches!(
            change_passphrase(&path, Some(&Secret::new("wrong")), Some(&new)),
            Err(KeyFileError::WrongPassphrase { .. })
        ));
        assert!(read_private(&path, Some(&old)).is_ok(), "unchanged");
        change_passphrase(&path, Some(&old), Some(&new)).unwrap();
        assert!(read_private(&path, Some(&new)).is_ok());
        assert!(read_private(&path, Some(&old)).is_err());
        change_passphrase(&path, Some(&new), None).unwrap();
        assert!(read_private(&path, None).is_ok(), "no passphrase now");
        assert_eq!(public_line(&path).unwrap(), line, "the same key");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
