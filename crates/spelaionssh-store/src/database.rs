//! The open state file: one SQLite connection, owned by the store's thread. Every query of
//! the crate is here or in `migrations`: no SQL leaves the crate.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::{Connection, ErrorCode, TransactionBehavior, params};

use crate::audit::{
    AuditAction, AuditClearable, AuditCleared, AuditEntry, AuditOutcome, AuditPage, AuditQuery,
    AuditRecord, AuditSession,
};
use crate::error::{DatabaseError, StoreError};
use crate::migrations;
use crate::proposals::{
    NewProposal, ProposalAdded, ProposalAnswer, ProposalAnswered, ProposalId, ProposalOrigin,
    ProposalState, StoredProposal,
};
use crate::recent::{ConnectionRef, RecentConnection};
use crate::workspace::{
    FilesPanel, Node, NodeKind, PreviousRun, SavedPane, SavedTab, SavedWindow, SplitDirection,
    Workspace, flatten, unflatten,
};

/// How long a write waits for the other process's write to end before failing. Writes are a
/// few rows, so a wait this long means the other process is stuck.
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);

/// The pause between two tries of a step SQLite refused as busy without waiting.
const RETRY_PAUSE: Duration = Duration::from_millis(5);

/// How long a clearing waits for other programs' reads to end before it leaves the log for later:
/// it is done by then, and the person is waiting for its answer.
const EMPTY_LOG_TIMEOUT: Duration = Duration::from_secs(1);

pub(crate) struct Database {
    conn: Connection,
    path: PathBuf,
}

