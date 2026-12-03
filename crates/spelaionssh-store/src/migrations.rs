//! The numbered migrations of the state file and the code that runs them at open.
//!
//! - Migration `n` (counted from 1) is `MIGRATIONS[n - 1]`. The file's schema version is
//!   SQLite's `user_version`: 0 for a new file, `n` once migration `n` has run.
//! - **A migration is never edited or removed once merged**: files in the wild have run it.
//!   A change to the schema is a new migration at the end of the list.
//! - All the pending migrations run in one `IMMEDIATE` transaction, so a file is either at the
//!   latest version or left as it was, and two processes opening the same new file do not
//!   both migrate it.
//! - Never a column for a secret or for a session's output (ADR-013).

use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{DatabaseError, StoreError};

/// Every migration, in order. Append only.
const MIGRATIONS: &[&str] = &[
    // 1: recent connections. `folder` is the team folder's root, or '' for a personal
    // connection: SQLite treats NULLs as distinct in a primary key, '' it does not.
    "CREATE TABLE recent_connection (
        folder         TEXT    NOT NULL,
        id             TEXT    NOT NULL,
        last_opened_ms INTEGER NOT NULL,
        times_opened   INTEGER NOT NULL CHECK (times_opened > 0),
        PRIMARY KEY (folder, id)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX recent_connection_by_time ON recent_connection (last_opened_ms DESC);",
    // 2: the audit (SSH-60). One row per call of an agent, appended and never changed: the
    // triggers refuse an update or a delete from any process. No column for a secret or for
    // what a server printed.
    "CREATE TABLE audit_entry (
        sequence  INTEGER PRIMARY KEY,
        at_ms     INTEGER NOT NULL,
        client    TEXT    NOT NULL,
        folder    TEXT,
        id        TEXT,
        action    TEXT    NOT NULL,
        request   TEXT    NOT NULL,
        outcome   TEXT    NOT NULL CHECK (outcome IN ('done', 'failed', 'refused')),
        message   TEXT    NOT NULL,
        CHECK ((folder IS NULL) = (id IS NULL))
    ) STRICT;
    CREATE TRIGGER audit_entry_never_changed BEFORE UPDATE ON audit_entry
    BEGIN SELECT RAISE(ABORT, 'audit entries are never changed'); END;
    CREATE TRIGGER audit_entry_never_deleted BEFORE DELETE ON audit_entry
    BEGIN SELECT RAISE(ABORT, 'audit entries are never deleted'); END;",
];

/// The schema version this build writes, and the newest it reads.
pub(crate) const LATEST: u32 = MIGRATIONS.len() as u32;

/// The file's schema version. A negative or out-of-range one counts as newer than any.
pub(crate) fn version(conn: &Connection) -> rusqlite::Result<u32> {
    let raw: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(u32::try_from(raw).unwrap_or(u32::MAX))
}

/// Brings the file to [`LATEST`], or refuses it if it is newer.
pub(crate) fn run(conn: &mut Connection, path: &Path) -> Result<(), StoreError> {
    run_list(conn, path, MIGRATIONS, LATEST)
}

