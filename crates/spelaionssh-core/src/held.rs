//! A folder of this computer held by a directory handle, and what may be a name in it: what a
//! download writes into, and what a comparison of folders reads and a synchronisation changes.
//! Every lookup starts from the handle, component by component, and a link is refused at each:
//! nothing below the chosen folder can lead out of it.

use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cap_fs_ext::DirExt;
use cap_std::ambient_authority;
use cap_std::fs::Dir;

use crate::files::{FilesError, local_error};

pub(crate) fn child_name(
    bytes: &[u8],
    _decode: impl FnOnce() -> Option<String>,
) -> io::Result<OsString> {
    let invalid = || io::Error::new(ErrorKind::InvalidInput, "invalid local file name");
    if bytes.is_empty()
        || matches!(bytes, b"." | b"..")
        || bytes.contains(&b'/')
        || bytes.contains(&0)
    {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(OsStr::from_bytes(bytes).to_owned())
    }
    #[cfg(windows)]
    {
        let name = _decode()
            .filter(|name| windows_file_name_is_plain(name))
            .ok_or_else(invalid)?;
        Ok(OsString::from(name))
    }
}

/// The server's bytes for the local name `name`, the inverse of [`child_name`]: on Windows, as
/// `encode` writes its text. `None` when no server name reads back as it.
pub(crate) fn remote_name(
    name: &OsStr,
    _encode: impl FnOnce(&str) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(name.as_bytes().to_vec())
    }
    #[cfg(windows)]
    {
        name.to_str().and_then(_encode)
    }
}

pub(crate) fn windows_file_name_is_plain(name: &str) -> bool {
    // Win32 also interprets alternate data streams, device names, and suffixes that
    // it silently strips. Refuse names with any of those meanings at the boundary.
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    !device
        && !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|ch| ch <= '\u{1f}' || "/\\:\"<>|?*".contains(ch))
}

pub(crate) fn regular(metadata: &cap_std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use cap_fs_ext::OsMetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return false;
        }
    }
    metadata.is_file()
}

pub(crate) fn open_chosen(path: &Path) -> io::Result<Dir> {
    Dir::open_ambient_dir(path, ambient_authority())
}

pub(crate) fn child_dir(directory: &Dir, name: &OsStr, create: bool) -> io::Result<Dir> {
    if create {
        match directory.create_dir(name) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    let child = directory.open_dir_nofollow(name)?;
    #[cfg(windows)]
    {
        use cap_fs_ext::OsMetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if child.dir_metadata()?.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "destination is a reparse point",
            ));
        }
    }
    Ok(child)
}

pub(crate) fn descend(root: &Dir, path: &Path, create: bool) -> io::Result<Dir> {
    let mut directory = root.try_clone()?;
    for part in path.components() {
        directory = child_dir(&directory, part.as_os_str(), create)?;
    }
    Ok(directory)
}

/// A file of this computer as it was seen: what tells whether it changed since. Its time keeps
/// every digit the system gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HereFile {
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl HereFile {
    /// When it was modified, in whole seconds since 1970; `None` when no usable time says it.
    pub fn modified_seconds(&self) -> Option<u32> {
        crate::file_times::of_local(self.modified)
    }
}

/// What a name of a held folder is now. A link is never followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HereNow {
    Absent,
    File(HereFile),
    Folder,
    Link,
    /// A FIFO, a socket, a device.
    Special,
}

pub(crate) fn what_is(metadata: &cap_std::fs::Metadata) -> HereNow {
    #[cfg(windows)]
    {
        use cap_fs_ext::OsMetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return HereNow::Link;
        }
    }
    if metadata.is_symlink() {
        HereNow::Link
    } else if metadata.is_dir() {
        HereNow::Folder
    } else if metadata.is_file() {
        HereNow::File(HereFile {
            size: metadata.len(),
            modified: metadata.modified().ok().map(|time| time.into_std()),
        })
    } else {
        HereNow::Special
    }
}

/// Which folder a handle holds, whatever its path leads to later.
pub(crate) fn identity(directory: &Dir) -> io::Result<(u64, u64)> {
    use cap_fs_ext::MetadataExt;
    let metadata = directory.dir_metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

/// What `name` of `directory` is now.
pub(crate) fn now(directory: &Dir, name: &OsStr) -> io::Result<HereNow> {
    match directory.symlink_metadata(name) {
        Ok(metadata) => Ok(what_is(&metadata)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(HereNow::Absent),
        Err(error) => Err(error),
    }
}

pub(crate) fn file_name(path: &Path) -> io::Result<&OsStr> {
    path.file_name()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "destination has no file name"))
}

pub(crate) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub(crate) async fn local_io<T: Send + 'static>(
    path: PathBuf,
    action: impl FnOnce(PathBuf) -> io::Result<T> + Send + 'static,
) -> Result<T, FilesError> {
    let target = path.clone();
    tokio::task::spawn_blocking(move || action(target))
        .await
        .map_err(|error| local_error(&path, &io::Error::other(error)))?
        .map_err(|error| local_error(&path, &error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_child_must_be_one_local_name() {
        for name in [b"".as_slice(), b".", b"..", b"a/b", b"a\0b"] {
            assert!(
                child_name(name, || Some("name".into())).is_err(),
                "{name:?}"
            );
        }
        assert_eq!(
            child_name(b"a file.txt", || Some("a file.txt".into())).unwrap(),
            "a file.txt"
        );
    }

    #[test]
    fn windows_special_names_are_refused() {
        for name in [
            r"a\b",
            "a/b",
            "C:leaf",
            "file:stream",
            "NUL.txt",
            "COM¹",
            "alias. ",
        ] {
            assert!(!windows_file_name_is_plain(name), "{name}");
        }
        assert!(windows_file_name_is_plain("nombre español.txt"));
    }
}
