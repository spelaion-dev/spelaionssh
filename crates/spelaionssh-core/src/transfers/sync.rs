//! A synchronisation's steps (FILE-11), in the order its list gives them. Every step looks at
//! both sides again first, and a copy also just before its file takes its name: an entry that is
//! not as it was compared is skipped, never overwritten or deleted. Nothing is reached through
//! a link: this computer's folder is held by a handle and descended component by component, and
//! every folder of a server's path is asked what it is.
//!
//! Deletions wait for every copy to succeed, so that nothing is removed from the destination
//! while something that may be the same file under another name could not be copied to it.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};

use super::download::{Destination, Prepared};
use super::landing::{Landing, Stage};
use super::{Finished, SyncCounts, SyncProblem, SyncTrouble, WhenExists, Work, remembered};
use crate::compare::ThereFile;
use crate::file_times;
use crate::files::{EntryKind, FilesError, Metadata, RemotePath, TransferSession, local_error};
use crate::held::{self, HereFile, HereNow, descend, file_name, local_io, open_chosen};
use crate::sync::{Direction, Do, Step, Sync};

/// How a step went. One that failed is tried again; any other is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Went {
    Done,
    /// Copied, but the destination has another time than the source.
    TimeNotKept,
    Changed,
    NotEmpty,
    Failed(String),
}

pub(super) fn problems(sync: &Sync, went: &BTreeMap<usize, Went>) -> Vec<SyncProblem> {
    went.iter()
        .filter_map(|(index, went)| {
            let what = match went {
                Went::Done => return None,
                Went::TimeNotKept => SyncTrouble::TimeNotKept,
                Went::Changed => SyncTrouble::Changed,
                Went::NotEmpty => SyncTrouble::NotEmpty,
                Went::Failed(message) => SyncTrouble::Failed {
                    message: message.clone(),
                },
            };
            Some(SyncProblem {
                path: sync.steps.get(*index)?.path.clone(),
                what,
            })
        })
        .collect()
}

/// What a path of the server is now.
enum ThereNow {
    Absent,
    File(ThereFile),
    Folder,
    /// Neither, or behind something that is not a folder any more.
    Other,
}

impl ThereNow {
    fn of(metadata: &Metadata) -> Self {
        match (metadata.kind, metadata.size) {
            (EntryKind::Folder, _) => ThereNow::Folder,
            (EntryKind::File, Some(size)) => ThereNow::File(ThereFile {
                size,
                modified: metadata.modified,
            }),
            (
                EntryKind::File
                | EntryKind::Link
                | EntryKind::Fifo
                | EntryKind::Socket
                | EntryKind::CharDevice
                | EntryKind::BlockDevice
                | EntryKind::Unknown,
                _,
            ) => ThereNow::Other,
        }
    }

    fn is(&self, expected: Option<ThereFile>) -> bool {
        match (self, expected) {
            (ThereNow::Absent, None) => true,
            (ThereNow::File(now), Some(expected)) => *now == expected,
            (ThereNow::Absent | ThereNow::File(_) | ThereNow::Folder | ThereNow::Other, _) => false,
        }
    }
}

fn here_is(now: HereNow, expected: Option<HereFile>) -> bool {
    match (now, expected) {
        (HereNow::Absent, None) => true,
        (HereNow::File(now), Some(expected)) => now == expected,
        (
            HereNow::Absent | HereNow::File(_) | HereNow::Folder | HereNow::Link | HereNow::Special,
            _,
        ) => false,
    }
}

/// Whether the two are the same file already, which only usable times can say.
fn copied_already(here: HereFile, there: ThereFile) -> bool {
    let times = (
        file_times::of_local(here.modified),
        file_times::usable(there.modified),
    );
    here.size == there.size
        && matches!(times, (Some(one), Some(other)) if file_times::same(one, other))
}

/// The folder `path` is in below `root`, or `None` when it is no longer reached through folders
/// alone.
fn folder_of(root: &Dir, path: &Path) -> io::Result<Option<Dir>> {
    match descend(root, path.parent().unwrap_or(Path::new("")), false) {
        Ok(directory) => Ok(Some(directory)),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Err(error),
        Err(_) => Ok(None),
    }
}