impl Database {
    /// Opens or creates the file, refuses it if it is newer, turns WAL on and migrates it.
    pub(crate) fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(folder).map_err(|source| StoreError::Folder {
                path: path.to_path_buf(),
                source,
            })?;
        }
        let open = |source| StoreError::Open {
            path: path.to_path_buf(),
            source: DatabaseError::new(source),
        };
        let mut conn = Connection::open(path).map_err(open)?;
        conn.busy_timeout(BUSY_TIMEOUT).map_err(open)?;

        // Refuse a newer file before changing anything in it, its journal mode included.
        let found = retry_while_busy(|| migrations::version(&conn)).map_err(open)?;
        if found > migrations::LATEST {
            return Err(StoreError::NewerVersion {
                path: path.to_path_buf(),
                found,
                supported: migrations::LATEST,
            });
        }

        let mode: String = retry_while_busy(|| {
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
        })
        .map_err(open)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::WalUnavailable {
                path: path.to_path_buf(),
                mode,
            });
        }
        // In WAL mode NORMAL loses at most the last commits on a power cut, never the file.
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(open)?;
        conn.pragma_update(None, "foreign_keys", true)
            .map_err(open)?;

        migrations::run(&mut conn, path)?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
        })
    }

    #[cfg(test)]
    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }

    fn database_error(&self, source: rusqlite::Error) -> StoreError {
        StoreError::Database {
            path: self.path.clone(),
            source: DatabaseError::new(source),
        }
    }

    /// Runs `write` in an `IMMEDIATE` transaction: the write lock is taken at the start, so a
    /// write of the other process makes this one wait (up to [`BUSY_TIMEOUT`]) instead of
    /// failing halfway.
    fn write<T>(
        &mut self,
        write: impl FnOnce(&rusqlite::Transaction<'_>) -> rusqlite::Result<T>,
    ) -> Result<T, StoreError> {
        let result = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .and_then(|tx| {
                let value = write(&tx)?;
                tx.commit()?;
                Ok(value)
            });
        result.map_err(|source| self.database_error(source))
    }

    pub(crate) fn record_opened(
        &mut self,
        connection: &ConnectionRef,
        at: SystemTime,
    ) -> Result<(), StoreError> {
        let folder = folder_text(connection)?;
        let at = to_millis(at);
        self.write(|tx| {
            tx.execute(
                "INSERT INTO recent_connection (folder, id, last_opened_ms, times_opened)
                 VALUES (?1, ?2, ?3, 1)
                 ON CONFLICT (folder, id) DO UPDATE SET
                     last_opened_ms = max(last_opened_ms, excluded.last_opened_ms),
                     times_opened = times_opened + 1",
                params![folder, connection.id, at],
            )
            .map(drop)
        })
    }

    pub(crate) fn forget_recent(&mut self, connection: &ConnectionRef) -> Result<(), StoreError> {
        let folder = folder_text(connection)?;
        self.write(|tx| {
            tx.execute(
                "DELETE FROM recent_connection WHERE folder = ?1 AND id = ?2",
                params![folder, connection.id],
            )
            .map(drop)
        })
    }

    pub(crate) fn recent(&mut self, limit: usize) -> Result<Vec<RecentConnection>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = self
            .conn
            .prepare(
                "SELECT folder, id, last_opened_ms, times_opened FROM recent_connection
                 ORDER BY last_opened_ms DESC, folder, id
                 LIMIT ?1",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([limit], |row| {
                        let folder: String = row.get(0)?;
                        let id: String = row.get(1)?;
                        let at: i64 = row.get(2)?;
                        let times: i64 = row.get(3)?;
                        Ok(RecentConnection {
                            connection: ConnectionRef {
                                folder: (!folder.is_empty()).then(|| PathBuf::from(folder)),
                                id,
                            },
                            last_opened: from_millis(at),
                            times_opened: u64::try_from(times).unwrap_or(0),
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
            });
        rows.map_err(|source| self.database_error(source))
    }

    pub(crate) fn pin(
        &mut self,
        connection: &ConnectionRef,
        at: SystemTime,
    ) -> Result<(), StoreError> {
        let folder = folder_text(connection)?;
        let at = to_millis(at);
        self.write(|tx| {
            tx.execute(
                "INSERT INTO pinned_connection (folder, id, pinned_ms) VALUES (?1, ?2, ?3)
                 ON CONFLICT (folder, id) DO NOTHING",
                params![folder, connection.id, at],
            )
            .map(drop)
        })
    }

    pub(crate) fn unpin(&mut self, connection: &ConnectionRef) -> Result<(), StoreError> {
        let folder = folder_text(connection)?;
        self.write(|tx| {
            tx.execute(
                "DELETE FROM pinned_connection WHERE folder = ?1 AND id = ?2",
                params![folder, connection.id],
            )
            .map(drop)
        })
    }

    pub(crate) fn pinned(&mut self) -> Result<Vec<ConnectionRef>, StoreError> {
        let rows = self
            .conn
            .prepare("SELECT folder, id FROM pinned_connection ORDER BY pinned_ms, folder, id")
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        let folder: String = row.get(0)?;
                        let id: String = row.get(1)?;
                        Ok(ConnectionRef {
                            folder: (!folder.is_empty()).then(|| PathBuf::from(folder)),
                            id,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
            });
        rows.map_err(|source| self.database_error(source))
    }

    /// Each pair's first server is now the second (its file moved): its pin, its recent row and
    /// its mark of a proposal follow it, all in one transaction. Whatever the second had is
    /// replaced.
    pub(crate) fn moved(
        &mut self,
        servers: &[(ConnectionRef, ConnectionRef)],
    ) -> Result<(), StoreError> {
        let servers = servers
            .iter()
            .map(|(from, to)| Ok(((folder_text(from)?, &from.id), (folder_text(to)?, &to.id))))
            .collect::<Result<Vec<_>, StoreError>>()?;
        self.write(|tx| {
            for table in ["pinned_connection", "recent_connection", "proposal_origin"] {
                let mut clear = tx.prepare(&format!(
                    "DELETE FROM {table} WHERE folder = ?1 AND id = ?2"
                ))?;
                let mut change = tx.prepare(&format!(
                    "UPDATE {table} SET folder = ?3, id = ?4 WHERE folder = ?1 AND id = ?2"
                ))?;
                for ((from_folder, from), (to_folder, to)) in &servers {
                    clear.execute(params![to_folder, to])?;
                    change.execute(params![from_folder, from, to_folder, to])?;
                }
            }
            Ok(())
        })
    }

    /// `servers` are gone (their files deleted): neither pinned nor recent any more, and no
    /// longer marked as added from a proposal, all in one transaction.
    pub(crate) fn forget(&mut self, servers: &[ConnectionRef]) -> Result<(), StoreError> {
        let servers = servers
            .iter()
            .map(|server| Ok((folder_text(server)?, &server.id)))
            .collect::<Result<Vec<_>, StoreError>>()?;
        self.write(|tx| {
            for table in ["pinned_connection", "recent_connection", "proposal_origin"] {
                let mut clear = tx.prepare(&format!(
                    "DELETE FROM {table} WHERE folder = ?1 AND id = ?2"
                ))?;
                for (folder, id) in &servers {
                    clear.execute(params![folder, id])?;
                }
            }
            Ok(())
        })
    }

    /// Appends `entry` to the audit, in its own committed transaction; its sequence number.
    pub(crate) fn append_audit(&mut self, entry: &AuditEntry) -> Result<u64, StoreError> {
        let row = AuditRow::of(entry)?;
        self.write(|tx| row.insert(tx))
    }

    /// What a clearing would delete now; `None` when there is nothing.
    pub(crate) fn audit_clearable(&mut self) -> Result<Option<AuditClearable>, StoreError> {
        clearable(&self.conn, i64::MAX).map_err(|source| self.database_error(source))
    }

    /// Appends the record of a clearing and deletes the entries up to `up_to`, together
    /// (ADR-038), and leaves nothing of them in the file.
    pub(crate) fn clear_audit(
        &mut self,
        up_to: u64,
        record: impl FnOnce(&AuditCleared) -> AuditEntry,
    ) -> Result<Option<AuditCleared>, StoreError> {
        // SQLite leaves what is deleted in the file's free space unless this is on: the rest of
        // it is `wipe_deleted`'s.
        self.conn
            .pragma_update(None, "secure_delete", true)
            .map_err(|source| self.database_error(source))?;
        let up_to = i64::try_from(up_to).unwrap_or(i64::MAX);
        let mut failed = None;
        let result = self.write(|tx| {
            let Some(AuditClearable { what, .. }) = clearable(tx, up_to)? else {
                return Ok(None);
            };
            let row = match AuditRow::of(&record(&what)) {
                Ok(row) => AuditRow {
                    cleared: Some(what),
                    ..row
                },
                Err(error) => {
                    failed = Some(error);
                    return Err(rusqlite::Error::InvalidQuery);
                }
            };
            // The record first: the table lets an entry go only when a later one says so, and
            // the record takes the next number before any is free.
            row.insert(tx)?;
            tx.execute(
                "DELETE FROM audit_entry WHERE sequence <= ?1 AND action <> ?2",
                params![up_to, AuditAction::ClearAudit.as_text()],
            )?;
            Ok(Some(what))
        });
        let cleared = match failed {
            Some(error) => return Err(error),
            None => result?,
        };
        if cleared.is_some() {
            self.wipe_deleted();
        }
        Ok(cleared)
    }

    /// Leaves nothing of what a clearing deleted in the file or its log. `secure_delete` blanked
    /// the pages it freed, and they reach the file when the log is emptied into it; but SQLite
    /// does not blank what is unused in a page it still uses, where a small table's last entries
    /// stay, so the file is written anew too, and the log emptied again.
    ///
    /// The clearing is committed by now, so a step that cannot be done is no failure of it and
    /// there is nothing to tell the person: a log another program is reading is emptied later.
    fn wipe_deleted(&self) {
        self.empty_log();
        // In memory: the copy it makes of the file goes nowhere else on the disk.
        let _ = self.conn.pragma_update(None, "temp_store", "MEMORY");
        let _ = self.conn.execute_batch("VACUUM");
        self.empty_log();
    }

    /// Moves the write-ahead log into the file and empties it, unless another program goes on
    /// reading it.
    fn empty_log(&self) {
        let _ = self.conn.busy_timeout(EMPTY_LOG_TIMEOUT);
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        let _ = self.conn.busy_timeout(BUSY_TIMEOUT);
    }

    /// The latest audit entries `query` keeps, the latest first.
    pub(crate) fn audit(&mut self, query: &AuditQuery) -> Result<Vec<AuditRecord>, StoreError> {
        let filter = AuditFilter::of(query)?;
        read_audit(&self.conn, &filter, query).map_err(|source| self.database_error(source))
    }

    /// The latest audit entries `query` keeps, and how many its filters keep in all, in one read
    /// transaction: what another process appends in between is in neither.
    pub(crate) fn audit_page(&mut self, query: &AuditQuery) -> Result<AuditPage, StoreError> {
        let filter = AuditFilter::of(query)?;
        let page = self.conn.transaction().and_then(|tx| {
            let records = read_audit(&tx, &filter, query)?;
            let total: i64 = tx.query_row(
                &format!("SELECT count(*) FROM audit_entry WHERE {AUDIT_KEPT}"),
                filter.params().as_slice(),
                |row| row.get(0),
            )?;
            tx.commit()?;
            Ok(AuditPage {
                records,
                total: u64::try_from(total).unwrap_or(0),
            })
        });
        page.map_err(|source| self.database_error(source))
    }

    /// The `limit` latest runs of the MCP server, the one that called last first.
    pub(crate) fn audit_sessions(&mut self, limit: usize) -> Result<Vec<AuditSession>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let count = |row: &rusqlite::Row<'_>, column: usize| -> rusqlite::Result<u64> {
            Ok(u64::try_from(row.get::<_, i64>(column)?).unwrap_or(0))
        };
        let rows = self
            .conn
            .prepare(
                "SELECT session, min(client), min(at_ms - coalesce(duration_ms, 0)), max(at_ms),
                     count(*) FILTER (WHERE action <> ?2),
                     count(*) FILTER (WHERE action <> ?2 AND outcome = ?3),
                     count(*) FILTER (WHERE action <> ?2 AND outcome = ?4)
                 FROM audit_entry
                 WHERE session IS NOT NULL
                 GROUP BY session
                 ORDER BY max(sequence) DESC LIMIT ?1",
            )
            .and_then(|mut statement| {
                statement
                    .query_map(
                        params![
                            limit,
                            AuditAction::ApproveInApp.as_text(),
                            AuditOutcome::Refused.as_text(),
                            AuditOutcome::Failed.as_text()
                        ],
                        |row| {
                            Ok(AuditSession {
                                session: row.get(0)?,
                                client: row.get(1)?,
                                started: from_millis(row.get(2)?),
                                last_call: from_millis(row.get(3)?),
                                calls: count(row, 4)?,
                                refused: count(row, 5)?,
                                failed: count(row, 6)?,
                            })
                        },
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()
            });
        rows.map_err(|source| self.database_error(source))
    }

    /// Records an agent's proposal and its audit entry together (ADR-035): when the waiting
    /// connections and `new`'s would be more than `max_waiting`, nothing is stored but the entry
    /// `audit` builds for the refusal. The entry is about the proposal stored, if any; if it
    /// cannot be written, nothing is.
    pub(crate) fn add_proposal(
        &mut self,
        new: &NewProposal,
        max_waiting: usize,
        audit: impl FnOnce(&ProposalAdded) -> AuditEntry,
    ) -> Result<(ProposalAdded, u64), StoreError> {
        let received = to_millis(new.received_at);
        let client = new.client.clone();
        let items = new.items.clone();
        let mut failed = None;
        let result = self.write(|tx| {
            let waiting: i64 = tx.query_row(
                "SELECT count(*) FROM proposal_item
                 JOIN proposal ON proposal.id = proposal_item.proposal
                 WHERE proposal.state = 'waiting'",
                [],
                |row| row.get(0),
            )?;
            let waiting = usize::try_from(waiting).unwrap_or(usize::MAX);
            let added = if items.is_empty() {
                ProposalAdded::Nothing
            } else if waiting.saturating_add(items.len()) > max_waiting {
                ProposalAdded::TooManyWaiting { waiting }
            } else {
                tx.execute(
                    "INSERT INTO proposal (received_ms, client, state, answered_ms)
                     VALUES (?1, ?2, 'waiting', NULL)",
                    params![received, client],
                )?;
                let id = tx.last_insert_rowid();
                for (item, body) in &items {
                    tx.execute(
                        "INSERT INTO proposal_item (proposal, item, body) VALUES (?1, ?2, ?3)",
                        params![id, i64::try_from(*item).unwrap_or(i64::MAX), body],
                    )?;
                }
                ProposalAdded::Added(ProposalId(u64::try_from(id).unwrap_or(0)))
            };
            let mut entry = audit(&added);
            entry.proposal = match added {
                ProposalAdded::Added(id) => Some(id),
                ProposalAdded::Nothing | ProposalAdded::TooManyWaiting { .. } => None,
            };
            let row = match AuditRow::of(&entry) {
                Ok(row) => row,
                Err(error) => {
                    failed = Some(error);
                    return Err(rusqlite::Error::InvalidQuery);
                }
            };
            let sequence = row.insert(tx)?;
            Ok((added, sequence))
        });
        match failed {
            Some(error) => Err(error),
            None => result,
        }
    }

    /// The proposals in `state`, the oldest first, each with its items.
    pub(crate) fn proposals(
        &mut self,
        state: ProposalState,
    ) -> Result<Vec<StoredProposal>, StoreError> {
        let ids: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM proposal WHERE state = ?1 ORDER BY id")
            .and_then(|mut statement| {
                statement
                    .query_map(params![state.as_text()], |row| row.get(0))?
                    .collect()
            })
            .map_err(|source| self.database_error(source))?;
        let mut found = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(proposal) = self.proposal(ProposalId(u64::try_from(id).unwrap_or(0)))? {
                found.push(proposal);
            }
        }
        Ok(found)
    }

    /// One proposal with its items, in the order of the agent's call.
    pub(crate) fn proposal(
        &mut self,
        id: ProposalId,
    ) -> Result<Option<StoredProposal>, StoreError> {
        use rusqlite::OptionalExtension;
        let key = i64::try_from(id.0).unwrap_or(i64::MAX);
        let row = self
            .conn
            .query_row(
                "SELECT received_ms, client, state, answered_ms FROM proposal WHERE id = ?1",
                params![key],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(|source| self.database_error(source))?;
        let Some((received, client, state, answered)) = row else {
            return Ok(None);
        };
        let state = ProposalState::from_text(&state).ok_or_else(|| {
            self.database_error(rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                format!("unknown proposal state `{state}`").into(),
            ))
        })?;
        let items = self
            .conn
            .prepare("SELECT item, body FROM proposal_item WHERE proposal = ?1 ORDER BY item")
            .and_then(|mut statement| {
                statement
                    .query_map(params![key], |row| {
                        Ok((
                            usize::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                            row.get::<_, String>(1)?,
                        ))
                    })?
                    .collect()
            })
            .map_err(|source| self.database_error(source))?;
        Ok(Some(StoredProposal {
            id,
            received_at: from_millis(received),
            client,
            state,
            answered_at: answered.map(from_millis),
            items,
        }))
    }

    /// The person's answer to a waiting proposal, its connections' marks and its audit entry,
    /// together: a proposal answered already, or not there, changes nothing.
    pub(crate) fn answer_proposal(
        &mut self,
        id: ProposalId,
        answer: &ProposalAnswer,
        at: SystemTime,
        audit: &AuditEntry,
    ) -> Result<ProposalAnswered, StoreError> {
        let key = i64::try_from(id.0).unwrap_or(i64::MAX);
        let at_ms = to_millis(at);
        let (state, added) = match answer {
            ProposalAnswer::Accepted { added } => (ProposalState::Accepted, added.as_slice()),
            ProposalAnswer::Refused => (ProposalState::Refused, &[][..]),
        };
        let mut origins = Vec::with_capacity(added.len());
        for connection in added {
            origins.push((folder_text(connection)?.to_owned(), connection.id.clone()));
        }
        let mut entry = audit.clone();
        entry.proposal = Some(id);
        let row = AuditRow::of(&entry)?;
        self.write(|tx| {
            use rusqlite::OptionalExtension;
            let now: Option<String> = tx
                .query_row(
                    "SELECT state FROM proposal WHERE id = ?1",
                    params![key],
                    |row| row.get(0),
                )
                .optional()?;
            match now.as_deref().map(ProposalState::from_text) {
                None => return Ok(ProposalAnswered::NotFound),
                Some(Some(ProposalState::Waiting)) => {}
                Some(Some(state @ (ProposalState::Accepted | ProposalState::Refused))) => {
                    return Ok(ProposalAnswered::AlreadyAnswered(state));
                }
                Some(None) => return Err(rusqlite::Error::InvalidQuery),
            }
            tx.execute(
                "UPDATE proposal SET state = ?2, answered_ms = ?3 WHERE id = ?1",
                params![key, state.as_text(), at_ms],
            )?;
            for (folder, connection) in &origins {
                tx.execute(
                    "INSERT INTO proposal_origin (folder, id, proposal, added_ms)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (folder, id) DO UPDATE SET
                         proposal = excluded.proposal, added_ms = excluded.added_ms",
                    params![folder, connection, key, at_ms],
                )?;
            }
            let sequence = row.insert(tx)?;
            Ok(ProposalAnswered::Answered { sequence })
        })
    }

    /// The proposal `connection` was added from, if the person has not cleared the mark.
    pub(crate) fn proposal_origin(
        &mut self,
        connection: &ConnectionRef,
    ) -> Result<Option<ProposalOrigin>, StoreError> {
        use rusqlite::OptionalExtension;
        let folder = folder_text(connection)?;
        self.conn
            .query_row(
                "SELECT proposal, added_ms FROM proposal_origin WHERE folder = ?1 AND id = ?2",
                params![folder, connection.id],
                |row| {
                    Ok(ProposalOrigin {
                        proposal: ProposalId(u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0)),
                        added_at: from_millis(row.get(1)?),
                    })
                },
            )
            .optional()
            .map_err(|source| self.database_error(source))
    }

    /// Every connection marked as added from a proposal, with its mark, in the order of their
    /// keys.
    pub(crate) fn proposal_origins(
        &mut self,
    ) -> Result<Vec<(ConnectionRef, ProposalOrigin)>, StoreError> {
        self.conn
            .prepare(
                "SELECT folder, id, proposal, added_ms FROM proposal_origin ORDER BY folder, id",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        let folder: String = row.get(0)?;
                        Ok((
                            ConnectionRef {
                                folder: (!folder.is_empty()).then(|| PathBuf::from(folder)),
                                id: row.get(1)?,
                            },
                            ProposalOrigin {
                                proposal: ProposalId(
                                    u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                                ),
                                added_at: from_millis(row.get(3)?),
                            },
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|source| self.database_error(source))
    }

    /// Clears the mark of the proposal `connection` was added from. Nothing happens if it has
    /// none.
    pub(crate) fn clear_proposal_origin(
        &mut self,
        connection: &ConnectionRef,
    ) -> Result<(), StoreError> {
        let folder = folder_text(connection)?;
        self.write(|tx| {
            tx.execute(
                "DELETE FROM proposal_origin WHERE folder = ?1 AND id = ?2",
                params![folder, connection.id],
            )
            .map(drop)
        })
    }

    /// How many times a connection was opened, or `None` if it is not among the recent ones.
    #[cfg(test)]
    pub(crate) fn times_opened(&self, connection: &ConnectionRef) -> Option<u64> {
        use rusqlite::OptionalExtension;
        let folder = folder_text(connection).unwrap();
        self.conn
            .query_row(
                "SELECT times_opened FROM recent_connection WHERE folder = ?1 AND id = ?2",
                params![folder, connection.id],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .unwrap()
            .map(|n| u64::try_from(n).unwrap())
    }
}

impl Database {
    /// Replaces the saved workspace with `workspace`, whole, in one transaction.
    pub(crate) fn save_workspace(&mut self, workspace: &Workspace) -> Result<(), StoreError> {
        // Check every folder first: nothing is written if one cannot be.
        for window in &workspace.windows {
            for tab in &window.tabs {
                for node in flatten(&tab.layout) {
                    if let NodeKind::Pane(pane) = &node.kind {
                        folder_text(&pane.connection)?;
                    }
                }
            }
        }
        self.write(|tx| {
            tx.execute("DELETE FROM workspace_window", [])?;
            for (w, window) in workspace.windows.iter().enumerate() {
                let w = i64::try_from(w).unwrap_or(i64::MAX);
                let active = window
                    .active
                    .filter(|active| *active < window.tabs.len())
                    .and_then(|active| i64::try_from(active).ok());
                let files = window.files.checked();
                tx.execute(
                    "INSERT INTO workspace_window (position, active_tab, files_width, files_local_share)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![w, active, files.width, files.local_share],
                )?;
                for (t, tab) in window.tabs.iter().enumerate() {
                    let t = i64::try_from(t).unwrap_or(i64::MAX);
                    let focused = tab.focused.min(tab.layout.panes().saturating_sub(1));
                    tx.execute(
                        "INSERT INTO workspace_tab (window, position, focused, zoomed)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![
                            w,
                            t,
                            i64::try_from(focused).unwrap_or(0),
                            i64::from(tab.zoomed)
                        ],
                    )?;
                    for (n, node) in flatten(&tab.layout).iter().enumerate() {
                        let parent = node.parent.and_then(|p| i64::try_from(p).ok());
                        let share = if node.share.is_finite() && node.share > 0.0 {
                            node.share.min(1.0)
                        } else {
                            1.0
                        };
                        let (direction, folder, id, custom_name) = match &node.kind {
                            NodeKind::Split(direction) => (Some(direction.as_text()), None, None, None),
                            NodeKind::Pane(pane) => (
                                None,
                                Some(pane.connection.folder.as_deref().and_then(|f| f.to_str()).unwrap_or("")),
                                Some(pane.connection.id.as_str()),
                                pane.custom_name.as_deref(),
                            ),
                        };
                        tx.execute(
                            "INSERT INTO workspace_node
                                 (window, tab, node, parent, share, direction, folder, id, custom_name)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                            params![
                                w,
                                t,
                                i64::try_from(n).unwrap_or(i64::MAX),
                                parent,
                                share,
                                direction,
                                folder,
                                id,
                                custom_name
                            ],
                        )?;
                    }
                }
            }
            Ok(())
        })
    }

    /// The saved workspace. A tab whose rows make no layout is left out, never an error: a
    /// damaged layout loses that tab, nothing else.
    pub(crate) fn workspace(&mut self) -> Result<Workspace, StoreError> {
        let read = || -> rusqlite::Result<Workspace> {
            let windows: Vec<(i64, Option<i64>, FilesPanel)> = self
                .conn
                .prepare(
                    "SELECT position, active_tab, files_width, files_local_share
                     FROM workspace_window ORDER BY position",
                )?
                .query_map([], |row| {
                    let files = FilesPanel {
                        width: row.get(2)?,
                        local_share: row.get(3)?,
                    };
                    Ok((row.get(0)?, row.get(1)?, files.checked()))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut tabs_of = self.conn.prepare(
                "SELECT position, focused, zoomed FROM workspace_tab WHERE window = ?1 ORDER BY position",
            )?;
            let mut nodes_of = self.conn.prepare(
                "SELECT parent, share, direction, folder, id, custom_name FROM workspace_node
                 WHERE window = ?1 AND tab = ?2 ORDER BY node",
            )?;
            let mut workspace = Workspace::default();
            for (position, active, files) in windows {
                let tabs: Vec<(i64, i64, i64)> = tabs_of
                    .query_map([position], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                let mut window = SavedWindow {
                    files,
                    ..SavedWindow::default()
                };
                for (tab, focused, zoomed) in tabs {
                    let nodes: Vec<Option<Node>> = nodes_of
                        .query_map(params![position, tab], |row| {
                            let parent: Option<i64> = row.get(0)?;
                            let share: f64 = row.get(1)?;
                            let direction: Option<String> = row.get(2)?;
                            let folder: Option<String> = row.get(3)?;
                            let id: Option<String> = row.get(4)?;
                            let custom_name: Option<String> = row.get(5)?;
                            let kind = match (direction, folder, id) {
                                (Some(direction), None, None) => {
                                    SplitDirection::from_text(&direction).map(NodeKind::Split)
                                }
                                (None, Some(folder), Some(id)) => Some(NodeKind::Pane(SavedPane {
                                    connection: ConnectionRef {
                                        folder: (!folder.is_empty()).then(|| PathBuf::from(folder)),
                                        id,
                                    },
                                    custom_name,
                                })),
                                _ => None,
                            };
                            Ok(kind.map(|kind| Node {
                                parent: parent.and_then(|p| usize::try_from(p).ok()),
                                share,
                                kind,
                            }))
                        })?
                        .collect::<rusqlite::Result<_>>()?;
                    let Some(layout) = nodes
                        .into_iter()
                        .collect::<Option<Vec<_>>>()
                        .and_then(|nodes| unflatten(&nodes))
                    else {
                        continue;
                    };
                    if Some(tab) == active {
                        window.active = Some(window.tabs.len());
                    }
                    let focused = usize::try_from(focused)
                        .unwrap_or(0)
                        .min(layout.panes().saturating_sub(1));
                    window.tabs.push(SavedTab {
                        layout,
                        focused,
                        zoomed: zoomed != 0,
                    });
                }
                workspace.windows.push(window);
            }
            Ok(workspace)
        };
        read().map_err(|source| self.database_error(source))
    }

    /// The app starts: how its previous run ended, and this one is marked as running.
    pub(crate) fn begin_run(&mut self) -> Result<PreviousRun, StoreError> {
        self.write(|tx| {
            let running: Option<i64> = tx
                .query_row("SELECT running FROM app_run WHERE only = 1", [], |row| {
                    row.get(0)
                })
                .map(Some)
                .or_else(|error| match error {
                    rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    other => Err(other),
                })?;
            tx.execute(
                "INSERT INTO app_run (only, running) VALUES (1, 1)
                 ON CONFLICT (only) DO UPDATE SET running = 1",
                [],
            )?;
            Ok(match running {
                None => PreviousRun::None,
                Some(0) => PreviousRun::Ended,
                Some(_) => PreviousRun::CutShort,
            })
        })
    }

    /// The app ends as the person closed it.
    pub(crate) fn end_run(&mut self) -> Result<(), StoreError> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO app_run (only, running) VALUES (1, 0)
                 ON CONFLICT (only) DO UPDATE SET running = 0",
                [],
            )
            .map(drop)
        })
    }
}

