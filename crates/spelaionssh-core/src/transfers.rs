//! The transfer queue (FILE-4, ADR-010, ADR-021, SSH-52): uploads and downloads of files and
//! folders as jobs of the core, each with one lifecycle ([`TransferState`]), progress and speed,
//! cancel, pause, resume and retry.
//!
//! - **Each running transfer has an SFTP channel of its own**, asked as the app's work: a
//!   connection that is full is a refusal, never a second login. Such a transfer goes back to
//!   the head of the queue, waiting for a free session, and says why (ADR-021).
//! - **At most two run at once per server's connection** ([`RUNNING_PER_CONNECTION`]).
//! - **Resuming** continues from what is already there: a download appends to the file it
//!   left when that is a file of its own (one link), and otherwise writes a new file renamed over
//!   it; an upload continues its file in its private staging folder on the server from the last
//!   offset the server confirmed, and that file is renamed over the name only once whole. A
//!   cancelled upload removes its staging.
//! - **When a file exists**, the window asked once for the batch ([`WhenExists`]). A paused or
//!   failed transfer keeps that choice: it remembers which files it finished and which it left
//!   in part, so that what was there before is never taken for its own.
//! - **A synchronisation of two compared folders** ([`crate::sync`]) is one job: it does the
//!   steps the person saw, skips what changed since, and goes on past an entry that fails.
//! - File contents go between the disk and the server here, never through a page.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use russh_sftp::protocol::OpenFlags;
use spelaionssh_config::ConnectionKey;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::file_times;
use crate::files::{
    EntryKind, Files, FilesError, RemotePath, SftpUpload, Source, TransferSession, Whose,
    local_error,
};
use crate::held::child_name;
use crate::under_way::{StartId, UpdateInstalling};

mod download;
mod landing;
mod sync;

use download::{Destination, Prepared};
use landing::{Landing, Stage};

/// How many transfers run at once on one server's connection (ADR-021).
pub const RUNNING_PER_CONNECTION: usize = 2;

/// How long a transfer waiting for a free session waits before it tries again.
const RETRY_FREE_SESSION: Duration = Duration::from_secs(2);

/// Bytes read and written at a time.
const CHUNK: usize = 256 * 1024;
/// How often an SFTP upload waits for every write in flight, so that one whose channel is
/// lost continues from there.
const CHECKPOINT: u64 = 64 * 1024 * 1024;

/// A transfer, as the queue names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TransferId(pub u64);

/// What to transfer: a file or a folder (its whole tree), one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    Download {
        remote: RemotePath,
        local: PathBuf,
    },
    Upload {
        local: PathBuf,
        remote: RemotePath,
    },
    /// What the person reviewed of two compared folders.
    Sync(Arc<crate::sync::Sync>),
}

impl Job {
    /// What it copies or writes on the server.
    fn remote(&self) -> &RemotePath {
        match self {
            Job::Download { remote, .. } | Job::Upload { remote, .. } => remote,
            Job::Sync(sync) => &sync.remote,
        }
    }
}

/// What to do with a file that already exists where it goes: the window asked once for the
/// batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenExists {
    Replace,
    Skip,
    /// Continue it: what is there is taken as the start of the file.
    Resume,
    /// Keep it, and give the new one the first free name: `report (2).pdf`. A folder that
    /// exists is not renamed: this is asked of each file in it.
    Rename,
    /// Replace it only when the source was changed after it, by more than the times' precision
    /// ([`file_times::TOLERANCE_SECS`]). It is kept when either time is not known.
    NewerOnly,
}

/// Why a transfer waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// Behind others: two already run on its server's connection.
    InLine,
    /// The server allows no more sessions on its connection; it starts when one is free. Never
    /// fails for this, and never opens a second connection by itself (ADR-021).
    NoFreeSession { message: String },
}

/// A transfer's lifecycle: one enum, its transitions in [`Transfers`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferState {
    Queued {
        waiting: Waiting,
    },
    Running {
        done: u64,
        /// `None` until the folder's size is known.
        total: Option<u64>,
        bytes_per_second: u64,
    },
    /// Stopped by the person; resuming continues from `done`.
    Paused {
        done: u64,
        total: Option<u64>,
    },
    Done {
        bytes: u64,
        files: u64,
        /// What a synchronisation did besides; `None` for any other transfer.
        sync: Option<SyncCounts>,
    },
    /// Nothing is tried again on its own; resuming continues from what arrived.
    Failed {
        failure: TransferFailure,
    },
    Cancelled,
}

/// Why a transfer failed: the two ways its server can go away mid-transfer, told apart for the
/// window to say them in the person's language, and anything else as the core words it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferFailure {
    /// The connection to `server` ended while `path` was being transferred.
    ConnectionLost { path: String, server: String },
    /// `server` closed the file channel `path` was being transferred on; the connection stayed.
    ChannelClosed { path: String, server: String },
    /// A synchronisation went through its list and `failed` of its entries could not be done
    /// ([`Transfers::sync_problems`] names them). Trying again tries only those, and the
    /// deletions, which wait for every copy.
    SyncInPart { failed: u32 },
    /// It was to start while an update of the app was being installed, which would have cut it
    /// (SSH-424). It can be tried again if the update is not installed.
    UpdateInstalling,
    /// Anything else, in the person's terms.
    Other { message: String },
}

