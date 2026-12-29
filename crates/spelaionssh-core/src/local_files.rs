//! This machine's files, as the explorer's local pane lists them (SSH-54, FILE-3): a folder's
//! entries with their kind, size and time of change. Nothing is read from a file: the pane
//! only browses, and what moves between it and a server goes through the transfer queue.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// What a local entry is. A link is listed as one, not followed: dragging it uploads what the
/// queue makes of it (nothing, as for a server's links).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalKind {
    File,
    Folder,
    Link,
    Other,
}

/// One entry of a local folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalEntry {
    /// Its name as text; a name that is not valid Unicode shows its characters replaced, and
    /// nothing can be done to it (`readable` is false), since the text no longer names it.
    pub name: String,
    pub readable: bool,
    pub kind: LocalKind,
    /// Bytes, for a file.
    pub size: Option<u64>,
    /// Seconds since 1970, when the system says.
    pub modified: Option<u64>,
}

/// Why a local folder could not be listed, naming it.
#[derive(Debug, thiserror::Error)]
pub enum LocalFilesError {
    #[error("{path} is not a folder")]
    NotAFolder { path: String },
    #[error("could not read {path}: {message}")]
    Unreadable { path: String, message: String },
}

/// Every entry of the local folder `path`, in the system's order; an entry whose details
/// cannot be read is listed with its name alone.
pub fn list_local(path: &Path) -> Result<Vec<LocalEntry>, LocalFilesError> {
    let shown = || path.display().to_string();
    let metadata = std::fs::metadata(path).map_err(|e| LocalFilesError::Unreadable {
        path: shown(),
        message: e.to_string(),
    })?;
    if !metadata.is_dir() {
        return Err(LocalFilesError::NotAFolder { path: shown() });
    }
    let reader = std::fs::read_dir(path).map_err(|e| LocalFilesError::Unreadable {
        path: shown(),
        message: e.to_string(),
    })?;
    let mut entries = Vec::new();
    for item in reader {
        let Ok(item) = item else { continue };
        let raw = item.file_name();
        let (name, readable) = match raw.to_str() {
            Some(name) => (name.to_owned(), true),
            None => (raw.to_string_lossy().into_owned(), false),
        };
        // `DirEntry::metadata` does not follow a link: a link is listed as one.
        let details = item.metadata().ok();
        let kind = details.as_ref().map_or(LocalKind::Other, |m| {
            let kind = m.file_type();
            if kind.is_symlink() {
                LocalKind::Link
            } else if kind.is_dir() {
                LocalKind::Folder
            } else if kind.is_file() {
                LocalKind::File
            } else {
                LocalKind::Other
            }
        });
        let size = details
            .as_ref()
            .filter(|m| m.is_file())
            .map(std::fs::Metadata::len);
        let modified = details
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_secs());
        entries.push(LocalEntry {
            name,
            readable,
            kind,
            size,
            modified,
        });
    }
    Ok(entries)
}

/// The folder above `path`; the root, or a drive's root on Windows, is its own parent.
pub fn local_parent(path: &Path) -> PathBuf {
    path.parent()
        .map_or_else(|| path.to_path_buf(), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_lists_its_files_folders_and_sizes() {
        let dir = spelaionssh_testing::folder();
        std::fs::write(dir.path().join("notes.txt"), b"hello").unwrap();
        std::fs::create_dir(dir.path().join("site")).unwrap();
        std::fs::write(dir.path().join(".hidden"), b"").unwrap();
        let mut entries = list_local(dir.path()).unwrap();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<_> = entries
            .iter()
            .map(|e| (e.name.as_str(), e.kind, e.size))
            .collect();
        assert_eq!(
            names,
            [
                (".hidden", LocalKind::File, Some(0)),
                ("notes.txt", LocalKind::File, Some(5)),
                ("site", LocalKind::Folder, None),
            ]
        );
        assert!(entries.iter().all(|e| e.readable && e.modified.is_some()));
    }

    #[test]
    fn a_file_or_a_missing_folder_is_refused_naming_it() {
        let dir = spelaionssh_testing::folder();
        let file = dir.path().join("notes.txt");
        std::fs::write(&file, b"hello").unwrap();
        let not_folder = list_local(&file).unwrap_err();
        assert!(matches!(not_folder, LocalFilesError::NotAFolder { .. }));
        assert!(not_folder.to_string().contains("notes.txt"));
        let missing = list_local(&dir.path().join("gone")).unwrap_err();
        assert!(matches!(missing, LocalFilesError::Unreadable { .. }));
        assert!(missing.to_string().contains("gone"));
    }

    #[test]
    fn the_root_is_its_own_parent() {
        let dir = spelaionssh_testing::folder();
        assert_eq!(local_parent(&dir.path().join("a")), dir.path());
        let root: PathBuf = dir.path().ancestors().last().unwrap().to_path_buf();
        assert_eq!(local_parent(&root), root);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_listed_as_one_and_a_name_not_in_unicode_cannot_be_used() {
        use std::os::unix::ffi::OsStrExt;
        let dir = spelaionssh_testing::folder();
        std::os::unix::fs::symlink("/etc", dir.path().join("etc")).unwrap();
        // APFS (macOS) refuses a name that is not UTF-8 ("Illegal byte sequence"), so there such
        // a file cannot exist and only the link is checked.
        let made = std::fs::write(
            dir.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9")),
            b"",
        );
        let mut entries = list_local(dir.path()).unwrap();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        match made {
            Ok(()) => {
                assert_eq!(entries.len(), 2, "{entries:?}");
                assert_eq!(entries[0].kind, LocalKind::File);
                assert!(!entries[0].readable, "{:?}", entries[0]);
                assert_eq!(entries[1].kind, LocalKind::Link);
            }
            Err(_) if cfg!(target_os = "macos") => {
                assert_eq!(entries.len(), 1, "{entries:?}");
                assert_eq!(entries[0].kind, LocalKind::Link);
            }
            Err(error) => panic!("only APFS should refuse the name: {error}"),
        }
    }
}