/// Runs `step` again while another process holds the file, for up to [`BUSY_TIMEOUT`].
///
/// The busy timeout covers most waits, but SQLite answers `SQLITE_BUSY` at once, without
/// waiting, where waiting could deadlock: two processes that open a new file together and
/// both switch it to WAL meet this.
pub(crate) fn retry_while_busy<T>(
    mut step: impl FnMut() -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    let start = Instant::now();
    loop {
        match step() {
            Err(rusqlite::Error::SqliteFailure(error, _))
                if matches!(
                    error.code,
                    ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked
                ) && start.elapsed() < BUSY_TIMEOUT =>
            {
                std::thread::sleep(RETRY_PAUSE);
            }
            other => return other,
        }
    }
}

/// What the filters of an [`AuditQuery`] keep: the condition whose parameters are
/// [`AuditFilter::params`]. The page and the count of its entries both use it.
const AUDIT_KEPT: &str = "(?1 IS NULL OR (folder = ?1 AND id = ?2))
    AND (?3 IS NULL OR action = ?3)
    AND (?4 IS NULL OR outcome = ?4)
    AND (?5 IS NULL OR (cluster_folder = ?5 AND cluster_id = ?6))
    AND (?7 IS NULL OR request LIKE ?7 ESCAPE '!' OR message LIKE ?7 ESCAPE '!'
         OR id LIKE ?7 ESCAPE '!' OR cluster_id LIKE ?7 ESCAPE '!')
    AND (?8 IS NULL OR session = ?8)
    AND (NOT ?9 OR action <> 'clear_audit')";