/// What a synchronisation did, besides the files it copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncCounts {
    /// Files and folders.
    pub deleted: u32,
    /// Entries left as they were, having changed since they were compared.
    pub skipped: u32,
    /// Files copied whose time the destination did not keep: compared again, they show as
    /// different.
    pub times_not_kept: u32,
}

/// An entry of a synchronisation that is not as its list said it would be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncProblem {
    /// Below the folders compared.
    pub path: String,
    pub what: SyncTrouble,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncTrouble {
    /// It changed on either side since it was compared, so it was left as it is.
    Changed,
    /// The folder was not deleted: something is in it.
    NotEmpty,
    TimeNotKept,
    Failed {
        message: String,
    },
}

impl From<FilesError> for TransferFailure {
    fn from(error: FilesError) -> Self {
        match error {
            FilesError::ConnectionLost { path, server } => {
                TransferFailure::ConnectionLost { path, server }
            }
            FilesError::ChannelClosed { path, server } => {
                TransferFailure::ChannelClosed { path, server }
            }
            FilesError::UpdateInstalling(_) => TransferFailure::UpdateInstalling,
            other @ (FilesError::NotSsh
            | FilesError::Unavailable(_)
            | FilesError::Unresolved(_)
            | FilesError::NeedsPerson { .. }
            | FilesError::NoFreeSession(_)
            | FilesError::NoSftp(_)
            | FilesError::StartLost { .. }
            | FilesError::StartClosed { .. }
            | FilesError::NoSuchFile { .. }
            | FilesError::PermissionDenied { .. }
            | FilesError::Failed { .. }
            | FilesError::UploadNotProtected { .. }
            | FilesError::UnsafeName { .. }
            | FilesError::NotARegularFile { .. }
            | FilesError::TimedOut { .. }
            | FilesError::MayHaveRun { .. }
            | FilesError::NoShellInContainer { .. }
            | FilesError::ContainerLacks { .. }
            | FilesError::StartupFileNotLogin { .. }
            | FilesError::Local { .. }
            | FilesError::UnknownNameEncoding(_)
            | FilesError::NotInNameEncoding { .. }) => TransferFailure::Other {
                message: other.to_string(),
            },
        }
    }
}

impl std::fmt::Display for TransferFailure {
    /// In English, as [`FilesError`] says the same.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransferFailure::ConnectionLost { path, server } => FilesError::ConnectionLost {
                path: path.clone(),
                server: server.clone(),
            }
            .fmt(f),
            TransferFailure::ChannelClosed { path, server } => FilesError::ChannelClosed {
                path: path.clone(),
                server: server.clone(),
            }
            .fmt(f),
            TransferFailure::SyncInPart { failed } => {
                write!(f, "{failed} files or folders could not be synchronised")
            }
            TransferFailure::UpdateInstalling => UpdateInstalling.fmt(f),
            TransferFailure::Other { message } => f.write_str(message),
        }
    }
}

impl TransferState {
    fn is_finished(&self) -> bool {
        match self {
            TransferState::Done { .. }
            | TransferState::Failed { .. }
            | TransferState::Cancelled => true,
            TransferState::Queued { .. }
            | TransferState::Running { .. }
            | TransferState::Paused { .. } => false,
        }
    }
}

/// A transfer, as a window lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferSummary {
    pub id: TransferId,
    pub connection: ConnectionKey,
    pub job: Job,
    pub state: TransferState,
}

/// A transfer's state changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferEvent {
    pub id: TransferId,
    pub state: TransferState,
}

struct Entry {
    connection: ConnectionKey,
    link: Link,
    job: Job,
    exists: WhenExists,
    state: TransferState,
    /// Set while running: asks the running task to stop (pause or cancel).
    stop: Option<Arc<Stop>>,
    memory: Memory,
    /// The last time it was added or tried again; a pause is none.
    start: StartId,
}

/// What a transfer did so far, for it to go on after a pause or a failure.
#[derive(Default)]
struct Remembered {
    /// Uploads whose file waits in its staging on the server, by where they go.
    uploads: HashMap<RemotePath, SftpUpload>,
    /// The files that arrived whole, by their path in what is transferred.
    finished: HashSet<PathBuf>,
    /// The downloads left in part, and the name each has here.
    partial: HashMap<PathBuf, OsString>,
    /// How each step of a synchronisation went, by its place in the list.
    steps: BTreeMap<usize, sync::Went>,
}

type Memory = Arc<Mutex<Remembered>>;

fn remembered(memory: &Memory) -> std::sync::MutexGuard<'_, Remembered> {
    memory
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

async fn remove_pending(files: &Files, memory: Memory) {
    let pending = std::mem::take(&mut remembered(&memory).uploads);
    for upload in pending.into_values() {
        upload.cleanup(files).await;
    }
}

/// What a transfer holds of its server (SSH-204): its files, and so their connection, while it
/// has work left (queued, running or paused); once it is done, failed or cancelled, only whose
/// they were, so that the connection closes when nothing else uses it and a retry opens them
/// again, asking what a new connection asks.
enum Link {
    Held(Arc<Files>),
    Released(Whose),
}

impl Entry {
    /// Moves to `state`: the one place an entry's state changes, which lets go of its files
    /// once it is finished.
    fn settle(&mut self, state: TransferState) {
        if state.is_finished()
            && let Link::Held(files) = &self.link
        {
            self.link = Link::Released(files.whose());
        }
        self.state = state;
    }