/// Runs `migrations` up to version `target`, refusing a file newer than the list.
fn run_list(
    conn: &mut Connection,
    path: &Path,
    migrations: &[&str],
    target: u32,
) -> Result<(), StoreError> {
    let supported = u32::try_from(migrations.len()).unwrap_or(u32::MAX);
    let database = |source| StoreError::Database {
        path: path.to_path_buf(),
        source: DatabaseError::new(source),
    };
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(database)?;
    // Read again inside the lock: another process may have migrated it since it was opened.
    let found = version(&tx).map_err(database)?;
    if found > supported {
        return Err(StoreError::NewerVersion {
            path: path.to_path_buf(),
            found,
            supported,
        });
    }
    for version in (found + 1)..=target.min(supported) {
        let index = usize::try_from(version - 1).unwrap_or(usize::MAX);
        let migration = |source| StoreError::Migration {
            path: path.to_path_buf(),
            version,
            source: DatabaseError::new(source),
        };
        tx.execute_batch(migrations[index]).map_err(migration)?;
        tx.pragma_update(None, "user_version", version)
            .map_err(migration)?;
    }
    tx.commit().map_err(database)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;
    use crate::{ConnectionRef, RecentConnection};
    use std::time::{Duration, SystemTime};

    /// Writes into a file at `version` the data a user of that version would have, using
    /// only that version's schema. A new migration adds an arm here.
    fn seed(conn: &Connection, version: u32) {
        if version >= 2 {
            conn.execute(
                "INSERT INTO audit_entry (at_ms, client, folder, id, action, request, outcome, message)
                 VALUES (3000, 'codex', '', 'web-1', 'run_command', 'uptime', 'done', 'exit 0')",
                [],
            )
            .unwrap();
        }
        match version {
            0 => {}
            _ => {
                conn.execute(
                    "INSERT INTO recent_connection (folder, id, last_opened_ms, times_opened)
                     VALUES ('', 'web-1', 1000, 3), ('/teams/ops', 'web-1', 2000, 1)",
                    [],
                )
                .unwrap();
            }
        }
    }

    /// What `seed` wrote must still be readable at the latest version.
    fn check_seed(db: &mut Database, version: u32) {
        let audit = db.audit(&crate::AuditQuery::latest(10)).unwrap();
        assert_eq!(audit.len(), usize::from(version >= 2), "{audit:?}");
        let recents = db.recent(10).unwrap();
        match version {
            0 => assert!(recents.is_empty()),
            _ => assert_eq!(
                recents,
                vec![
                    RecentConnection {
                        connection: ConnectionRef::in_folder("/teams/ops", "web-1"),
                        last_opened: SystemTime::UNIX_EPOCH + Duration::from_millis(2000),
                        times_opened: 1,
                    },
                    RecentConnection {
                        connection: ConnectionRef::personal("web-1"),
                        last_opened: SystemTime::UNIX_EPOCH + Duration::from_millis(1000),
                        times_opened: 3,
                    },
                ]
            ),
        }
    }

    #[test]
    fn every_version_from_the_first_migrates_to_the_latest() {
        for start in 0..=LATEST {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("state.db");
            {
                let mut conn = Connection::open(&path).unwrap();
                run_list(&mut conn, &path, MIGRATIONS, start).unwrap();
                assert_eq!(version(&conn).unwrap(), start);
                seed(&conn, start);
            }
            let mut db = Database::open(&path).unwrap();
            assert_eq!(version(db.connection()).unwrap(), LATEST, "from {start}");
            check_seed(&mut db, start);
        }
    }

    #[test]
    fn migrating_twice_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let mut conn = Connection::open(&path).unwrap();
        run(&mut conn, &path).unwrap();
        seed(&conn, LATEST);
        run(&mut conn, &path).unwrap();
        assert_eq!(version(&conn).unwrap(), LATEST);
        drop(conn);
        check_seed(&mut Database::open(&path).unwrap(), LATEST);
    }

    #[test]
    fn a_failed_migration_leaves_the_file_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let mut conn = Connection::open(&path).unwrap();
        run(&mut conn, &path).unwrap();
        seed(&conn, LATEST);

        let mut broken = MIGRATIONS.to_vec();
        broken.push("CREATE TABLE half_done (x INTEGER); THIS IS NOT SQL;");
        let error = run_list(&mut conn, &path, &broken, LATEST + 1).unwrap_err();
        assert!(
            matches!(error, StoreError::Migration { version, .. } if version == LATEST + 1),
            "{error:?}"
        );

        assert_eq!(version(&conn).unwrap(), LATEST);
        let half_done: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name = 'half_done'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(half_done, 0);
        drop(conn);
        check_seed(&mut Database::open(&path).unwrap(), LATEST);
    }

    #[test]
    fn a_file_newer_than_the_list_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let mut conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", LATEST + 1)
            .unwrap();
        let error = run(&mut conn, &path).unwrap_err();
        assert!(
            matches!(
                error,
                StoreError::NewerVersion { found, supported, .. }
                    if found == LATEST + 1 && supported == LATEST
            ),
            "{error:?}"
        );
    }

    #[test]
    fn a_negative_version_counts_as_newer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let mut conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", -1).unwrap();
        assert!(matches!(
            run(&mut conn, &path),
            Err(StoreError::NewerVersion { .. })
        ));
    }
}
