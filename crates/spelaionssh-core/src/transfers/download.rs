//! A download's local destination is held by a directory handle. Every descendant lookup
//! starts from that handle, and directory links are refused component by component.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use tokio::fs::File;

use super::{WhenExists, local_error};
use crate::files::FilesError;

pub(super) fn child_name(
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

#[cfg(any(windows, test))]
fn windows_file_name_is_plain(name: &str) -> bool {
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

pub(super) struct Destination {
    root: Arc<Dir>,
    path: PathBuf,
    /// The chosen name for a single-file download. A tree uses its names relative to root.
    single: Option<OsString>,
}

impl Destination {
    pub(super) async fn open(path: PathBuf, folders: Vec<PathBuf>) -> Result<Self, FilesError> {
        local_io(path, |path| {
            let (root, single) = if folders.is_empty() {
                let name = file_name(&path)?.to_owned();
                (open_chosen(parent(&path))?, Some(name))
            } else {
                let root = match path.file_name() {
                    Some(name) => {
                        // Only the caller's selected path can create parents using
                        // ambient authority. Remote names are handled below the root.
                        let parent = parent(&path);
                        Dir::create_ambient_dir_all(parent, ambient_authority())?;
                        child_dir(&open_chosen(parent)?, name, true)?
                    }
                    None => open_chosen(&path)?,
                };
                for folder in folders {
                    descend(&root, &folder, true)?;
                }
                (root, None)
            };
            Ok(Self {
                root: Arc::new(root),
                path,
                single,
            })
        })
        .await
    }

    /// Where `relative`'s bytes go; `None` when it exists and is skipped.
    ///
    /// A resumed download of `size` bytes appends to the file it left, in place, while that
    /// is a regular file of this name only (one link) and no longer than `size`. Any other
    /// existing file is never written through: a new file is written beside it and renamed
    /// over it, its first bytes copied from it when it is resumed (`previous`).
    pub(super) async fn prepare(
        &self,
        mut relative: PathBuf,
        when_exists: WhenExists,
        may_resume: bool,
        size: u64,
    ) -> Result<Option<Prepared>, FilesError> {
        let path = if let Some(name) = &self.single {
            relative = PathBuf::from(name);
            self.path.clone()
        } else {
            self.path.join(&relative)
        };
        let root = self.root.clone();
        local_io(path, move |path| {
            let directory = descend(&root, relative.parent().unwrap_or(Path::new("")), false)?;
            let name = file_name(&relative)?.to_owned();
            let existing = match directory.symlink_metadata(&name) {
                Ok(metadata) if regular(&metadata) => true,
                Ok(_) => {
                    return Err(io::Error::new(
                        ErrorKind::InvalidInput,
                        "destination is not a regular file",
                    ));
                }
                Err(error) if error.kind() == ErrorKind::NotFound => false,
                Err(error) => return Err(error),
            };
            let previous = match (existing, when_exists) {
                (true, WhenExists::Skip) => return Ok(None),
                (true, WhenExists::Resume) if may_resume => {
                    // Opened without following a link, and checked through its handle: what
                    // is checked is what is written.
                    let mut options = OpenOptions::new();
                    options
                        .read(true)
                        .append(true)
                        .follow(FollowSymlinks::No)
                        .nonblock(true);
                    let file = directory.open_with(&name, &options)?;
                    let metadata = file.metadata()?;
                    if !regular(&metadata) {
                        return Err(io::Error::new(
                            ErrorKind::InvalidInput,
                            "destination is not a regular file",
                        ));
                    }
                    let start = metadata.len();
                    if cap_fs_ext::MetadataExt::nlink(&metadata) == 1 && start <= size {
                        let stage = StagedFile {
                            directory,
                            path,
                            temporary: None,
                            name,
                        };
                        return Ok(Some(Prepared {
                            stage,
                            output: File::from_std(file.into_std()),
                            previous: None,
                            start,
                        }));
                    }
                    Some(File::from_std(file.into_std()))
                }
                (false, _) | (true, WhenExists::Replace | WhenExists::Resume) => None,
            };
            // Write a new inode. Renaming over a file never writes through an existing
            // hard link and cannot follow a link swapped in at the destination. Its mode is
            // the one any new file gets here (the umask's).
            let temporary = temporary_name()?;
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            let output = directory.open_with(&temporary, &options)?;
            let stage = StagedFile {
                directory,
                path,
                temporary: Some(temporary),
                name,
            };
            Ok(Some(Prepared {
                stage,
                output: File::from_std(output.into_std()),
                previous,
                start: 0,
            }))
        })
        .await
    }
}

/// A downloaded file's destination, prepared: where its bytes are written, and where a
/// resumed download starts.
pub(super) struct Prepared {
    pub(super) stage: StagedFile,
    pub(super) output: File,
    /// The file being replaced, whose first bytes a resumed download copies.
    pub(super) previous: Option<File>,
    /// Bytes already in `output`.
    pub(super) start: u64,
}

pub(super) struct StagedFile {
    directory: Dir,
    path: PathBuf,
    /// The new file written beside the destination; `None` when the download appends to the
    /// file it left, in place.
    temporary: Option<String>,
    name: OsString,
}

impl StagedFile {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) async fn publish(mut self) -> Result<(), FilesError> {
        let Some(temporary) = self.temporary.take() else {
            return Ok(());
        };
        local_io(self.path.clone(), move |_| {
            if let Err(error) = self
                .directory
                .rename(&temporary, &self.directory, &self.name)
            {
                let _ = self.directory.remove_file(&temporary);
                return Err(error);
            }
            Ok(())
        })
        .await
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if let Some(temporary) = &self.temporary {
            let _ = self.directory.remove_file(temporary);
        }
    }
}

fn temporary_name() -> io::Result<String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    let mut name = String::from(".spelaion-");
    for byte in random {
        write!(&mut name, "{byte:02x}").expect("writing to a String cannot fail");
    }
    Ok(name)
}