    /// Its files, while it holds them.
    fn files(&self) -> Option<Arc<Files>> {
        match &self.link {
            Link::Held(files) => Some(files.clone()),
            Link::Released(_) => None,
        }
    }
}

#[derive(Default)]
struct Stop {
    requested: AtomicBool,
    /// What the stop means once the task stopped.
    cancel: AtomicBool,
}

#[derive(Default)]
struct Queue {
    next: u64,
    entries: HashMap<TransferId, Entry>,
    /// Queued transfers, oldest first.
    order: VecDeque<TransferId>,
    listeners: Vec<mpsc::UnboundedSender<TransferEvent>>,
    /// The staging of failed uploads cleared from the list while nothing held their server's
    /// files: removed once a transfer opens those files again.
    left: Vec<LeftStage>,
    /// The last start of any transfer.
    last_start: u64,
    /// Nothing more starts ([`Transfers::hold`]).
    held: bool,
}

struct LeftStage {
    connection: ConnectionKey,
    whose: Whose,
    stage: SftpUpload,
}

impl Queue {
    fn new_start(&mut self) -> StartId {
        self.last_start += 1;
        StartId(self.last_start)
    }

    /// Where a transfer that starts, or is tried again, is now: queued, or refused while an
    /// update of the app is installed. The caller settles it and announces it.
    fn starts(&mut self, id: TransferId) -> TransferState {
        if self.held {
            return TransferState::Failed {
                failure: TransferFailure::UpdateInstalling,
            };
        }
        self.order.push_back(id);
        TransferState::Queued {
            waiting: Waiting::InLine,
        }
    }

    /// Removes, in the background, the staging left on `files`' server for them.
    fn remove_left(&mut self, connection: &ConnectionKey, files: &Arc<Files>) {
        let whose = files.whose();
        let (theirs, others) = std::mem::take(&mut self.left)
            .into_iter()
            .partition::<Vec<_>, _>(|left| left.connection == *connection && left.whose == whose);
        self.left = others;
        if theirs.is_empty() {
            return;
        }
        let files = files.clone();
        tokio::spawn(async move {
            for left in theirs {
                left.stage.cleanup(&files).await;
            }
        });
    }
}

/// The core's transfers, for every window. Cloning it shares them.
#[derive(Clone, Default)]
pub struct Transfers {
    queue: Arc<Mutex<Queue>>,
}

