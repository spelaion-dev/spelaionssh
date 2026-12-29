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
    // 3: the workspace to restore (SSH-46): the windows in order, each one's tabs in order,
    // and each tab's layout as its nodes in preorder. A node is a split (a direction) or a
    // pane (a connection, as `recent_connection` keys one); `share` is its part of its
    // parent's room. Written whole, every time. And whether the app is running, so the next
    // start knows whether the last one ended or was cut short.
    "CREATE TABLE workspace_window (
        position   INTEGER PRIMARY KEY CHECK (position >= 0),
        active_tab INTEGER CHECK (active_tab >= 0)
    ) STRICT;
    CREATE TABLE workspace_tab (
        window   INTEGER NOT NULL REFERENCES workspace_window (position) ON DELETE CASCADE,
        position INTEGER NOT NULL CHECK (position >= 0),
        focused  INTEGER NOT NULL CHECK (focused >= 0),
        zoomed   INTEGER NOT NULL CHECK (zoomed IN (0, 1)),
        PRIMARY KEY (window, position)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE workspace_node (
        window      INTEGER NOT NULL,
        tab         INTEGER NOT NULL,
        node        INTEGER NOT NULL CHECK (node >= 0),
        parent      INTEGER,
        share       REAL    NOT NULL CHECK (share > 0 AND share <= 1),
        direction   TEXT    CHECK (direction IN ('row', 'column')),
        folder      TEXT,
        id          TEXT,
        custom_name TEXT,
        CHECK ((direction IS NULL) = (id IS NOT NULL)),
        CHECK ((folder IS NULL) = (id IS NULL)),
        CHECK (custom_name IS NULL OR id IS NOT NULL),
        CHECK ((parent IS NULL) = (node = 0)),
        CHECK (parent IS NULL OR parent < node),
        PRIMARY KEY (window, tab, node),
        FOREIGN KEY (window, tab) REFERENCES workspace_tab (window, position) ON DELETE CASCADE
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE app_run (
        only    INTEGER PRIMARY KEY CHECK (only = 1),
        running INTEGER NOT NULL CHECK (running IN (0, 1))
    ) STRICT;",
    // 4: pinned connections (SSH-137, CONN-9), keyed as `recent_connection` is, in the order
    // the person pinned them. The person's own: never written to a server's file or a team
    // folder.
    "CREATE TABLE pinned_connection (
        folder    TEXT    NOT NULL,
        id        TEXT    NOT NULL,
        pinned_ms INTEGER NOT NULL,
        PRIMARY KEY (folder, id)
    ) STRICT, WITHOUT ROWID;",
    // 5: agents in containers and pods (SSH-106, CONT-12). A call may be about a cluster entry
    // (`cluster_folder` and `cluster_id`, '' for a personal entry's folder) instead of a
    // server, and may have run inside a container or a pod (`inside`, in the core's words).
    // Entries appended before have neither.
    "ALTER TABLE audit_entry ADD COLUMN cluster_folder TEXT;
    ALTER TABLE audit_entry ADD COLUMN cluster_id TEXT;
    ALTER TABLE audit_entry ADD COLUMN inside TEXT;",
    // 6: the files panel beside a terminal (SSH-266): the width the person gave it, in the
    // page's pixels, and this machine's list's share of it when both lists show; NULL for the
    // default. Windows saved before have neither.
    "ALTER TABLE workspace_window ADD COLUMN files_width REAL
        CHECK (files_width IS NULL OR files_width > 0);
    ALTER TABLE workspace_window ADD COLUMN files_local_share REAL
        CHECK (files_local_share IS NULL OR (files_local_share > 0 AND files_local_share < 1));",
    // 7: connections agents propose (SSH-275, ADR-035). A proposal waits for the person, then is
    // accepted or refused once, never changed after: the triggers refuse any other change from
    // any process. Each item is kept as the agent sent it once checked (JSON of the allowed
    // fields only), in the call's order counted from 1. `proposal_origin` marks a connection
    // added from one, keyed as `recent_connection` is: information, not a barrier. And an
    // audit entry may be about a proposal: the agent's call and the person's answer.
    "CREATE TABLE proposal (
        id          INTEGER PRIMARY KEY,
        received_ms INTEGER NOT NULL,
        client      TEXT    NOT NULL,
        state       TEXT    NOT NULL CHECK (state IN ('waiting', 'accepted', 'refused')),
        answered_ms INTEGER,
        CHECK ((state = 'waiting') = (answered_ms IS NULL))
    ) STRICT;
    CREATE INDEX proposal_by_state ON proposal (state);
    CREATE TABLE proposal_item (
        proposal INTEGER NOT NULL REFERENCES proposal (id),
        item     INTEGER NOT NULL CHECK (item > 0),
        body     TEXT    NOT NULL,
        PRIMARY KEY (proposal, item)
    ) STRICT, WITHOUT ROWID;
    CREATE TRIGGER proposal_answered_once BEFORE UPDATE ON proposal
    WHEN OLD.state <> 'waiting' OR NEW.state = 'waiting' OR NEW.id <> OLD.id
        OR NEW.received_ms <> OLD.received_ms OR NEW.client <> OLD.client
    BEGIN SELECT RAISE(ABORT, 'a proposal is answered once, and never changed after'); END;
    CREATE TRIGGER proposal_never_deleted BEFORE DELETE ON proposal
    BEGIN SELECT RAISE(ABORT, 'proposals are never deleted'); END;
    CREATE TRIGGER proposal_item_never_changed BEFORE UPDATE ON proposal_item
    BEGIN SELECT RAISE(ABORT, 'a proposal''s items are never changed'); END;
    CREATE TRIGGER proposal_item_never_deleted BEFORE DELETE ON proposal_item
    BEGIN SELECT RAISE(ABORT, 'a proposal''s items are never deleted'); END;
    CREATE TABLE proposal_origin (
        folder   TEXT    NOT NULL,
        id       TEXT    NOT NULL,
        proposal INTEGER NOT NULL REFERENCES proposal (id),
        added_ms INTEGER NOT NULL,
        PRIMARY KEY (folder, id)
    ) STRICT, WITHOUT ROWID;
    ALTER TABLE audit_entry ADD COLUMN proposal INTEGER;",
    // 8: which run of the MCP server a call came to, and how long it took (SSH-301). Both are
    // known when the entry is appended, so no entry is changed for them; entries appended
    // before have neither, nor has what the person does in the app.
    "ALTER TABLE audit_entry ADD COLUMN session TEXT CHECK (session <> '');
    ALTER TABLE audit_entry ADD COLUMN duration_ms INTEGER CHECK (duration_ms >= 0);",
    // 9: the person may clear the audit (SSH-317, ADR-038). The rule that refused every delete
    // becomes one that asks for the record of a clearing: an entry goes only when a later one
    // exists, and such a record never goes. That record, and no other entry, says how many went
    // and when the oldest and the newest were. The delete rule reads the latest clearing from
    // the end, so clearing a long audit does not read it once per entry. `REPLACE` deletes the
    // entry in its way without asking the delete rule: an insert over an entry is refused too.
    "DROP TRIGGER audit_entry_never_deleted;
    ALTER TABLE audit_entry ADD COLUMN cleared_count INTEGER
        CHECK (CASE WHEN action = 'clear_audit' THEN coalesce(cleared_count, 0) > 0
                    ELSE cleared_count IS NULL END);
    ALTER TABLE audit_entry ADD COLUMN cleared_oldest_ms INTEGER
        CHECK ((action = 'clear_audit') = (cleared_oldest_ms IS NOT NULL));
    ALTER TABLE audit_entry ADD COLUMN cleared_newest_ms INTEGER
        CHECK ((action = 'clear_audit') = (cleared_newest_ms IS NOT NULL));
    CREATE TRIGGER audit_entry_deleted_only_by_a_clearing BEFORE DELETE ON audit_entry
    WHEN OLD.action = 'clear_audit' OR OLD.sequence > coalesce(
        (SELECT max(sequence) FROM audit_entry WHERE action = 'clear_audit'), 0)
    BEGIN SELECT RAISE(ABORT, 'audit entries are never deleted without the record of a clearing, which is never deleted'); END;
    CREATE TRIGGER audit_entry_never_replaced BEFORE INSERT ON audit_entry
    WHEN EXISTS (SELECT 1 FROM audit_entry WHERE sequence = NEW.sequence)
    BEGIN SELECT RAISE(ABORT, 'audit entries are never replaced'); END;",
    // 10: `REPLACE` deletes the row in its way without asking the delete rule, for a proposal and
    // its items as for an audit entry: an insert over one is refused too (SSH-331, ADR-035).
    "CREATE TRIGGER proposal_never_replaced BEFORE INSERT ON proposal
    WHEN EXISTS (SELECT 1 FROM proposal WHERE id = NEW.id)
    BEGIN SELECT RAISE(ABORT, 'proposals are never replaced'); END;
    CREATE TRIGGER proposal_item_never_replaced BEFORE INSERT ON proposal_item
    WHEN EXISTS (SELECT 1 FROM proposal_item WHERE proposal = NEW.proposal AND item = NEW.item)
    BEGIN SELECT RAISE(ABORT, 'a proposal''s items are never replaced'); END;",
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
        if version >= 3 {
            conn.execute_batch(
                "INSERT INTO workspace_window (position, active_tab) VALUES (0, 0);
                 INSERT INTO workspace_tab (window, position, focused, zoomed) VALUES (0, 0, 1, 0);
                 INSERT INTO workspace_node (window, tab, node, parent, share, direction, folder, id, custom_name)
                 VALUES (0, 0, 0, NULL, 1.0, 'row', NULL, NULL, NULL),
                        (0, 0, 1, 0, 0.5, NULL, '', 'web-1', 'deploy'),
                        (0, 0, 2, 0, 0.5, NULL, '/teams/ops', 'web-1', NULL);
                 INSERT INTO app_run (only, running) VALUES (1, 0);",
            )
            .unwrap();
        }
        if version >= 6 {
            conn.execute(
                "UPDATE workspace_window SET files_width = 640.0, files_local_share = 0.4",
                [],
            )
            .unwrap();
        }
        if version >= 7 {
            conn.execute_batch(
                "INSERT INTO proposal (id, received_ms, client, state, answered_ms)
                 VALUES (1, 4000, 'codex', 'waiting', NULL), (2, 4100, 'codex', 'accepted', 4200);
                 INSERT INTO proposal_item (proposal, item, body)
                 VALUES (1, 1, '{\"host\":\"web-9\"}'), (2, 1, '{\"host\":\"db-1\"}');
                 INSERT INTO proposal_origin (folder, id, proposal, added_ms)
                 VALUES ('', 'from-agents/db-1', 2, 4200);",
            )
            .unwrap();
        }
        if version >= 8 {
            conn.execute(
                "INSERT INTO audit_entry (at_ms, client, folder, id, action, request, outcome,
                     message, session, duration_ms)
                 VALUES (5000, 'codex', '', 'web-1', 'run_command', 'id', 'done', 'exit 0', 's-1', 40)",
                [],
            )
            .unwrap();
        }
        if version >= 9 {
            conn.execute(
                "INSERT INTO audit_entry (at_ms, client, action, request, outcome, message,
                     cleared_count, cleared_oldest_ms, cleared_newest_ms)
                 VALUES (6000, 'the person', 'clear_audit', '', 'done', '2 went', 2, 100, 200)",
                [],
            )
            .unwrap();
        }
        if version >= 4 {
            conn.execute(
                "INSERT INTO pinned_connection (folder, id, pinned_ms)
                 VALUES ('/teams/ops', 'db-1', 500), ('', 'web-1', 600)",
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
        assert_eq!(
            audit.len(),
            [2, 8, 9].iter().filter(|added| version >= **added).count(),
            "{audit:?}"
        );
        let (clearings, calls): (Vec<_>, Vec<_>) = audit
            .iter()
            .partition(|record| record.entry.action == crate::AuditAction::ClearAudit);
        assert!(calls.iter().all(|record| record.cleared.is_none()));
        if version >= 8 {
            assert_eq!(calls[0].entry.session.as_deref(), Some("s-1"));
            assert_eq!(calls[0].entry.duration, Some(Duration::from_millis(40)));
        }
        if version >= 9 {
            let time = |ms| SystemTime::UNIX_EPOCH + Duration::from_millis(ms);
            assert_eq!(
                clearings[0].cleared,
                Some(crate::AuditCleared {
                    count: 2,
                    oldest: time(100),
                    newest: time(200),
                })
            );
        }
        if let Some(oldest) = audit.last() {
            assert_eq!(
                (&oldest.entry.session, oldest.entry.duration),
                (&None, None)
            );
        }
        let workspace = db.workspace().unwrap();
        if version >= 3 {
            let tab = &workspace.windows[0].tabs[0];
            assert_eq!((tab.focused, tab.zoomed, tab.layout.panes()), (1, false, 2));
            let files = workspace.windows[0].files;
            if version >= 6 {
                assert_eq!((files.width, files.local_share), (Some(640.0), Some(0.4)));
            } else {
                assert_eq!(files, crate::FilesPanel::default());
            }
            assert_eq!(db.begin_run().unwrap(), crate::PreviousRun::Ended);
        } else {
            assert!(workspace.windows.is_empty(), "{workspace:?}");
            assert_eq!(db.begin_run().unwrap(), crate::PreviousRun::None);
        }
        let waiting = db.proposals(crate::ProposalState::Waiting).unwrap();
        let origin = db
            .proposal_origin(&ConnectionRef::personal("from-agents/db-1"))
            .unwrap();
        if version >= 7 {
            assert_eq!(waiting.len(), 1, "{waiting:?}");
            assert_eq!(
                waiting[0].items,
                vec![(1, r#"{"host":"web-9"}"#.to_owned())]
            );
            assert_eq!(
                origin.map(|origin| origin.proposal),
                Some(crate::ProposalId(2))
            );
        } else {
            assert!(waiting.is_empty(), "{waiting:?}");
            assert_eq!(origin, None);
        }
        let pinned = db.pinned().unwrap();
        if version >= 4 {
            assert_eq!(
                pinned,
                vec![
                    ConnectionRef::in_folder("/teams/ops", "db-1"),
                    ConnectionRef::personal("web-1"),
                ]
            );
        } else {
            assert!(pinned.is_empty(), "{pinned:?}");
        }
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
            let dir = spelaionssh_testing::folder();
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
        let dir = spelaionssh_testing::folder();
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
        let dir = spelaionssh_testing::folder();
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
        let dir = spelaionssh_testing::folder();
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
        let dir = spelaionssh_testing::folder();
        let path = dir.path().join("state.db");
        let mut conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", -1).unwrap();
        assert!(matches!(
            run(&mut conn, &path),
            Err(StoreError::NewerVersion { .. })
        ));
    }
}
