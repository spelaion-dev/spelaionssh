//! The local SQLite file: audit entries, the workspace to restore, recent and pinned
//! connections, and the connections agents propose (ADR-013, ADR-035).
//!
//! - One file, `ssh/state.db` in the personal folder, in WAL mode: the desktop app and
//!   `spelaionssh mcp` read and write it at the same time.
//! - Migrations are numbered and run when the file is opened. A file written by a newer
//!   version is refused and left untouched ([`StoreError::NewerVersion`]).
//! - Typed functions only: no SQL leaves the crate.
//! - Never a secret, never a session's output. Losing the file loses history and layout,
//!   never a connection: connections are files.
//!
//! [`Store`] is a handle to an actor: one thread owns the SQLite connection and runs the
//! calls of every clone in order, so the store can be shared across tasks without a lock.

mod audit;
mod database;
mod error;
mod migrations;
mod proposals;
mod recent;
mod workspace;

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::SystemTime;

use tokio::sync::oneshot;

pub use crate::audit::{
    AuditAction, AuditClearable, AuditCleared, AuditEntry, AuditOutcome, AuditPage, AuditQuery,
    AuditRecord, AuditSession,
};
use crate::database::Database;
pub use crate::error::{DatabaseError, StoreError};
pub use crate::proposals::{
    NewProposal, ProposalAdded, ProposalAnswer, ProposalAnswered, ProposalId, ProposalOrigin,
    ProposalState, StoredProposal,
};
pub use crate::recent::{ConnectionRef, RecentConnection};
pub use crate::workspace::{
    FilesPanel, PreviousRun, SavedLayout, SavedPane, SavedTab, SavedWindow, SharedLayout,
    SplitDirection, Workspace,
};

/// The name of the state file inside the personal `ssh` folder.
pub const FILE_NAME: &str = "state.db";

/// The schema version this build writes, and the newest it opens.
pub const SCHEMA_VERSION: u32 = migrations::LATEST;

type Job = Box<dyn FnOnce(&mut Database) + Send>;

/// The open state file. Cheap to clone; every clone talks to the same thread, which closes
/// the file when the last clone is dropped.
#[derive(Clone)]
pub struct Store {
    jobs: mpsc::Sender<Job>,
    path: Arc<PathBuf>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").field("path", &self.path).finish()
    }
}