impl Transfers {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Every change of every transfer, from now on.
    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<TransferEvent> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.lock().listeners.push(sender);
        receiver
    }

    /// Every transfer, oldest first.
    pub fn list(&self) -> Vec<TransferSummary> {
        let queue = self.lock();
        let mut list: Vec<TransferSummary> = queue
            .entries
            .iter()
            .map(|(id, entry)| TransferSummary {
                id: *id,
                connection: entry.connection.clone(),
                job: entry.job.clone(),
                state: entry.state.clone(),
            })
            .collect();
        list.sort_by_key(|summary| summary.id);
        list
    }

    /// The transfers with work left, a paused one included.
    pub(crate) fn unfinished(&self) -> Vec<(TransferId, StartId)> {
        let queue = self.lock();
        queue
            .entries
            .iter()
            .filter(|(_, entry)| !entry.state.is_finished())
            .map(|(id, entry)| (*id, entry.start))
            .collect()
    }

    /// From now until `held` is `false` again, one that is added or tried again fails at once
    /// ([`TransferFailure::UpdateInstalling`]). Those with work left go on.
    pub(crate) fn hold(&self, held: bool) {
        self.lock().held = held;
    }

    pub fn state(&self, id: TransferId) -> Option<TransferState> {
        self.lock()
            .entries
            .get(&id)
            .map(|entry| entry.state.clone())
    }

    /// The entries of the synchronisation `id` that were skipped, failed or did not keep their
    /// time, so far.
    pub fn sync_problems(&self, id: TransferId) -> Vec<SyncProblem> {
        let queue = self.lock();
        match queue.entries.get(&id) {
            Some(Entry {
                job: Job::Sync(sync),
                memory,
                ..
            }) => sync::problems(sync, &remembered(memory).steps),
            Some(_) | None => Vec::new(),
        }
    }

    /// Adds a transfer on `files`' connection (`connection` names it), queued; it starts when
    /// its connection has room.
    pub fn add(
        &self,
        connection: ConnectionKey,
        files: Arc<Files>,
        job: Job,
        exists: WhenExists,
    ) -> TransferId {
        let id = {
            let mut queue = self.lock();
            queue.next += 1;
            let id = TransferId(queue.next);
            let state = queue.starts(id);
            queue.remove_left(&connection, &files);
            let mut entry = Entry {
                connection,
                link: Link::Held(files),
                job,
                exists,
                state: state.clone(),
                stop: None,
                memory: Memory::default(),
                start: queue.new_start(),
            };
            entry.settle(state.clone());
            queue.entries.insert(id, entry);
            announce(&mut queue, id, state);
            id
        };
        self.schedule();
        id
    }

    /// Cancels a transfer: a queued or paused one at once, a running one once it stopped (an
    /// upload's partial file is removed). A finished one is left as it is.
    pub fn cancel(&self, id: TransferId) {
        self.stop(id, true);
    }

    /// Pauses a running or queued transfer; [`Transfers::resume`] continues it.
    pub fn pause(&self, id: TransferId) {
        self.stop(id, false);
    }

    fn stop(&self, id: TransferId, cancel: bool) {
        let mut queue = self.lock();
        let Some(entry) = queue.entries.get_mut(&id) else {
            return;
        };
        let next = match (&entry.state, &entry.stop) {
            (TransferState::Running { .. }, Some(stop)) => {
                stop.cancel.store(cancel, Ordering::SeqCst);
                stop.requested.store(true, Ordering::SeqCst);
                None
            }
            (TransferState::Queued { .. } | TransferState::Paused { .. }, _) => Some(if cancel {
                TransferState::Cancelled
            } else {
                match entry.state {
                    TransferState::Paused { done, total } => TransferState::Paused { done, total },
                    _ => TransferState::Paused {
                        done: 0,
                        total: None,
                    },
                }
            }),
            (
                TransferState::Running { .. }
                | TransferState::Done { .. }
                | TransferState::Failed { .. }
                | TransferState::Cancelled,
                _,
            ) => None,
        };
        if let Some(state) = next {
            let partial = if cancel {
                entry.files().map(|files| (files, entry.memory.clone()))
            } else {
                None
            };
            entry.settle(state.clone());
            queue.order.retain(|queued| *queued != id);
            announce(&mut queue, id, state);
            drop(queue);
            if let Some((files, memory)) = partial {
                tokio::spawn(async move {
                    remove_pending(&files, memory).await;
                });
            }
        }
    }

    /// Continues a paused transfer from what is already there. A failed one holds no
    /// connection any more: [`Core::resume_transfer`](crate::Core::resume_transfer) opens its
    /// files again and tries it again.
    pub fn resume(&self, id: TransferId) {
        {
            let mut queue = self.lock();
            let Some(entry) = queue.entries.get_mut(&id) else {
                return;
            };
            match (&entry.state, &entry.link) {
                (TransferState::Paused { .. }, Link::Held(_)) => {
                    let state = TransferState::Queued {
                        waiting: Waiting::InLine,
                    };
                    entry.settle(state.clone());
                    queue.order.push_back(id);
                    announce(&mut queue, id, state);
                }
                (TransferState::Paused { .. }, Link::Released(_))
                | (
                    TransferState::Queued { .. }
                    | TransferState::Running { .. }
                    | TransferState::Done { .. }
                    | TransferState::Failed { .. }
                    | TransferState::Cancelled,
                    _,
                ) => return,
            }
        }
        self.schedule();
    }

    /// The server and whose files a failed transfer needs opened again to be tried again;
    /// `None` for any other.
    pub(crate) fn to_reopen(&self, id: TransferId) -> Option<(ConnectionKey, Whose)> {
        let queue = self.lock();
        let entry = queue.entries.get(&id)?;
        match (&entry.state, &entry.link) {
            (TransferState::Failed { .. }, Link::Released(whose)) => {
                Some((entry.connection.clone(), whose.clone()))
            }
            (TransferState::Failed { .. }, Link::Held(_))
            | (
                TransferState::Queued { .. }
                | TransferState::Running { .. }
                | TransferState::Paused { .. }
                | TransferState::Done { .. }
                | TransferState::Cancelled,
                _,
            ) => None,
        }
    }

    /// Tries a failed transfer again on `files`, opened again for it, from what is already
    /// there. Anything else is left as it is (and `files` dropped).
    pub(crate) fn retry_on(&self, id: TransferId, files: Arc<Files>) {
        {
            let mut queue = self.lock();
            match queue.entries.get(&id).map(|entry| &entry.state) {
                Some(TransferState::Failed { .. }) => {}
                Some(
                    TransferState::Queued { .. }
                    | TransferState::Running { .. }
                    | TransferState::Paused { .. }
                    | TransferState::Done { .. }
                    | TransferState::Cancelled,
                )
                | None => return,
            }
            let state = queue.starts(id);
            let start = queue.new_start();
            let Some(entry) = queue.entries.get_mut(&id) else {
                return;
            };
            entry.start = start;
            entry.link = Link::Held(files.clone());
            entry.settle(state.clone());
            let connection = entry.connection.clone();
            queue.remove_left(&connection, &files);
            announce(&mut queue, id, state);
        }
        self.schedule();
    }

    /// Starts every queued transfer whose connection has room, in queue order.
    fn schedule(&self) {
        let mut queue = self.lock();
        let mut running: HashMap<ConnectionKey, usize> = HashMap::new();
        for entry in queue.entries.values() {
            if matches!(entry.state, TransferState::Running { .. }) {
                *running.entry(entry.connection.clone()).or_default() += 1;
            }
        }
        let queued: Vec<TransferId> = queue.order.iter().copied().collect();
        for id in queued {
            let Some(entry) = queue.entries.get_mut(&id) else {
                continue;
            };
            // Only one with work left is queued, and it holds its files.
            let Some(files) = entry.files() else {
                continue;
            };
            let count = running.entry(entry.connection.clone()).or_default();
            if *count >= RUNNING_PER_CONNECTION {
                continue;
            }
            *count += 1;
            let stop = Arc::new(Stop::default());
            entry.stop = Some(stop.clone());
            let state = TransferState::Running {
                done: 0,
                total: None,
                bytes_per_second: 0,
            };
            entry.settle(state.clone());
            let work = Work {
                files,
                job: entry.job.clone(),
                exists: entry.exists,
                stop,
                progress: Arc::new(Progress::default()),
                memory: entry.memory.clone(),
            };
            queue.order.retain(|queued| *queued != id);
            announce(&mut queue, id, state);
            let transfers = self.clone();
            tokio::spawn(async move { transfers.run(id, work).await });
        }
    }

    async fn run(&self, id: TransferId, work: Work) {
        let reporter = {
            let transfers = self.clone();
            let progress = work.progress.clone();
            tokio::spawn(async move { transfers.report(id, progress).await })
        };
        let result = work.run().await;
        reporter.abort();
        let done = work.progress.done.load(Ordering::SeqCst);
        let total = work.progress.total();
        let next = {
            let mut queue = self.lock();
            let Some(entry) = queue.entries.get_mut(&id) else {
                return;
            };
            entry.stop = None;
            let state = match result {
                Ok(Finished::Whole { sync }) => TransferState::Done {
                    bytes: done,
                    files: work.progress.files.load(Ordering::SeqCst),
                    sync,
                },
                Ok(Finished::InPart { failed }) => TransferState::Failed {
                    failure: TransferFailure::SyncInPart { failed },
                },
                Ok(Finished::Stopped) if work.stop.cancel.load(Ordering::SeqCst) => {
                    TransferState::Cancelled
                }
                Ok(Finished::Stopped) => TransferState::Paused { done, total },
                Err(FilesError::NoFreeSession(message)) => {
                    // Back to the head of the queue: waiting never fails it (ADR-021).
                    queue.order.push_front(id);
                    TransferState::Queued {
                        waiting: Waiting::NoFreeSession { message },
                    }
                }
                Err(error) => TransferState::Failed {
                    failure: error.into(),
                },
            };
            let waiting = matches!(state, TransferState::Queued { .. });
            if let Some(entry) = queue.entries.get_mut(&id) {
                entry.settle(state.clone());
            }
            announce(&mut queue, id, state.clone());
            (state, waiting)
        };
        if matches!(
            next.0,
            TransferState::Cancelled | TransferState::Done { .. }
        ) {
            remove_pending(&work.files, work.memory.clone()).await;
        }
        if next.1 {
            // A free session is looked for again shortly; the others may start meanwhile.
            let transfers = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(RETRY_FREE_SESSION).await;
                transfers.schedule();
            });
        }
        self.schedule();
    }

    /// Says how a running transfer goes, twice a second, with its speed over the last second.
    async fn report(&self, id: TransferId, progress: Arc<Progress>) {
        let mut last = (Instant::now(), progress.done.load(Ordering::SeqCst));
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let done = progress.done.load(Ordering::SeqCst);
            let elapsed = last.0.elapsed().as_secs_f64().max(0.001);
            let speed = ((done.saturating_sub(last.1)) as f64 / elapsed) as u64;
            last = (Instant::now(), done);
            let mut queue = self.lock();
            let Some(entry) = queue.entries.get_mut(&id) else {
                return;
            };
            if !matches!(entry.state, TransferState::Running { .. }) {
                return;
            }
            let state = TransferState::Running {
                done,
                total: progress.total(),
                bytes_per_second: speed,
            };
            entry.settle(state.clone());
            announce(&mut queue, id, state);
        }
    }

    /// Waits until every transfer is finished (done, failed or cancelled) or paused.
    pub async fn settled(&self) {
        let mut events = self.subscribe();
        loop {
            let busy = self.lock().entries.values().any(|entry| {
                matches!(
                    entry.state,
                    TransferState::Queued { .. } | TransferState::Running { .. }
                )
            });
            if !busy {
                return;
            }
            if events.recv().await.is_none() {
                return;
            }
        }
    }

    /// Forgets the finished transfers. Returns how many.
    ///
    /// A failed upload's staging on the server goes with it: removed now through a transfer
    /// that holds the same files, or once one opens them again (a failed transfer holds no
    /// connection).
    pub fn clear_finished(&self) -> usize {
        let mut queue = self.lock();
        let finished: Vec<TransferId> = queue
            .entries
            .iter()
            .filter(|(_, entry)| entry.state.is_finished())
            .map(|(id, _)| *id)
            .collect();
        for id in &finished {
            let Some(entry) = queue.entries.remove(id) else {
                continue;
            };
            let stages = std::mem::take(&mut remembered(&entry.memory).uploads);
            let whose = match &entry.link {
                Link::Held(files) => files.whose(),
                Link::Released(whose) => whose.clone(),
            };
            queue
                .left
                .extend(stages.into_values().map(|stage| LeftStage {
                    connection: entry.connection.clone(),
                    whose: whose.clone(),
                    stage,
                }));
        }
        let holders: Vec<(ConnectionKey, Arc<Files>)> = queue
            .entries
            .values()
            .filter_map(|entry| Some((entry.connection.clone(), entry.files()?)))
            .collect();
        for (connection, files) in holders {
            queue.remove_left(&connection, &files);
        }
        finished.len()
    }
}