fn regular(metadata: &cap_std::fs::Metadata) -> bool {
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

fn open_chosen(path: &Path) -> io::Result<Dir> {
    Dir::open_ambient_dir(path, ambient_authority())
}

fn child_dir(directory: &Dir, name: &OsStr, create: bool) -> io::Result<Dir> {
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

fn descend(root: &Dir, path: &Path, create: bool) -> io::Result<Dir> {
    let mut directory = root.try_clone()?;
    for part in path.components() {
        directory = child_dir(&directory, part.as_os_str(), create)?;
    }
    Ok(directory)
}

fn file_name(path: &Path) -> io::Result<&OsStr> {
    path.file_name()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "destination has no file name"))
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

async fn local_io<T: Send + 'static>(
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
    use tokio::io::AsyncWriteExt;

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

    #[cfg(unix)]
    #[tokio::test]
    async fn a_destination_directory_link_is_refused() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("download");
        let elsewhere = temporary.path().join("existing");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("child")).unwrap();
        let folders = vec![PathBuf::new(), "child".into(), "child/subfolder".into()];
        assert!(Destination::open(root, folders).await.is_err());
        assert!(!elsewhere.join("subfolder").exists());
    }

    #[tokio::test]
    async fn replacing_a_local_name_preserves_its_other_hard_links() {
        let temporary = tempfile::tempdir().unwrap();
        let original = temporary.path().join("original.txt");
        let root = temporary.path().join("download");
        let destination = Destination::open(root.clone(), vec![PathBuf::new()])
            .await
            .unwrap();
        std::fs::write(&original, b"original").unwrap();
        std::fs::hard_link(&original, root.join("copy.txt")).unwrap();
        let Prepared {
            stage, mut output, ..
        } = destination
            .prepare("copy.txt".into(), WhenExists::Replace, true, 10)
            .await
            .unwrap()
            .unwrap();
        output.write_all(b"downloaded").await.unwrap();
        output.flush().await.unwrap();
        drop(output);
        stage.publish().await.unwrap();
        assert_eq!(std::fs::read(&original).unwrap(), b"original");
        assert_eq!(std::fs::read(root.join("copy.txt")).unwrap(), b"downloaded");
    }
}