/// What `path` is now below `root`.
fn here_now(root: &Dir, path: &Path) -> io::Result<HereNow> {
    match folder_of(root, path)? {
        Some(directory) => held::now(&directory, file_name(path)?),
        None => Ok(HereNow::Special),
    }
}

/// What a synchronisation works with: its list and this computer's folder.
struct Place<'a> {
    sync: &'a Sync,
    root: Arc<Dir>,
    session: Option<&'a TransferSession>,
}

impl Work {
    pub(super) async fn sync(
        &self,
        session: Option<&TransferSession>,
        sync: &Sync,
    ) -> Result<Finished, FilesError> {
        self.progress.total.store(sync.bytes, Ordering::SeqCst);
        let expected = sync.local_id;
        let root = local_io(sync.local.clone(), move |path| {
            let root = open_chosen(&path)?;
            if held::identity(&root)? != expected {
                return Err(io::Error::other(
                    "it is not the folder that was compared any more",
                ));
            }
            Ok(Arc::new(root))
        })
        .await?;
        let place = Place {
            sync,
            root,
            session,
        };
        for (index, step) in sync.steps.iter().enumerate() {
            if self.stopped() {
                return Ok(Finished::Stopped);
            }
            let before = remembered(&self.memory).steps.get(&index).cloned();
            let copies = step.what == Do::Copy;
            let went = match before {
                Some(went @ (Went::Done | Went::TimeNotKept | Went::Changed | Went::NotEmpty)) => {
                    if copies {
                        self.progress
                            .done
                            .fetch_add(source_size(sync, step), Ordering::SeqCst);
                    }
                    went
                }
                Some(Went::Failed(_)) | None => {
                    if matches!(step.what, Do::DeleteFile | Do::DeleteFolder)
                        && self.failed(sync, Some(Do::Copy)) > 0
                    {
                        break;
                    }
                    let start = self.progress.done.load(Ordering::SeqCst);
                    let went = match self.step(&place, step).await {
                        Ok(Some(went)) => went,
                        Ok(None) => return Ok(Finished::Stopped),
                        Err(error) if error.ends_the_work() => return Err(error),
                        Err(error) => Went::Failed(error.to_string()),
                    };
                    if copies {
                        // Whatever was sent of it, its share of the whole is over.
                        let share = source_size(sync, step);
                        self.progress.done.store(start + share, Ordering::SeqCst);
                    }
                    remembered(&self.memory).steps.insert(index, went.clone());
                    went
                }
            };
            if copies && matches!(went, Went::Done | Went::TimeNotKept) {
                self.progress.files.fetch_add(1, Ordering::SeqCst);
            }
        }
        let failed = self.failed(sync, None);
        if failed > 0 {
            return Ok(Finished::InPart { failed });
        }
        let mut counts = SyncCounts::default();
        for (index, went) in &remembered(&self.memory).steps {
            let what = sync.steps.get(*index).map(|step| step.what);
            match went {
                Went::Done => {
                    if matches!(what, Some(Do::DeleteFile | Do::DeleteFolder)) {
                        counts.deleted += 1;
                    }
                }
                Went::TimeNotKept => counts.times_not_kept += 1,
                Went::Changed | Went::NotEmpty => counts.skipped += 1,
                Went::Failed(_) => {}
            }
        }
        Ok(Finished::Whole { sync: Some(counts) })
    }

    /// How many steps failed: of the copies and the folders made with `Some(Do::Copy)`, of all
    /// with `None`.
    fn failed(&self, sync: &Sync, only: Option<Do>) -> u32 {
        remembered(&self.memory)
            .steps
            .iter()
            .filter(|(index, went)| {
                matches!(went, Went::Failed(_))
                    && (only.is_none()
                        || sync
                            .steps
                            .get(**index)
                            .is_some_and(|step| matches!(step.what, Do::Copy | Do::MakeFolder)))
            })
            .count() as u32
    }

