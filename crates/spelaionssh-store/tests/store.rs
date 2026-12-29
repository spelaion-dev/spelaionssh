//! The store as its users see it: opening, refusing a newer file, recent connections.

use std::time::{Duration, SystemTime};

use rusqlite::Connection;
use spelaionssh_store::{ConnectionRef, SCHEMA_VERSION, Store, StoreError};

fn at(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

fn user_version(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

fn journal_mode(conn: &Connection) -> String {
    conn.pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap()
}

#[tokio::test]
async fn a_new_file_is_created_in_wal_mode_at_the_latest_version() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join("ssh").join(spelaionssh_store::FILE_NAME);
    let store = Store::open(&path).await.unwrap();
    assert_eq!(store.path(), path);

    let conn = Connection::open(&path).unwrap();
    assert_eq!(journal_mode(&conn), "wal");
    assert_eq!(user_version(&conn), i64::from(SCHEMA_VERSION));
}

#[tokio::test]
async fn a_file_from_a_newer_version_is_refused_and_left_untouched() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join("state.db");
    let newer = i64::from(SCHEMA_VERSION) + 1;
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE from_the_future (x INTEGER); INSERT INTO from_the_future VALUES (7);",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", newer).unwrap();
    }
    let before = std::fs::read(&path).unwrap();

    let error = Store::open(&path).await.unwrap_err();
    match &error {
        StoreError::NewerVersion {
            path: named,
            found,
            supported,
        } => {
            assert_eq!(named, &path);
            assert_eq!(i64::from(*found), newer);
            assert_eq!(*supported, SCHEMA_VERSION);
        }
        other => panic!("expected NewerVersion, got {other:?}"),
    }
    let message = error.to_string();
    assert!(message.contains("newer version"), "{message}");
    assert!(message.contains(&path.display().to_string()), "{message}");

    assert_eq!(std::fs::read(&path).unwrap(), before, "the file changed");
    let conn = Connection::open(&path).unwrap();
    assert_eq!(journal_mode(&conn), "delete", "the journal mode changed");
    assert_eq!(user_version(&conn), newer);
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(tables, vec!["from_the_future".to_owned()]);
}

#[tokio::test]
async fn a_file_that_is_not_a_database_is_refused_by_name() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join("state.db");
    std::fs::write(
        &path,
        b"this is not a SQLite database, just some bytes long enough",
    )
    .unwrap();
    let error = Store::open(&path).await.unwrap_err();
    assert!(matches!(error, StoreError::Open { .. }), "{error:?}");
    assert!(error.to_string().contains(&path.display().to_string()));
}

#[tokio::test]
async fn recent_connections_come_latest_first() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join("state.db")).await.unwrap();
    let personal = ConnectionRef::personal("web-1");
    let team = ConnectionRef::in_folder(dir.path().join("team"), "web-1");
    let db = ConnectionRef::personal("db-1");

    store
        .record_opened(personal.clone(), at(100))
        .await
        .unwrap();
    store.record_opened(team.clone(), at(200)).await.unwrap();
    store.record_opened(db.clone(), at(300)).await.unwrap();
    store
        .record_opened(personal.clone(), at(400))
        .await
        .unwrap();

    let recent = store.recent(10).await.unwrap();
    let order: Vec<_> = recent.iter().map(|r| r.connection.clone()).collect();
    assert_eq!(order, vec![personal.clone(), db.clone(), team.clone()]);
    assert_eq!(recent[0].times_opened, 2);
    assert_eq!(recent[0].last_opened, at(400));
    assert_eq!(recent[2].times_opened, 1);

    assert_eq!(store.recent(2).await.unwrap().len(), 2);

    store.forget_recent(db.clone()).await.unwrap();
    store.forget_recent(db).await.unwrap();
    let order: Vec<_> = store
        .recent(10)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.connection)
        .collect();
    assert_eq!(order, vec![personal, team]);
}

#[tokio::test]
async fn recent_connections_survive_reopening_the_file() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join("state.db");
    let web = ConnectionRef::personal("web-1");
    {
        let store = Store::open(&path).await.unwrap();
        store.record_opened(web.clone(), at(100)).await.unwrap();
    }
    let store = Store::open(&path).await.unwrap();
    let recent = store.recent(10).await.unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].connection, web);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clones_of_one_store_are_shared_across_tasks() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join("state.db")).await.unwrap();
    let shared = ConnectionRef::personal("shared");
    let tasks: Vec<_> = (0..8)
        .map(|_| {
            let store = store.clone();
            let shared = shared.clone();
            tokio::spawn(async move {
                for _ in 0..25 {
                    store
                        .record_opened(shared.clone(), SystemTime::now())
                        .await
                        .unwrap();
                }
            })
        })
        .collect();
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(store.recent(1).await.unwrap()[0].times_opened, 200);
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_is_not_utf8_is_an_error_not_a_lossy_key() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join("state.db")).await.unwrap();
    let folder = std::path::PathBuf::from(OsStr::from_bytes(b"/teams/\xff"));
    let error = store
        .record_opened(ConnectionRef::in_folder(folder, "web-1"), at(1))
        .await
        .unwrap_err();
    assert!(
        matches!(error, StoreError::FolderNotUtf8 { .. }),
        "{error:?}"
    );
}