fn announce(queue: &mut Queue, id: TransferId, state: TransferState) {
    queue.listeners.retain(|listener| {
        listener
            .send(TransferEvent {
                id,
                state: state.clone(),
            })
            .is_ok()
    });
}

#[derive(Default)]
struct Progress {
    done: AtomicU64,
    /// `u64::MAX` while not known.
    total: AtomicU64,
    files: AtomicU64,
}

impl Progress {
    fn total(&self) -> Option<u64> {
        match self.total.load(Ordering::SeqCst) {
            u64::MAX => None,
            total => Some(total),
        }
    }
}

enum Finished {
    Whole {
        sync: Option<SyncCounts>,
    },
    /// A synchronisation some of whose entries failed.
    InPart {
        failed: u32,
    },
    Stopped,
}

struct DownloadFile {
    remote: RemotePath,
    relative: PathBuf,
    size: u64,
    /// When the server says it changed.
    modified: Option<u32>,
}

/// One transfer's work, on a channel of its own.
struct Work {
    files: Arc<Files>,
    job: Job,
    exists: WhenExists,
    stop: Arc<Stop>,
    progress: Arc<Progress>,
    memory: Memory,
}

impl Work {
    fn stopped(&self) -> bool {
        self.stop.requested.load(Ordering::SeqCst)
    }