    /// Does one step; `None` when it was stopped before its end.
    async fn step(&self, place: &Place<'_>, step: &Step) -> Result<Option<Went>, FilesError> {
        match (place.sync.direction, step.what) {
            (Direction::ToServer, Do::MakeFolder) => {
                Ok(Some(match self.there_now(place, &step.remote).await? {
                    ThereNow::Absent => {
                        self.files.make_folder(&step.remote).await?;
                        Went::Done
                    }
                    ThereNow::Folder => Went::Done,
                    ThereNow::File(_) | ThereNow::Other => Went::Changed,
                }))
            }
            (Direction::ToComputer, Do::MakeFolder) => {
                let path = step.local.clone();
                self.here(place, step, move |root| {
                    let Some(directory) = folder_of(root, &path)? else {
                        return Ok(Went::Changed);
                    };
                    let name = file_name(&path)?;
                    match held::now(&directory, name)? {
                        HereNow::Absent => directory.create_dir(name).map(|()| Went::Done),
                        HereNow::Folder => Ok(Went::Done),
                        HereNow::File(_) | HereNow::Link | HereNow::Special => Ok(Went::Changed),
                    }
                })
                .await
                .map(Some)
            }
            (Direction::ToServer, Do::Copy) => self.copy_there(place, step).await,
            (Direction::ToComputer, Do::Copy) => self.copy_here(place, step).await,
            (Direction::ToServer, Do::DeleteFile) => {
                if !self.there_now(place, &step.remote).await?.is(step.there) {
                    return Ok(Some(Went::Changed));
                }
                self.files.remove_file(&step.remote).await?;
                Ok(Some(Went::Done))
            }
            (Direction::ToServer, Do::DeleteFolder) => {
                match self.there_now(place, &step.remote).await? {
                    ThereNow::Folder => {}
                    ThereNow::Absent | ThereNow::File(_) | ThereNow::Other => {
                        return Ok(Some(Went::Changed));
                    }
                }
                // The server refuses a folder that is not empty.
                match self.files.remove_folder(&step.remote).await {
                    Ok(()) => Ok(Some(Went::Done)),
                    Err(error) if error.ends_the_work() => Err(error),
                    Err(error) => match self.files.list_whole(&step.remote).await {
                        Ok(entries) if !entries.is_empty() => Ok(Some(Went::NotEmpty)),
                        Ok(_) | Err(_) => Err(error),
                    },
                }
            }
            (Direction::ToComputer, Do::DeleteFile) => {
                let (path, expected) = (step.local.clone(), step.here);
                self.here(place, step, move |root| {
                    let Some(directory) = folder_of(root, &path)? else {
                        return Ok(Went::Changed);
                    };
                    let name = file_name(&path)?;
                    if !here_is(held::now(&directory, name)?, expected) {
                        return Ok(Went::Changed);
                    }
                    directory.remove_file(name).map(|()| Went::Done)
                })
                .await
                .map(Some)
            }
            (Direction::ToComputer, Do::DeleteFolder) => {
                let path = step.local.clone();
                self.here(place, step, move |root| {
                    let Some(directory) = folder_of(root, &path)? else {
                        return Ok(Went::Changed);
                    };
                    let name = file_name(&path)?;
                    if held::now(&directory, name)? != HereNow::Folder {
                        return Ok(Went::Changed);
                    }
                    match directory.remove_dir(name) {
                        Ok(()) => Ok(Went::Done),
                        Err(error) => {
                            let left = held::child_dir(&directory, name, false)?;
                            if left.entries()?.next().is_some() {
                                Ok(Went::NotEmpty)
                            } else {
                                Err(error)
                            }
                        }
                    }
                })
                .await
                .map(Some)
            }
        }
    }

