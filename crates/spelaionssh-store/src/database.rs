//! The open state file: one SQLite connection, owned by the store's thread. Every query of
//! the crate is here or in `migrations`: no SQL leaves the crate.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::{Connection, ErrorCode, TransactionBehavior, params};

use crate::audit::{AuditAction, AuditEntry, AuditOutcome, AuditQuery, AuditRecord};
use crate::error::{DatabaseError, StoreError};
use crate::migrations;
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

    /// `from` is now `to` (its file moved): its pin and its recent row follow it, in one
    /// transaction. Whatever `to` had is replaced.
    pub(crate) fn moved(
        &mut self,
        from: &ConnectionRef,
        to: &ConnectionRef,
    ) -> Result<(), StoreError> {
        let (from_folder, to_folder) = (folder_text(from)?, folder_text(to)?);
        self.write(|tx| {
            for table in ["pinned_connection", "recent_connection"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE folder = ?1 AND id = ?2"),
                    params![to_folder, to.id],
                )?;
                tx.execute(
                    &format!(
                        "UPDATE {table} SET folder = ?3, id = ?4 WHERE folder = ?1 AND id = ?2"
                    ),
                    params![from_folder, from.id, to_folder, to.id],
                )?;
            }
            Ok(())
        })
    }

    /// `connection` is gone (its file deleted): neither pinned nor recent any more.
    pub(crate) fn forget(&mut self, connection: &ConnectionRef) -> Result<(), StoreError> {
        let folder = folder_text(connection)?;
        self.write(|tx| {
            for table in ["pinned_connection", "recent_connection"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE folder = ?1 AND id = ?2"),
                    params![folder, connection.id],
                )?;
            }
            Ok(())
        })
    }

    /// Appends `entry` to the audit, in its own committed transaction; its sequence number.
    pub(crate) fn append_audit(&mut self, entry: &AuditEntry) -> Result<u64, StoreError> {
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
        let at = to_millis(entry.at);
        self.write(|tx| {
            tx.execute(
                "INSERT INTO audit_entry (at_ms, client, folder, id, action, request, outcome,
                     message, cluster_folder, cluster_id, inside)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    at,
                    entry.client,
                    folder,
                    id,
                    entry.action.as_text(),
                    entry.request,
                    entry.outcome.as_text(),
                    entry.message,
                    cluster_folder,
                    cluster_id,
                    entry.inside
                ],
            )?;
            Ok(u64::try_from(tx.last_insert_rowid()).unwrap_or(0))
        })
    }

    /// The latest audit entries `query` keeps, the latest first.
    pub(crate) fn audit(&mut self, query: &AuditQuery) -> Result<Vec<AuditRecord>, StoreError> {
        let limit = i64::try_from(query.limit).unwrap_or(i64::MAX);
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
        let action = query.action.map(AuditAction::as_text);
        let outcome = query.outcome.map(AuditOutcome::as_text);
        let search = query.search.as_deref().map(like_pattern);
        let older_than = query
            .older_than
            .map(|sequence| i64::try_from(sequence).unwrap_or(i64::MAX));
        let rows = self
            .conn
            .prepare(
                "SELECT sequence, at_ms, client, folder, id, action, request, outcome, message,
                     cluster_folder, cluster_id, inside
                 FROM audit_entry
                 WHERE (?1 IS NULL OR (folder = ?1 AND id = ?2))
                   AND (?3 IS NULL OR action = ?3)
                   AND (?4 IS NULL OR outcome = ?4)
                   AND (?6 IS NULL OR (cluster_folder = ?6 AND cluster_id = ?7))
                   AND (?8 IS NULL OR request LIKE ?8 ESCAPE '!' OR message LIKE ?8 ESCAPE '!'
                        OR id LIKE ?8 ESCAPE '!' OR cluster_id LIKE ?8 ESCAPE '!')
                   AND (?9 IS NULL OR sequence < ?9)
                 ORDER BY sequence DESC LIMIT ?5",
            )
            .and_then(|mut statement| {
                statement
                    .query_map(
                        params![
                            folder,
                            id,
                            action,
                            outcome,
                            limit,
                            cluster_folder,
                            cluster_id,
                            search,
                            older_than
                        ],
                        |row| {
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
                                    connection: id.map(|id| ConnectionRef {
                                        folder: folder
                                            .filter(|folder| !folder.is_empty())
                                            .map(PathBuf::from),
                                        id,
                                    }),
                                    action: AuditAction::from_text(&action)
                                        .ok_or_else(|| unknown(5, action.clone()))?,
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
                                },
                            })
                        },
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()
            });
        rows.map_err(|source| self.database_error(source))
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
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("state.db")).unwrap();
        let web = ConnectionRef::personal("web-1");
        assert_eq!(db.times_opened(&web), None);
        db.record_opened(&web, SystemTime::now()).unwrap();
        db.record_opened(&web, SystemTime::now()).unwrap();
        assert_eq!(db.times_opened(&web), Some(2));
    }

    #[test]
    fn an_older_time_does_not_move_a_recent_connection_back() {
        let dir = tempfile::tempdir().unwrap();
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
        let dir = tempfile::tempdir().unwrap();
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
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("state.db")).unwrap();
        let old = ConnectionRef::personal("web-1");
        let new = ConnectionRef::personal("prod/web-1");
        db.pin(&old, SystemTime::now()).unwrap();
        db.record_opened(&old, SystemTime::now()).unwrap();
        db.record_opened(&old, SystemTime::now()).unwrap();
        db.moved(&old, &new).unwrap();
        assert_eq!(db.pinned().unwrap(), vec![new.clone()]);
        assert_eq!(
            (db.times_opened(&old), db.times_opened(&new)),
            (None, Some(2))
        );

        db.forget(&new).unwrap();
        assert!(db.pinned().unwrap().is_empty());
        assert_eq!(db.times_opened(&new), None);
    }

    #[test]
    fn the_parent_folder_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ssh").join("state.db");
        Database::open(&path).unwrap();
        assert!(path.is_file());
    }
}