    async fn run(&self) -> Result<Finished, FilesError> {
        self.progress.total.store(u64::MAX, Ordering::SeqCst);
        // Without SFTP each file goes by SCP, on a channel of its own (SSH-57).
        let session = if self.files.without_sftp_subsystem() {
            None
        } else {
            Some(
                self.files
                    .queued_transfer_session(self.job.remote())
                    .await?,
            )
        };
        let result = match &self.job {
            Job::Download { remote, local } => self.download(session.as_ref(), remote, local).await,
            Job::Upload { local, remote } => self.upload(session.as_ref(), local, remote).await,
            Job::Sync(sync) => self.sync(session.as_ref(), sync).await,
        };
        if let Some(session) = session {
            let _ = session.sftp.close().await;
        }
        result
    }

    /// Every regular file under `remote` (itself, if it is one) with its size, and the
    /// folders to make, walked on the explorer's channel. Nothing that is not a regular file is
    /// transferred.
    async fn remote_tree(
        &self,
        remote: &RemotePath,
    ) -> Result<(Vec<PathBuf>, Vec<DownloadFile>), FilesError> {
        let metadata = self.files.lstat(remote).await?;
        match metadata.kind {
            EntryKind::File => {
                return Ok((
                    Vec::new(),
                    vec![DownloadFile {
                        remote: remote.clone(),
                        relative: PathBuf::new(),
                        size: metadata.size.unwrap_or(0),
                        modified: metadata.modified,
                    }],
                ));
            }
            EntryKind::Folder => {}
            kind => {
                return Err(FilesError::NotARegularFile {
                    path: remote.display(),
                    kind,
                });
            }
        }
        let (mut folders, mut files) = (vec![PathBuf::new()], Vec::new());
        let mut pending = vec![(remote.clone(), PathBuf::new())];
        while let Some((folder, relative)) = pending.pop() {
            let mut entries = self.files.list(&folder);
            while let Some(batch) = entries.recv().await {
                for entry in batch? {
                    if !matches!(entry.metadata.kind, EntryKind::File | EntryKind::Folder) {
                        continue;
                    }
                    let name = child_name(&entry.name, || self.files.name_text_exact(&entry.name))
                        .map_err(|_| FilesError::UnsafeName {
                            folder: folder.display(),
                            name: String::from_utf8_lossy(&entry.name).into_owned(),
                        })?;
                    let path = folder.join(&entry.name);
                    let relative = relative.join(name);
                    match entry.metadata.kind {
                        EntryKind::Folder => {
                            folders.push(relative.clone());
                            pending.push((path, relative));
                        }
                        EntryKind::File => files.push(DownloadFile {
                            remote: path,
                            relative,
                            size: entry.metadata.size.unwrap_or(0),
                            modified: entry.metadata.modified,
                        }),
                        // Links, FIFOs, sockets and devices are left: never opened.
                        EntryKind::Link
                        | EntryKind::Fifo
                        | EntryKind::Socket
                        | EntryKind::CharDevice
                        | EntryKind::BlockDevice
                        | EntryKind::Unknown => {}
                    }
                }
            }
        }
        Ok((folders, files))
    }