    /// Does `action` below this computer's folder, off the async threads. Its errors name the
    /// step's file.
    async fn here<T: Send + 'static>(
        &self,
        place: &Place<'_>,
        step: &Step,
        action: impl FnOnce(&Dir) -> io::Result<T> + Send + 'static,
    ) -> Result<T, FilesError> {
        let root = place.root.clone();
        local_io(place.sync.local.join(&step.local), move |_| action(&root)).await
    }

    async fn here_is_still(&self, place: &Place<'_>, step: &Step) -> Result<bool, FilesError> {
        let (path, expected) = (step.local.clone(), step.here);
        self.here(place, step, move |root| {
            Ok(here_is(here_now(root, &path)?, expected))
        })
        .await
    }

    /// What `path`, below the server's folder, is now, unless something on the way to it is not
    /// a folder any more.
    async fn there_now(
        &self,
        place: &Place<'_>,
        path: &RemotePath,
    ) -> Result<ThereNow, FilesError> {
        let ways = folders_to(&place.sync.remote, path);
        if place.session.is_none() {
            // By commands, one that resolves every link says it for the whole way.
            let folder = ways.last().unwrap_or(&place.sync.remote);
            if self.files.real_path(folder).await? != *folder {
                return Ok(ThereNow::Other);
            }
            return there(self.files.lstat(path).await);
        }
        let mut asked = tokio::task::JoinSet::new();
        for folder in ways {
            let files = self.files.clone();
            asked.spawn(async move { files.lstat(&folder).await });
        }
        let now = there(self.files.lstat(path).await);
        while let Some(folder) = asked.join_next().await {
            let folder = folder.map_err(|error| FilesError::Failed {
                path: path.display(),
                message: error.to_string(),
            })?;
            if !matches!(there(folder)?, ThereNow::Folder) {
                return Ok(ThereNow::Other);
            }
        }
        now
    }

    /// Copies this computer's file to the server.
    async fn copy_there(&self, place: &Place<'_>, step: &Step) -> Result<Option<Went>, FilesError> {
        let (Some(source), path) = (step.here, step.local.clone()) else {
            return Ok(Some(Went::Changed));
        };
        // Opened below the held folder, without following a link, and checked by its handle:
        // what was compared is what is sent.
        let input = self
            .here(place, step, move |root| {
                let Some(directory) = folder_of(root, &path)? else {
                    return Ok(None);
                };
                let name = file_name(&path)?;
                if !here_is(held::now(&directory, name)?, Some(source)) {
                    return Ok(None);
                }
                let mut options = OpenOptions::new();
                options.read(true).follow(FollowSymlinks::No).nonblock(true);
                let file = directory.open_with(name, &options)?;
                if !here_is(held::what_is(&file.metadata()?), Some(source)) {
                    return Ok(None);
                }
                Ok(Some(tokio::fs::File::from_std(file.into_std())))
            })
            .await?;
        let Some(input) = input else {
            return Ok(Some(Went::Changed));
        };
        let there = self.there_now(place, &step.remote).await?;
        if let ThereNow::File(there) = there
            && copied_already(source, there)
        {
            return Ok(Some(Went::Done));
        }
        if !there.is(step.there) {
            return Ok(Some(Went::Changed));
        }
        let shown = place.sync.local.join(&step.local);
        let Some((stage, written)) = self
            .send(place.session, &shown, input, &step.remote)
            .await?
        else {
            return Ok(None);
        };
        let went = self.land_there(place, step, source, &stage, written).await;
        if !matches!(went, Ok(Went::Done | Went::TimeNotKept)) {
            stage.discard(&self.files).await;
        }
        remembered(&self.memory).uploads.remove(&step.remote);
        went.map(Some)
    }

    async fn land_there(
        &self,
        place: &Place<'_>,
        step: &Step,
        source: HereFile,
        stage: &Stage,
        written: u64,
    ) -> Result<Went, FilesError> {
        let modified = file_times::of_local(source.modified);
        if written != source.size
            || !self.here_is_still(place, step).await?
            || !self.there_now(place, &step.remote).await?.is(step.there)
        {
            return Ok(Went::Changed);
        }
        let landing = match step.there {
            Some(_) => Landing::Replace,
            None => Landing::New,
        };
        if stage
            .land(&self.files, &step.remote, landing, modified, written)
            .await?
            .is_none()
        {
            return Ok(Went::Changed);
        }
        // Without a time to keep, the next comparison goes by size, and that is the same.
        let Some(modified) = modified else {
            return Ok(Went::Done);
        };
        let kept = self.files.lstat(&step.remote).await?.modified;
        Ok(match file_times::usable(kept) {
            // A server without times is compared by size too.
            None => Went::Done,
            Some(kept) if file_times::same(kept, modified) => Went::Done,
            Some(_) => Went::TimeNotKept,
        })
    }

    /// Copies the server's file to this computer.
    async fn copy_here(&self, place: &Place<'_>, step: &Step) -> Result<Option<Went>, FilesError> {
        let Some(source) = step.there else {
            return Ok(Some(Went::Changed));
        };
        if !self.there_now(place, &step.remote).await?.is(Some(source)) {
            return Ok(Some(Went::Changed));
        }
        let path = step.local.clone();
        let here = self
            .here(place, step, move |root| here_now(root, &path))
            .await?;
        if let HereNow::File(here) = here
            && copied_already(here, source)
        {
            return Ok(Some(Went::Done));
        }
        if !here_is(here, step.here) {
            return Ok(Some(Went::Changed));
        }
        let (exists, landing) = match step.here {
            Some(_) => (WhenExists::Replace, Landing::Replace),
            None => (WhenExists::Skip, Landing::New),
        };
        let destination = Destination::held(place.root.clone(), place.sync.local.clone());
        // Until it lands the file has a temporary name, and is removed when dropped.
        let Some(Prepared {
            stage, mut output, ..
        }) = destination
            .prepare(step.local.clone(), exists, false, source.size, None)
            .await?
        else {
            return Ok(Some(Went::Changed));
        };
        let target = stage.path().to_owned();
        if self
            .fetch(place.session, &step.remote, &target, 0, &mut output)
            .await?
        {
            return Ok(None);
        }
        let modified = file_times::usable(source.modified);
        tokio::io::AsyncWriteExt::flush(&mut output)
            .await
            .map_err(|error| local_error(&target, &error))?;
        let output = output.into_std().await;
        let written = local_io(target, move |_| {
            let written = output.metadata()?.len();
            if let Some(modified) = modified {
                // One that cannot be set is seen below.
                let _ = output.set_modified(file_times::to_local(modified));
            }
            Ok(written)
        })
        .await?;
        if written != source.size
            || !self.there_now(place, &step.remote).await?.is(Some(source))
            || !self.here_is_still(place, step).await?
            || stage.publish(landing).await?.is_none()
        {
            return Ok(Some(Went::Changed));
        }
        let Some(modified) = modified else {
            return Ok(Some(Went::Done));
        };
        let path = step.local.clone();
        let kept = self
            .here(place, step, move |root| here_now(root, &path))
            .await?;
        Ok(Some(match kept {
            HereNow::File(file)
                if file_times::of_local(file.modified)
                    .is_some_and(|kept| file_times::same(kept, modified)) =>
            {
                Went::Done
            }
            HereNow::File(_)
            | HereNow::Absent
            | HereNow::Folder
            | HereNow::Link
            | HereNow::Special => Went::TimeNotKept,
        }))
    }
}