/// What a clearing up to the sequence `up_to` deletes: every entry but the records of clearings.
fn clearable(conn: &Connection, up_to: i64) -> rusqlite::Result<Option<AuditClearable>> {
    conn.query_row(
        "SELECT count(*), min(at_ms), max(at_ms), max(sequence) FROM audit_entry
         WHERE sequence <= ?1 AND action <> ?2",
        params![up_to, AuditAction::ClearAudit.as_text()],
        |row| {
            let count = u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0);
            if count == 0 {
                return Ok(None);
            }
            Ok(Some(AuditClearable {
                what: AuditCleared {
                    count,
                    oldest: from_millis(row.get(1)?),
                    newest: from_millis(row.get(2)?),
                },
                up_to: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
            }))
        },
    )
}

/// The filters of an [`AuditQuery`], as [`AUDIT_KEPT`] takes them.
struct AuditFilter {
    folder: Option<String>,
    id: Option<String>,
    action: Option<&'static str>,
    outcome: Option<&'static str>,
    cluster_folder: Option<String>,
    cluster_id: Option<String>,
    search: Option<String>,
    session: Option<String>,
    calls_only: bool,
}

impl AuditFilter {
    fn of(query: &AuditQuery) -> Result<Self, StoreError> {
        let (folder, id) = match &query.connection {
            Some(connection) => (
                Some(folder_text(connection)?.to_owned()),
                Some(connection.id.clone()),
            ),
            None => (None, None),
        };
        let (cluster_folder, cluster_id) = match &query.cluster {
            Some(cluster) => (
                Some(folder_text(cluster)?.to_owned()),
                Some(cluster.id.clone()),
            ),
            None => (None, None),
        };
        Ok(Self {
            folder,
            id,
            action: query.action.map(AuditAction::as_text),
            outcome: query.outcome.map(AuditOutcome::as_text),
            cluster_folder,
            cluster_id,
            search: query.search.as_deref().map(like_pattern),
            session: query.session.clone(),
            calls_only: query.calls_only,
        })
    }