impl Store {
    /// Opens the file at `path`, creating it and its folder if needed, and brings it to
    /// [`SCHEMA_VERSION`]. Another process may have it open at the same time.
    pub async fn open(path: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let path = path.into();
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (ready, opened) = oneshot::channel();
        let thread_path = path.clone();
        std::thread::Builder::new()
            .name("spelaionssh-store".to_owned())
            .spawn(move || {
                let mut db = match Database::open(&thread_path) {
                    Ok(db) => {
                        let _ = ready.send(Ok(()));
                        db
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                // Ends when every `Store` clone has been dropped.
                while let Ok(job) = inbox.recv() {
                    job(&mut db);
                }
            })
            .map_err(|source| StoreError::Thread {
                path: path.clone(),
                source,
            })?;
        opened.await.map_err(|_| StoreError::Stopped)??;
        Ok(Self {
            jobs,
            path: Arc::new(path),
        })
    }

    /// The file this store reads and writes.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Runs `call` on the store's thread and waits for its result.
    async fn call<T: Send + 'static>(
        &self,
        call: impl FnOnce(&mut Database) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        let (reply, result) = oneshot::channel();
        self.jobs
            .send(Box::new(move |db| {
                let _ = reply.send(call(db));
            }))
            .map_err(|_| StoreError::Stopped)?;
        result.await.map_err(|_| StoreError::Stopped)?
    }

    /// Records that `connection` was opened at `at`: it moves to the top of the recent ones
    /// and its count goes up by one.
    pub async fn record_opened(
        &self,
        connection: ConnectionRef,
        at: SystemTime,
    ) -> Result<(), StoreError> {
        self.call(move |db| db.record_opened(&connection, at)).await
    }

    /// Removes `connection` from the recent ones, as when it is deleted. Nothing happens if it
    /// was not there.
    pub async fn forget_recent(&self, connection: ConnectionRef) -> Result<(), StoreError> {
        self.call(move |db| db.forget_recent(&connection)).await
    }

    /// Pins `connection` (SSH-137): it stays at hand, after the ones pinned before it. Pinning
    /// it again changes nothing.
    pub async fn pin(&self, connection: ConnectionRef, at: SystemTime) -> Result<(), StoreError> {
        self.call(move |db| db.pin(&connection, at)).await
    }

    /// Unpins `connection`. Nothing happens if it was not pinned.
    pub async fn unpin(&self, connection: ConnectionRef) -> Result<(), StoreError> {
        self.call(move |db| db.unpin(&connection)).await
    }

    /// The pinned connections, in the order they were pinned.
    pub async fn pinned(&self) -> Result<Vec<ConnectionRef>, StoreError> {
        self.call(|db| db.pinned()).await
    }

    /// `from` moved to `to`: its pin, its place among the recent ones and its mark of a
    /// proposal follow it.
    pub async fn moved(&self, from: ConnectionRef, to: ConnectionRef) -> Result<(), StoreError> {
        self.all_moved(vec![(from, to)]).await
    }

    /// Every pair's first server moved to the second, as [`moved`](Self::moved) says of one: all
    /// of them follow, or none (a folder that moved).
    pub async fn all_moved(
        &self,
        servers: Vec<(ConnectionRef, ConnectionRef)>,
    ) -> Result<(), StoreError> {
        self.call(move |db| db.moved(&servers)).await
    }

    /// `connection` was deleted: it is neither pinned nor recent any more, nor marked.
    pub async fn forget(&self, connection: ConnectionRef) -> Result<(), StoreError> {
        self.forget_all(vec![connection]).await
    }

    /// `servers` were deleted, together: [`forget`](Self::forget) for each.
    pub async fn forget_all(&self, servers: Vec<ConnectionRef>) -> Result<(), StoreError> {
        self.call(move |db| db.forget(&servers)).await
    }

    /// Appends one call of an agent to the audit, committed before this returns; its sequence
    /// number. No function changes an entry, and only [`Store::clear_audit`] deletes any; the
    /// table refuses the rest from any process, and an entry that says it is a clearing.
    pub async fn append_audit(&self, entry: AuditEntry) -> Result<u64, StoreError> {
        self.call(move |db| db.append_audit(&entry)).await
    }

    /// The `limit` latest audit entries, the latest first.
    pub async fn audit(&self, limit: usize) -> Result<Vec<AuditRecord>, StoreError> {
        self.audit_query(AuditQuery::latest(limit)).await
    }

    /// The latest audit entries `query` keeps, the latest first: of one connection, one tool,
    /// one outcome, or any of them.
    pub async fn audit_query(&self, query: AuditQuery) -> Result<Vec<AuditRecord>, StoreError> {
        self.call(move |db| db.audit(&query)).await
    }

    /// [`Store::audit_query`], and how many entries the filters keep in all, both read at the
    /// same moment.
    pub async fn audit_page(&self, query: AuditQuery) -> Result<AuditPage, StoreError> {
        self.call(move |db| db.audit_page(&query)).await
    }

    /// The `limit` latest runs of the MCP server, the one that called last first. An entry
    /// without a session (written before it was kept, or the person's) is in none.
    pub async fn audit_sessions(&self, limit: usize) -> Result<Vec<AuditSession>, StoreError> {
        self.call(move |db| db.audit_sessions(limit)).await
    }

    /// What clearing the audit now would delete (ADR-038): every entry but the records of
    /// earlier clearings. `None` when there is nothing to clear.
    pub async fn audit_clearable(&self) -> Result<Option<AuditClearable>, StoreError> {
        self.call(|db| db.audit_clearable()).await
    }

    /// Deletes every entry up to the sequence `up_to`, the records of earlier clearings apart,
    /// and appends the record of this one, in one transaction: both, or neither. `record` builds
    /// it from what goes, and must be an [`AuditAction::ClearAudit`]. Nothing of what went is
    /// left in the file, nor in its log unless another program is reading it just then; that
    /// copy goes when the log is next emptied. `None` when there was nothing up to `up_to`: no
    /// record is written then.
    ///
    /// For the person alone, in the app: an agent never reaches it.
    pub async fn clear_audit(
        &self,
        up_to: u64,
        record: impl FnOnce(&AuditCleared) -> AuditEntry + Send + 'static,
    ) -> Result<Option<AuditCleared>, StoreError> {
        self.call(move |db| db.clear_audit(up_to, record)).await
    }

    /// Records an agent's proposal of connections (ADR-035) and the call's audit entry, in one
    /// transaction: if the connections waiting and `new`'s would be more than `max_waiting`,
    /// only the entry is written, and so when `new` has none. `audit` builds the entry from what
    /// was done; the store sets its proposal. If the entry cannot be written, nothing is.
    /// Returns what was done and the entry's sequence.
    pub async fn add_proposal(
        &self,
        new: NewProposal,
        max_waiting: usize,
        audit: impl FnOnce(&ProposalAdded) -> AuditEntry + Send + 'static,
    ) -> Result<(ProposalAdded, u64), StoreError> {
        self.call(move |db| db.add_proposal(&new, max_waiting, audit))
            .await
    }

    /// The proposals in `state`, the oldest first, each with its items.
    pub async fn proposals(&self, state: ProposalState) -> Result<Vec<StoredProposal>, StoreError> {
        self.call(move |db| db.proposals(state)).await
    }

    /// One proposal with its items; `None` when there is none of `id`.
    pub async fn proposal(&self, id: ProposalId) -> Result<Option<StoredProposal>, StoreError> {
        self.call(move |db| db.proposal(id)).await
    }

    /// Records the person's answer to a waiting proposal, the mark of each connection it added
    /// and `audit` (about the proposal: the store sets it), in one transaction. A proposal that
    /// was answered before, or is not there, changes nothing and writes no entry.
    pub async fn answer_proposal(
        &self,
        id: ProposalId,
        answer: ProposalAnswer,
        at: SystemTime,
        audit: AuditEntry,
    ) -> Result<ProposalAnswered, StoreError> {
        self.call(move |db| db.answer_proposal(id, &answer, at, &audit))
            .await
    }

    /// The proposal `connection` was added from, unless the person cleared the mark. The mark
    /// follows the connection's moves made in the app ([`Store::moved`]) and goes with its
    /// deletion ([`Store::forget`]).
    pub async fn proposal_origin(
        &self,
        connection: ConnectionRef,
    ) -> Result<Option<ProposalOrigin>, StoreError> {
        self.call(move |db| db.proposal_origin(&connection)).await
    }

    /// Every connection marked as added from a proposal, with its mark: what the app's tree
    /// shows.
    pub async fn proposal_origins(
        &self,
    ) -> Result<Vec<(ConnectionRef, ProposalOrigin)>, StoreError> {
        self.call(|db| db.proposal_origins()).await
    }

    /// Clears the mark of the proposal `connection` was added from.
    pub async fn clear_proposal_origin(&self, connection: ConnectionRef) -> Result<(), StoreError> {
        self.call(move |db| db.clear_proposal_origin(&connection))
            .await
    }

    /// Replaces the saved workspace (SSH-46) with `workspace`, whole.
    pub async fn save_workspace(&self, workspace: Workspace) -> Result<(), StoreError> {
        self.call(move |db| db.save_workspace(&workspace)).await
    }

    /// The saved workspace; empty when none was saved. A tab whose layout cannot be read is
    /// left out.
    pub async fn workspace(&self) -> Result<Workspace, StoreError> {
        self.call(|db| db.workspace()).await
    }

    /// The app starts: how its previous run ended (a run that never ended was cut short), and
    /// this one is marked as running until [`Store::end_run`].
    pub async fn begin_run(&self) -> Result<PreviousRun, StoreError> {
        self.call(|db| db.begin_run()).await
    }

    /// The app ends as the person closed it.
    pub async fn end_run(&self) -> Result<(), StoreError> {
        self.call(|db| db.end_run()).await
    }

    /// The `limit` most recently opened connections, the latest first.
    pub async fn recent(&self, limit: usize) -> Result<Vec<RecentConnection>, StoreError> {
        self.call(move |db| db.recent(limit)).await
    }
}