fn there(asked: Result<Metadata, FilesError>) -> Result<ThereNow, FilesError> {
    match asked {
        Ok(metadata) => Ok(ThereNow::of(&metadata)),
        Err(FilesError::NoSuchFile { .. }) => Ok(ThereNow::Absent),
        Err(error) => Err(error),
    }
}

fn source_size(sync: &Sync, step: &Step) -> u64 {
    match sync.direction {
        Direction::ToServer => step.here.map_or(0, |file| file.size),
        Direction::ToComputer => step.there.map_or(0, |file| file.size),
    }
}

/// `root` and every folder from it to `path`, which is below it.
fn folders_to(root: &RemotePath, path: &RemotePath) -> Vec<RemotePath> {
    let bytes = path.as_bytes();
    let below = bytes
        .iter()
        .enumerate()
        .skip(root.as_bytes().len() + 1)
        .filter(|(_, byte)| **byte == b'/')
        .map(|(at, _)| RemotePath::new(&bytes[..at]));
    std::iter::once(root.clone()).chain(below).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_to_a_file_is_every_folder_from_the_compared_one() {
        let ways = |root: &str, path: &str| {
            folders_to(&RemotePath::from(root), &RemotePath::from(path))
                .iter()
                .map(RemotePath::display)
                .collect::<Vec<_>>()
        };
        assert_eq!(ways("/srv", "/srv/a"), ["/srv"]);
        assert_eq!(ways("/srv", "/srv/a/b/c"), ["/srv", "/srv/a", "/srv/a/b"]);
        assert_eq!(ways("/", "/a/b"), ["/", "/a"]);
        assert_eq!(ways("/C:/x", "/C:/x/y/z"), ["/C:/x", "/C:/x/y"]);
    }
}