    fn params(&self) -> [&dyn rusqlite::ToSql; 9] {
        [
            &self.folder,
            &self.id,
            &self.action,
            &self.outcome,
            &self.cluster_folder,
            &self.cluster_id,
            &self.search,
            &self.session,
            &self.calls_only,
        ]
    }
}

/// The latest entries `filter` keeps, within `query`'s cursor and limit, the latest first.
fn read_audit(
    conn: &Connection,
    filter: &AuditFilter,
    query: &AuditQuery,
) -> rusqlite::Result<Vec<AuditRecord>> {
    let limit = i64::try_from(query.limit).unwrap_or(i64::MAX);
    let older_than = query
        .older_than
        .map(|sequence| i64::try_from(sequence).unwrap_or(i64::MAX));
    let mut params = filter.params().to_vec();
    params.push(&older_than);
    params.push(&limit);
    conn.prepare(&format!(
        "SELECT sequence, at_ms, client, folder, id, action, request, outcome, message,
             cluster_folder, cluster_id, inside, proposal, session, duration_ms,
             cleared_count, cleared_oldest_ms, cleared_newest_ms
         FROM audit_entry
         WHERE {AUDIT_KEPT} AND (?10 IS NULL OR sequence < ?10)
         ORDER BY sequence DESC LIMIT ?11"
    ))?
    .query_map(params.as_slice(), audit_record)?
    .collect()
}

