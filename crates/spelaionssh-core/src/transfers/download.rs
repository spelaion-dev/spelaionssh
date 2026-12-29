//! A download's local destination is held by a directory handle. Every descendant lookup
//! starts from that handle, and directory links are refused component by component.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use tokio::fs::File;

use super::WhenExists;
use super::landing::{Landing, numbered};
use crate::file_times;
use crate::files::FilesError;
use crate::held::{child_dir, descend, file_name, local_io, open_chosen, parent, regular};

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

    /// The folder `root`, held already and shown as `path`: a synchronisation's.
    pub(super) fn held(root: Arc<Dir>, path: PathBuf) -> Self {
        Self {
            root,
            path,
            single: None,
        }
    }

    /// Where the source's `relative` goes, below the held folder.
    pub(super) fn place(&self, relative: PathBuf) -> PathBuf {
        match &self.single {
            Some(name) => PathBuf::from(name),
            None => relative,
        }
    }

    /// Where the bytes of the file at `place` go; `None` when it exists and is skipped.
    ///
    /// A resumed download of `size` bytes appends to the file it left, in place, while that
    /// is a regular file of this name only (one link) and no longer than `size`. Any other
    /// existing file is never written through: a new file is written beside it and renamed
    /// over it, its first bytes copied from it when it is resumed (`previous`).
    ///
    /// `modified` is when the source changed, as the server says: what "newer only" compares.
    pub(super) async fn prepare(
        &self,
        relative: PathBuf,
        when_exists: WhenExists,
        may_resume: bool,
        size: u64,
        modified: Option<u32>,
    ) -> Result<Option<Prepared>, FilesError> {
        let path = if self.single.is_some() {
            self.path.with_file_name(&relative)
        } else {
            self.path.join(&relative)
        };
        let root = self.root.clone();
        local_io(path, move |path| {
            let directory = descend(&root, relative.parent().unwrap_or(Path::new("")), false)?;
            let name = file_name(&relative)?.to_owned();
            let existing = match directory.symlink_metadata(&name) {
                Ok(metadata) if regular(&metadata) => {
                    let changed = metadata.modified().ok().map(|time| time.into_std());
                    let newer = file_times::newer(modified, file_times::of_local(changed));
                    if when_exists == WhenExists::NewerOnly && !newer {
                        return Ok(None);
                    }
                    true
                }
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
                            existed: true,
                        }));
                    }
                    Some(File::from_std(file.into_std()))
                }
                (false, _)
                | (
                    true,
                    WhenExists::Replace
                    | WhenExists::Resume
                    | WhenExists::Rename
                    | WhenExists::NewerOnly,
                ) => None,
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
                existed: existing,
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
    /// Whether a file was there.
    pub(super) existed: bool,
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

    /// Gives the file its name, as `landing` says: the name it got, or `None` when it could
    /// not have one without replacing what is there now, and nothing of it is left.
    pub(super) async fn publish(
        mut self,
        landing: Landing,
    ) -> Result<Option<OsString>, FilesError> {
        if self.temporary.is_none() {
            return Ok(Some(std::mem::take(&mut self.name)));
        }
        local_io(self.path.clone(), move |_| {
            let name = match landing {
                Landing::Replace => self.name.clone(),
                Landing::New => match self.reserve(&self.name)? {
                    true => self.name.clone(),
                    false => return Ok(None),
                },
                Landing::Numbered => {
                    let mut number = 1;
                    loop {
                        let name = numbered(&self.name, number);
                        if self.reserve(&name)? {
                            break name;
                        }
                        number += 1;
                    }
                }
            };
            let Some(temporary) = self.temporary.take() else {
                return Ok(Some(name));
            };
            if let Err(error) = self.directory.rename(&temporary, &self.directory, &name) {
                let _ = self.directory.remove_file(&temporary);
                if landing != Landing::Replace {
                    let _ = self.directory.remove_file(&name);
                }
                return Err(error);
            }
            Ok(Some(name))
        })
        .await
    }

    /// Takes `name` with an empty file of this download's own, which its content is then
    /// renamed over: made only where nothing is, whatever appears meanwhile. Whether it could.
    fn reserve(&self, name: &OsStr) -> io::Result<bool> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        match self.directory.open_with(name, &options) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
            // Windows says "access denied" for a name a folder has.
            Err(_) if self.directory.symlink_metadata(name).is_ok() => Ok(false),
            Err(error) => Err(error),
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[cfg(unix)]
    #[tokio::test]
    async fn a_destination_directory_link_is_refused() {
        let temporary = spelaionssh_testing::folder();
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
        let temporary = spelaionssh_testing::folder();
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
            .prepare("copy.txt".into(), WhenExists::Replace, true, 10, None)
            .await
            .unwrap()
            .unwrap();
        output.write_all(b"downloaded").await.unwrap();
        output.flush().await.unwrap();
        drop(output);
        stage.publish(Landing::Replace).await.unwrap();
        assert_eq!(std::fs::read(&original).unwrap(), b"original");
        assert_eq!(std::fs::read(root.join("copy.txt")).unwrap(), b"downloaded");
    }

    /// A name taken between the download's start and its end is not replaced: a renamed file
    /// takes the next one, and a new one is given up, leaving nothing.
    #[tokio::test]
    async fn a_name_taken_meanwhile_is_never_replaced() {
        let temporary = spelaionssh_testing::folder();
        let root = temporary.path().join("download");
        let destination = Destination::open(root.clone(), vec![PathBuf::new()])
            .await
            .unwrap();
        for (landing, landed) in [(Landing::Numbered, Some("a (3).txt")), (Landing::New, None)] {
            let Prepared { stage, output, .. } = destination
                .prepare("a.txt".into(), WhenExists::Rename, true, 0, None)
                .await
                .unwrap()
                .unwrap();
            drop(output);
            std::fs::write(root.join("a.txt"), b"theirs").unwrap();
            std::fs::write(root.join("a (2).txt"), b"theirs too").unwrap();
            let name = stage.publish(landing).await.unwrap();
            assert_eq!(name, landed.map(OsString::from));
        }
        assert_eq!(std::fs::read(root.join("a.txt")).unwrap(), b"theirs");
        assert_eq!(
            std::fs::read(root.join("a (2).txt")).unwrap(),
            b"theirs too"
        );
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 3);
    }
}