    async fn download(
        &self,
        session: Option<&TransferSession>,
        remote: &RemotePath,
        local: &Path,
    ) -> Result<Finished, FilesError> {
        let (folders, files) = self.remote_tree(remote).await?;
        self.progress
            .total
            .store(files.iter().map(|file| file.size).sum(), Ordering::SeqCst);
        let destination = Destination::open(local.to_owned(), folders).await?;
        for DownloadFile {
            remote: path,
            relative,
            size,
            modified,
        } in files
        {
            if self.stopped() {
                return Ok(Finished::Stopped);
            }
            if self.already(&relative, size) {
                continue;
            }
            let place = destination.place(relative.clone());
            // What this transfer left in part is its own: it goes on, whatever the choice for
            // the files that were there.
            let left = remembered(&self.memory).partial.get(&relative).cloned();
            let (place, exists) = match left {
                Some(name) => (place.with_file_name(name), WhenExists::Resume),
                None => (place, self.exists),
            };
            let Some(Prepared {
                stage,
                mut output,
                previous,
                start,
                existed,
            }) = destination
                .prepare(place, exists, session.is_some(), size, modified)
                .await?
            else {
                self.progress.done.fetch_add(size, Ordering::SeqCst);
                continue;
            };
            let target = stage.path();
            let start = if let Some(previous) = previous {
                tokio::io::copy(&mut previous.take(size), &mut output)
                    .await
                    .map_err(|error| local_error(target, &error))?
            } else {
                start
            };
            self.progress.done.fetch_add(start, Ordering::SeqCst);
            let before = self.progress.done.load(Ordering::SeqCst);
            let result = self.fetch(session, &path, target, start, &mut output).await;
            // Keep the bytes that arrived for pause and retry, even after a channel fails.
            let mut landed = None;
            if result.is_ok() || self.progress.done.load(Ordering::SeqCst) > before {
                output
                    .flush()
                    .await
                    .map_err(|error| local_error(target, &error))?;
                drop(output);
                landed = stage.publish(Landing::of(exists, existed)).await?;
                if let Some(name) = &landed {
                    remembered(&self.memory)
                        .partial
                        .insert(relative.clone(), name.clone());
                }
            }
            if result? {
                return Ok(Finished::Stopped);
            }
            if landed.is_some() {
                self.finished(relative);
            }
        }
        Ok(Finished::Whole { sync: None })
    }

    /// Whether the file at `relative` arrived whole before a pause or a failure: it counts, and
    /// is not transferred again.
    fn already(&self, relative: &Path, size: u64) -> bool {
        let finished = remembered(&self.memory).finished.contains(relative);
        if finished {
            self.progress.done.fetch_add(size, Ordering::SeqCst);
            self.progress.files.fetch_add(1, Ordering::SeqCst);
        }
        finished
    }

    fn finished(&self, relative: PathBuf) {
        let mut memory = remembered(&self.memory);
        memory.partial.remove(&relative);
        memory.finished.insert(relative);
        self.progress.files.fetch_add(1, Ordering::SeqCst);
    }

    /// Reads the server's file `path` into `output`, the local file shown as `target`, from
    /// its byte `start` on; whether it was stopped before the end.
    async fn fetch(
        &self,
        session: Option<&TransferSession>,
        path: &RemotePath,
        target: &Path,
        start: u64,
        output: &mut tokio::fs::File,
    ) -> Result<bool, FilesError> {
        if let Some(session) = session {
            return self
                .download_sftp(session, path, target, start, output)
                .await;
        }
        // SCP sends a file whole: it starts again from the beginning.
        self.files
            .scp_download(
                crate::routes::Asker::App,
                path,
                (target, output),
                &|bytes| {
                    self.progress.done.fetch_add(bytes, Ordering::SeqCst);
                },
                &|| self.stopped(),
            )
            .await
            .map(|(_, stopped)| stopped)
    }

    async fn download_sftp(
        &self,
        session: &TransferSession,
        path: &RemotePath,
        target: &Path,
        start: u64,
        output: &mut tokio::fs::File,
    ) -> Result<bool, FilesError> {
        let mut input = match session
            .sftp
            .open_with_flags(path.as_bytes(), OpenFlags::READ)
            .await
        {
            Ok(input) => input,
            Err(error) => return Err(session.sftp_failed(path, error).await),
        };
        if start > 0
            && let Err(error) = input.seek(SeekFrom::Start(start)).await
        {
            return Err(session.io_failed(path, &error).await);
        }
        let mut buffer = vec![0u8; CHUNK];
        while !self.stopped() {
            let read = match input.read(&mut buffer).await {
                Ok(read) => read,
                Err(error) => return Err(session.io_failed(path, &error).await),
            };
            if read == 0 {
                return Ok(false);
            }
            output
                .write_all(&buffer[..read])
                .await
                .map_err(|error| local_error(target, &error))?;
            self.progress.done.fetch_add(read as u64, Ordering::SeqCst);
        }
        Ok(true)
    }

    async fn upload(
        &self,
        session: Option<&TransferSession>,
        local: &Path,
        remote: &RemotePath,
    ) -> Result<Finished, FilesError> {
        let (folders, files) = local_tree(local).await?;
        self.progress
            .total
            .store(files.iter().map(|(_, size)| size).sum(), Ordering::SeqCst);
        let remote_of = |path: &Path| -> RemotePath {
            let mut target = remote.clone();
            if let Ok(relative) = path.strip_prefix(local) {
                for part in relative.components() {
                    target = target.join(part.as_os_str().to_string_lossy().as_bytes());
                }
            }
            target
        };
        for folder in &folders {
            let target = remote_of(folder);
            if self.files.lstat(&target).await.is_err() {
                self.files.make_folder(&target).await?;
            }
        }
        for (path, size) in files {
            if self.stopped() {
                return Ok(Finished::Stopped);
            }
            if self.already(&path, size) {
                continue;
            }
            let target = remote_of(&path);
            let input = tokio::fs::File::open(&path)
                .await
                .map_err(|error| local_error(&path, &error))?;
            // When nothing can be asked about it, the file lands only where nothing is.
            let there = match self.exists {
                WhenExists::Replace | WhenExists::Resume | WhenExists::Rename => None,
                WhenExists::Skip | WhenExists::NewerOnly => self.files.lstat(&target).await.ok(),
            };
            if let Some(there) = &there {
                let changed = input.metadata().await.and_then(|data| data.modified());
                let changed = file_times::of_local(changed.ok());
                if self.exists == WhenExists::Skip || !file_times::newer(changed, there.modified) {
                    self.progress.done.fetch_add(size, Ordering::SeqCst);
                    continue;
                }
            }
            let Some((stage, written)) = self.send(session, &path, input, &target).await? else {
                return Ok(Finished::Stopped);
            };
            let landing = Landing::of(self.exists, there.is_some());
            let landed = stage
                .land(&self.files, &target, landing, None, written)
                .await;
            // Its staging is kept only for a failure that trying again can go on from.
            if !matches!(landed, Ok(Some(_)))
                && (landed.is_ok() || matches!(stage, Stage::Shell(_)))
            {
                stage.discard(&self.files).await;
            }
            if landed.is_ok() {
                remembered(&self.memory).uploads.remove(&target);
            }
            if landed?.is_some() {
                self.finished(path);
            }
        }
        Ok(Finished::Whole { sync: None })
    }