/// A row of [`read_audit`].
fn audit_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditRecord> {
    let folder: Option<String> = row.get(3)?;
    let id: Option<String> = row.get(4)?;
    let cluster_folder: Option<String> = row.get(9)?;
    let cluster_id: Option<String> = row.get(10)?;
    let action: String = row.get(5)?;
    let outcome: String = row.get(7)?;
    let unknown = |column: usize, text: String| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            format!("unknown value `{text}`").into(),
        )
    };
    Ok(AuditRecord {
        sequence: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
        entry: AuditEntry {
            at: from_millis(row.get(1)?),
            client: row.get(2)?,
            session: row.get(13)?,
            duration: row
                .get::<_, Option<i64>>(14)?
                .map(|ms| Duration::from_millis(u64::try_from(ms).unwrap_or(0))),
            connection: id.map(|id| ConnectionRef {
                folder: folder
                    .filter(|folder| !folder.is_empty())
                    .map(PathBuf::from),
                id,
            }),
            action: AuditAction::from_text(&action).ok_or_else(|| unknown(5, action.clone()))?,
            request: row.get(6)?,
            outcome: AuditOutcome::from_text(&outcome)
                .ok_or_else(|| unknown(7, outcome.clone()))?,
            message: row.get(8)?,
            cluster: cluster_id.map(|id| ConnectionRef {
                folder: cluster_folder
                    .filter(|folder| !folder.is_empty())
                    .map(PathBuf::from),
                id,
            }),
            inside: row.get(11)?,
            proposal: row
                .get::<_, Option<i64>>(12)?
                .and_then(|id| u64::try_from(id).ok())
                .map(ProposalId),
        },
        cleared: match (
            row.get::<_, Option<i64>>(15)?,
            row.get::<_, Option<i64>>(16)?,
            row.get::<_, Option<i64>>(17)?,
        ) {
            (Some(count), Some(oldest), Some(newest)) => Some(AuditCleared {
                count: u64::try_from(count).unwrap_or(0),
                oldest: from_millis(oldest),
                newest: from_millis(newest),
            }),
            _ => None,
        },
    })
}

/// An audit entry as its row is written.
struct AuditRow {
    at: i64,
    client: String,
    folder: Option<String>,
    id: Option<String>,
    action: &'static str,
    request: String,
    outcome: &'static str,
    message: String,
    cluster_folder: Option<String>,
    cluster_id: Option<String>,
    inside: Option<String>,
    proposal: Option<i64>,
    session: Option<String>,
    duration_ms: Option<i64>,
    /// Only for the record of a clearing: the table refuses an entry where it is otherwise.
    cleared: Option<AuditCleared>,
}

impl AuditRow {
    fn of(entry: &AuditEntry) -> Result<Self, StoreError> {
        let (folder, id) = match &entry.connection {
            Some(connection) => (
                Some(folder_text(connection)?.to_owned()),
                Some(connection.id.clone()),
            ),
            None => (None, None),
        };
        let (cluster_folder, cluster_id) = match &entry.cluster {
            Some(cluster) => (
                Some(folder_text(cluster)?.to_owned()),
                Some(cluster.id.clone()),
            ),
            None => (None, None),
        };
        Ok(Self {
            at: to_millis(entry.at),
            client: entry.client.clone(),
            folder,
            id,
            action: entry.action.as_text(),
            request: entry.request.clone(),
            outcome: entry.outcome.as_text(),
            message: entry.message.clone(),
            cluster_folder,
            cluster_id,
            inside: entry.inside.clone(),
            proposal: entry
                .proposal
                .map(|proposal| i64::try_from(proposal.0).unwrap_or(i64::MAX)),
            session: entry.session.clone(),
            duration_ms: entry
                .duration
                .map(|took| i64::try_from(took.as_millis()).unwrap_or(i64::MAX)),
            cleared: None,
        })
    }

    /// Inserts the row in `tx`; its sequence number.
    fn insert(&self, tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<u64> {
        tx.execute(
            "INSERT INTO audit_entry (at_ms, client, folder, id, action, request, outcome,
                 message, cluster_folder, cluster_id, inside, proposal,
                 session, duration_ms,
                 cleared_count, cleared_oldest_ms, cleared_newest_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                self.at,
                self.client,
                self.folder,
                self.id,
                self.action,
                self.request,
                self.outcome,
                self.message,
                self.cluster_folder,
                self.cluster_id,
                self.inside,
                self.proposal,
                self.session,
                self.duration_ms,
                self.cleared
                    .map(|what| i64::try_from(what.count).unwrap_or(i64::MAX)),
                self.cleared.map(|what| to_millis(what.oldest)),
                self.cleared.map(|what| to_millis(what.newest))
            ],
        )?;
        Ok(u64::try_from(tx.last_insert_rowid()).unwrap_or(0))
    }
}

/// The folder as stored: its path as text, '' for a personal connection.
fn folder_text(connection: &ConnectionRef) -> Result<&str, StoreError> {
    match &connection.folder {
        None => Ok(""),
        Some(folder) => folder.to_str().ok_or_else(|| StoreError::FolderNotUtf8 {
            folder: folder.clone(),
        }),
    }
}