    /// Sends the local file `path`, opened as `input`, to a staging beside `target`: the staged
    /// file and its bytes, or `None` when it was stopped before the end. An SFTP upload that
    /// was stopped or failed goes on from its staging the next time.
    async fn send(
        &self,
        session: Option<&TransferSession>,
        path: &Path,
        mut input: tokio::fs::File,
        target: &RemotePath,
    ) -> Result<Option<(Stage, u64)>, FilesError> {
        let Some(session) = session else {
            let staged = self
                .files
                .scp_stage(
                    crate::routes::Asker::App,
                    (path, input),
                    target,
                    &|bytes| {
                        self.progress.done.fetch_add(bytes, Ordering::SeqCst);
                    },
                    &|| self.stopped(),
                )
                .await?;
            return Ok(staged.map(|(stage, bytes)| (Stage::Shell(stage), bytes)));
        };
        let source = Source::of(&input, path).await?;
        let previous = remembered(&self.memory).uploads.get(target).cloned();
        let resumed = if let Some(stage) = previous.as_ref() {
            stage.resume(&self.files, session, source).await?
        } else {
            None
        };
        let (stage, mut output, start) = match (previous, resumed) {
            (Some(stage), Some((output, start))) => (stage, output, start),
            (previous, None) => {
                if let Some(stage) = previous {
                    stage.cleanup(&self.files).await;
                }
                let (stage, output) =
                    SftpUpload::create(&self.files, session, target, source).await?;
                remembered(&self.memory)
                    .uploads
                    .insert(target.clone(), stage.clone());
                (stage, output, 0)
            }
            (None, Some(_)) => unreachable!("only a previous stage can resume"),
        };
        input
            .seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|error| local_error(path, &error))?;
        self.progress.done.fetch_add(start, Ordering::SeqCst);
        let mut buffer = vec![0u8; CHUNK];
        let mut written = start;
        loop {
            if self.stopped() {
                if let Err(error) = output.shutdown().await {
                    return Err(session.write_failed(&mut output, target, &error).await);
                }
                stage.confirm(written);
                return Ok(None);
            }
            let read = input
                .read(&mut buffer)
                .await
                .map_err(|error| local_error(path, &error))?;
            if read == 0 {
                break;
            }
            if let Err(error) = output.write_all(&buffer[..read]).await {
                return Err(session.write_failed(&mut output, target, &error).await);
            }
            let before = written;
            written += read as u64;
            self.progress.done.fetch_add(read as u64, Ordering::SeqCst);
            // Now and then every write in flight is waited for, so that an upload whose
            // channel is lost continues from there instead of from the start.
            if before / CHECKPOINT != written / CHECKPOINT {
                if let Err(error) = output.flush().await {
                    return Err(session.write_failed(&mut output, target, &error).await);
                }
                stage.confirm(written);
            }
        }
        if let Err(error) = output.shutdown().await {
            return Err(session.write_failed(&mut output, target, &error).await);
        }
        stage.confirm(written);
        Ok(Some((Stage::Sftp(stage), written)))
    }
}

/// Every regular file under `local` (itself, if it is one) with its size, and the folders to
/// make. Links are not followed.
async fn local_tree(local: &Path) -> Result<(Vec<PathBuf>, Vec<(PathBuf, u64)>), FilesError> {
    let metadata = tokio::fs::symlink_metadata(local)
        .await
        .map_err(|error| local_error(local, &error))?;
    if metadata.is_file() {
        return Ok((Vec::new(), vec![(local.to_path_buf(), metadata.len())]));
    }
    let (mut folders, mut files) = (vec![local.to_path_buf()], Vec::new());
    let mut pending = vec![local.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let mut entries = tokio::fs::read_dir(&folder)
            .await
            .map_err(|error| local_error(&folder, &error))?;
        while let Some(entry) = entries
            .next_entry()
            .await
            .map_err(|error| local_error(&folder, &error))?
        {
            let path = entry.path();
            let kind = entry
                .file_type()
                .await
                .map_err(|error| local_error(&path, &error))?;
            if kind.is_dir() {
                folders.push(path.clone());
                pending.push(path);
            } else if kind.is_file() {
                let size = entry
                    .metadata()
                    .await
                    .map_err(|error| local_error(&path, &error))?
                    .len();
                files.push((path, size));
            }
        }
    }
    folders.sort();
    Ok((folders, files))
}