/// Milliseconds since the Unix epoch; a time before it is stored as the epoch.
fn to_millis(at: SystemTime) -> i64 {
    at.duration_since(SystemTime::UNIX_EPOCH)
        .map(|since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn from_millis(ms: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_millis(u64::try_from(ms).unwrap_or(0))
}

/// The `LIKE` pattern (with `ESCAPE '!'`) of the entries that contain `text`: its own `%`, `_`
/// and `!` escaped, so each means only itself.
fn like_pattern(text: &str) -> String {
    let mut pattern = String::with_capacity(text.len() + 2);
    pattern.push('%');
    for character in text.chars() {
        if matches!(character, '%' | '_' | '!') {
            pattern.push('!');
        }
        pattern.push(character);
    }
    pattern.push('%');
    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_like_pattern_escapes_its_wildcards_and_its_escape() {
        assert_eq!(like_pattern("uptime"), "%uptime%");
        assert_eq!(like_pattern("100%"), "%100!%%");
        assert_eq!(like_pattern("my_app"), "%my!_app%");
        assert_eq!(like_pattern("done!"), "%done!!%");
        assert_eq!(like_pattern(""), "%%");
    }

    #[test]
    fn times_round_trip_to_the_millisecond() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1_764_633_600_123);
        assert_eq!(from_millis(to_millis(at)), at);
        assert_eq!(
            to_millis(SystemTime::UNIX_EPOCH - Duration::from_secs(1)),
            0
        );
    }

    #[test]
    fn opening_the_same_connection_again_counts_it() {
        let dir = spelaionssh_testing::folder();
        let mut db = Database::open(&dir.path().join("state.db")).unwrap();
        let web = ConnectionRef::personal("web-1");
        assert_eq!(db.times_opened(&web), None);
        db.record_opened(&web, SystemTime::now()).unwrap();
        db.record_opened(&web, SystemTime::now()).unwrap();
        assert_eq!(db.times_opened(&web), Some(2));
    }

    #[test]
    fn an_older_time_does_not_move_a_recent_connection_back() {
        let dir = spelaionssh_testing::folder();
        let mut db = Database::open(&dir.path().join("state.db")).unwrap();
        let web = ConnectionRef::personal("web-1");
        let late = SystemTime::UNIX_EPOCH + Duration::from_secs(2000);
        let early = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
        db.record_opened(&web, late).unwrap();
        db.record_opened(&web, early).unwrap();
        assert_eq!(db.recent(1).unwrap()[0].last_opened, late);
    }

    #[test]
    fn pins_keep_the_order_they_were_pinned_in_and_pinning_again_changes_nothing() {
        let dir = spelaionssh_testing::folder();
        let mut db = Database::open(&dir.path().join("state.db")).unwrap();
        let web = ConnectionRef::personal("web-1");
        let db1 = ConnectionRef::in_folder("/teams/ops", "db-1");
        let at = |s| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
        db.pin(&db1, at(1)).unwrap();
        db.pin(&web, at(2)).unwrap();
        db.pin(&db1, at(3)).unwrap();
        assert_eq!(db.pinned().unwrap(), vec![db1.clone(), web.clone()]);
        db.unpin(&db1).unwrap();
        db.unpin(&db1).unwrap();
        assert_eq!(db.pinned().unwrap(), vec![web]);
    }

    #[test]
    fn a_moved_connection_keeps_its_pin_and_its_recent_row_and_a_deleted_one_loses_both() {
        let dir = spelaionssh_testing::folder();
        let mut db = Database::open(&dir.path().join("state.db")).unwrap();
        let old = ConnectionRef::personal("web-1");
        let new = ConnectionRef::personal("prod/web-1");
        db.pin(&old, SystemTime::now()).unwrap();
        db.record_opened(&old, SystemTime::now()).unwrap();
        db.record_opened(&old, SystemTime::now()).unwrap();
        db.moved(&[(old.clone(), new.clone())]).unwrap();
        assert_eq!(db.pinned().unwrap(), vec![new.clone()]);
        assert_eq!(
            (db.times_opened(&old), db.times_opened(&new)),
            (None, Some(2))
        );

        db.forget(std::slice::from_ref(&new)).unwrap();
        assert!(db.pinned().unwrap().is_empty());
        assert_eq!(db.times_opened(&new), None);
    }

    #[test]
    fn a_folders_servers_move_and_are_forgotten_together_and_no_other_does() {
        let dir = spelaionssh_testing::folder();
        let mut db = Database::open(&dir.path().join("state.db")).unwrap();
        let personal = ConnectionRef::personal;
        // A time each: pins of the same millisecond have no order of their own.
        for (second, id) in (1..).zip(["lab/web", "lab/db", "laboratory/web"]) {
            let at = SystemTime::UNIX_EPOCH + Duration::from_secs(second);
            db.pin(&personal(id), at).unwrap();
        }
        // Left there by a server that is gone: it is not the one that moves there now.
        db.record_opened(&personal("prod/db"), SystemTime::now())
            .unwrap();
        let moves = [
            (personal("lab/web"), personal("prod/web")),
            (personal("lab/db"), personal("prod/db")),
        ];
        db.moved(&moves).unwrap();
        assert_eq!(
            db.pinned().unwrap(),
            vec![
                personal("prod/web"),
                personal("prod/db"),
                personal("laboratory/web")
            ]
        );
        assert_eq!(db.times_opened(&personal("prod/db")), None);
        db.forget(&[personal("prod/web"), personal("prod/db")])
            .unwrap();
        assert_eq!(db.pinned().unwrap(), vec![personal("laboratory/web")]);
    }

    #[test]
    fn the_parent_folder_is_created() {
        let dir = spelaionssh_testing::folder();
        let path = dir.path().join("ssh").join("state.db");
        Database::open(&path).unwrap();
        assert!(path.is_file());
    }
}
