//! The person clears the audit (ADR-038): the whole of it, at once, with a record of the
//! clearing that stays. The table itself refuses any other way of losing or changing an entry,
//! whoever asks, and what was cleared is not left in the file.

use std::path::Path;
use std::time::{Duration, SystemTime};

use spelaionssh_store::{
    AuditAction, AuditCleared, AuditEntry, AuditOutcome, AuditQuery, AuditRecord, ConnectionRef,
    FILE_NAME, Store,
};

fn at(ms: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_millis(ms)
}

fn call(request: &str, at_ms: u64) -> AuditEntry {
    AuditEntry {
        at: at(at_ms),
        client: "codex-cli 0.146".into(),
        session: Some("s-1".into()),
        duration: Some(Duration::from_millis(5)),
        connection: Some(ConnectionRef::personal("lab")),
        cluster: None,
        inside: None,
        proposal: None,
        action: AuditAction::RunCommand,
        request: request.into(),
        outcome: AuditOutcome::Done,
        message: "exit 0".into(),
    }
}

/// The record of a clearing, as the core words it.
fn clearing(cleared: &AuditCleared) -> AuditEntry {
    AuditEntry {
        at: at(9_000),
        client: "the person".into(),
        session: None,
        duration: None,
        connection: None,
        action: AuditAction::ClearAudit,
        request: String::new(),
        message: format!("{} deleted", cleared.count),
        ..call("", 0)
    }
}

/// A store with one call for each of `requests`, a second apart from the first at 1 s.
async fn with_calls(path: &Path, requests: &[&str]) -> Store {
    let store = Store::open(path).await.unwrap();
    for (n, request) in (1u64..).zip(requests) {
        store.append_audit(call(request, n * 1_000)).await.unwrap();
    }
    store
}

async fn all(store: &Store) -> Vec<AuditRecord> {
    store.audit(100_000).await.unwrap()
}

fn sequences(records: &[AuditRecord]) -> Vec<u64> {
    records.iter().map(|record| record.sequence).collect()
}

/// `sql`, run by another program with the file open.
fn outside(path: &Path, sql: &str) -> Result<(), String> {
    rusqlite::Connection::open(path)
        .unwrap()
        .execute_batch(sql)
        .map_err(|error| error.to_string())
}

#[tokio::test]
async fn clearing_deletes_every_call_and_leaves_a_record_of_what_went() {
    let dir = spelaionssh_testing::folder();
    let store = with_calls(&dir.path().join(FILE_NAME), &["one", "two", "three"]).await;
    let clearable = store.audit_clearable().await.unwrap().unwrap();
    let whole = AuditCleared {
        count: 3,
        oldest: at(1_000),
        newest: at(3_000),
    };
    assert_eq!((clearable.what, clearable.up_to), (whole, 3));

    let cleared = store.clear_audit(3, clearing).await.unwrap();
    assert_eq!(cleared, Some(whole));
    let left = all(&store).await;
    assert_eq!(
        left,
        [AuditRecord {
            sequence: 4,
            entry: clearing(&whole),
            cleared: Some(whole),
        }]
    );
    // The record is not a call: nothing is left to clear, and it is of no session.
    assert_eq!(store.audit_clearable().await.unwrap(), None);
    assert!(store.audit_sessions(10).await.unwrap().is_empty());
    let page = store.audit_page(AuditQuery::latest(10)).await.unwrap();
    assert_eq!((page.records.len(), page.total), (1, 1));
}

#[tokio::test]
async fn with_nothing_to_clear_no_record_is_written() {
    let dir = spelaionssh_testing::folder();
    let store = with_calls(&dir.path().join(FILE_NAME), &["one"]).await;
    // Another window cleared it first.
    store.clear_audit(1, clearing).await.unwrap().unwrap();
    assert_eq!(store.clear_audit(1, clearing).await.unwrap(), None);
    assert_eq!(sequences(&all(&store).await), [2]);
}

#[tokio::test]
async fn a_call_appended_after_the_count_stays_and_numbers_are_never_given_again() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let store = with_calls(&path, &["one", "two"]).await;
    let counted = store.audit_clearable().await.unwrap().unwrap();
    // `spelaionssh mcp`, while the dialog is open.
    let other = Store::open(&path).await.unwrap();
    assert_eq!(other.append_audit(call("late", 7_000)).await.unwrap(), 3);

    let cleared = store
        .clear_audit(counted.up_to, clearing)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((cleared.count, cleared.newest), (2, at(2_000)));
    let left = all(&store).await;
    assert_eq!(sequences(&left), [4, 3]);
    assert_eq!(left[1].entry.request, "late");

    // A later clearing keeps the record of the first, and the numbers go on.
    assert_eq!(other.append_audit(call("next", 8_000)).await.unwrap(), 5);
    let again = store.audit_clearable().await.unwrap().unwrap();
    assert_eq!((again.what.count, again.up_to), (2, 5));
    store.clear_audit(5, clearing).await.unwrap().unwrap();
    assert_eq!(sequences(&all(&store).await), [6, 4]);
    assert_eq!(other.append_audit(call("after", 9_500)).await.unwrap(), 7);

    // Pages go on past the gaps, each entry once.
    let mut paged = Vec::new();
    let mut older_than = None;
    loop {
        let page = store
            .audit_query(AuditQuery {
                older_than,
                ..AuditQuery::latest(1)
            })
            .await
            .unwrap();
        let Some(last) = page.last() else { break };
        older_than = Some(last.sequence);
        paged.extend(sequences(&page));
    }
    assert_eq!(paged, [7, 6, 4]);
}

#[tokio::test]
async fn calls_only_leaves_the_clearings_out() {
    let dir = spelaionssh_testing::folder();
    let store = with_calls(&dir.path().join(FILE_NAME), &["one", "two"]).await;
    store.clear_audit(1, clearing).await.unwrap().unwrap();
    let calls = AuditQuery {
        calls_only: true,
        ..AuditQuery::latest(1)
    };
    let page = store.audit_page(calls.clone()).await.unwrap();
    assert_eq!((sequences(&page.records), page.total), (vec![2], 1));
    store.clear_audit(2, clearing).await.unwrap().unwrap();
    assert!(store.audit_query(calls).await.unwrap().is_empty());
    // And the clearings alone, by their tool.
    let clearings = store
        .audit_query(AuditQuery {
            action: Some(AuditAction::ClearAudit),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!(sequences(&clearings), [4, 3]);
}

#[tokio::test]
async fn no_program_deletes_an_entry_with_no_record_of_a_clearing() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let store = with_calls(&path, &["one", "two"]).await;
    let before = all(&store).await;
    for sql in [
        "DELETE FROM audit_entry",
        "DELETE FROM audit_entry WHERE sequence = 1",
        // A record that says nothing of what went, or that is not one, does not open the way.
        "BEGIN; INSERT INTO audit_entry (at_ms, client, action, request, outcome, message)
             VALUES (0, 'x', 'clear_audit', '', 'done', ''); DELETE FROM audit_entry WHERE sequence < 3; COMMIT",
        "BEGIN; INSERT INTO audit_entry (at_ms, client, action, request, outcome, message, cleared_count, cleared_oldest_ms, cleared_newest_ms)
             VALUES (0, 'x', 'clear_audit', '', 'done', '', 0, 1, 1); DELETE FROM audit_entry WHERE sequence < 3; COMMIT",
        "BEGIN; INSERT INTO audit_entry (at_ms, client, action, request, outcome, message, cleared_count)
             VALUES (0, 'x', 'run_command', '', 'done', '', 2); DELETE FROM audit_entry WHERE sequence < 3; COMMIT",
        // Nor does a record older than the entry.
        "INSERT INTO audit_entry (sequence, at_ms, client, action, request, outcome, message, cleared_count, cleared_oldest_ms, cleared_newest_ms)
             VALUES (0, 0, 'x', 'clear_audit', '', 'done', '', 1, 1, 1); DELETE FROM audit_entry WHERE sequence = 1",
    ] {
        assert!(outside(&path, sql).is_err(), "{sql}");
        let mut now = all(&store).await;
        now.retain(|record| record.sequence > 0);
        assert_eq!(now, before, "{sql}");
    }
}

#[tokio::test]
async fn no_program_deletes_or_changes_the_record_of_a_clearing() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let store = with_calls(&path, &["one", "two"]).await;
    store.clear_audit(1, clearing).await.unwrap().unwrap();
    // A later clearing does not open the way to the earlier record either.
    store.clear_audit(2, clearing).await.unwrap().unwrap();
    let before = all(&store).await;
    assert_eq!(sequences(&before), [4, 3]);
    for sql in [
        "DELETE FROM audit_entry WHERE action = 'clear_audit'",
        "DELETE FROM audit_entry WHERE sequence = 3",
        "UPDATE audit_entry SET cleared_count = 1",
        "UPDATE audit_entry SET action = 'run_command', cleared_count = NULL, cleared_oldest_ms = NULL, cleared_newest_ms = NULL",
    ] {
        let error = outside(&path, sql).unwrap_err();
        assert!(error.contains("audit entries are never"), "{sql}: {error}");
        assert_eq!(all(&store).await, before, "{sql}");
    }
}

/// `REPLACE` deletes the row that is in the way without asking the delete rule.
#[tokio::test]
async fn no_program_replaces_an_entry_or_the_record_of_a_clearing() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let store = with_calls(&path, &["one", "two"]).await;
    store.clear_audit(1, clearing).await.unwrap().unwrap();
    let before = all(&store).await;
    assert_eq!(sequences(&before), [3, 2]);
    for sequence in [2, 3] {
        for verb in ["INSERT OR REPLACE", "REPLACE", "INSERT OR IGNORE"] {
            let sql = format!(
                "{verb} INTO audit_entry (sequence, at_ms, client, action, request, outcome, message)
                 VALUES ({sequence}, 0, 'x', 'run_command', 'harmless', 'done', '')"
            );
            let error = outside(&path, &sql).unwrap_err();
            assert!(error.contains("audit entries are never"), "{sql}: {error}");
            assert_eq!(all(&store).await, before, "{sql}");
        }
    }
}

#[tokio::test]
async fn the_functions_that_append_cannot_write_a_clearing() {
    let dir = spelaionssh_testing::folder();
    let store = with_calls(&dir.path().join(FILE_NAME), &["one"]).await;
    let forged = AuditEntry {
        action: AuditAction::ClearAudit,
        ..call("", 2_000)
    };
    assert!(store.append_audit(forged).await.is_err());
    // Nor a clearing be recorded as something else.
    assert!(
        store
            .clear_audit(1, |_| call("uptime", 2_000))
            .await
            .is_err()
    );
    assert_eq!(sequences(&all(&store).await), [1]);
}

#[tokio::test]
async fn a_clearing_that_fails_half_way_deletes_nothing_and_leaves_no_record() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let store = with_calls(&path, &["one", "two", "three"]).await;
    let before = all(&store).await;
    outside(
        &path,
        "CREATE TRIGGER stop BEFORE DELETE ON audit_entry WHEN OLD.request = 'two'
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END",
    )
    .unwrap();
    let error = store.clear_audit(3, clearing).await.unwrap_err();
    assert!(error.to_string().contains(FILE_NAME), "{error}");
    assert_eq!(all(&store).await, before);
    // The way is not left open: a plain delete is still refused.
    assert!(outside(&path, "DELETE FROM audit_entry WHERE sequence = 1").is_err());
    outside(&path, "DROP TRIGGER stop").unwrap();
    assert_eq!(
        store.clear_audit(3, clearing).await.unwrap().unwrap().count,
        3
    );
}

/// The files of the store that hold `text`.
fn files_with(dir: &Path, text: &str) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|file| {
            std::fs::read(file)
                .unwrap()
                .windows(text.len())
                .any(|window| window == text.as_bytes())
        })
        .map(|file| file.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

/// Entries of every size, from a few to a page to several pages of the file.
#[tokio::test]
async fn what_was_cleared_is_not_left_in_the_file_or_its_log() {
    const TEXT: &str = "private-marker-317";
    for size in [0, 60, 900, 3_000, 20_000] {
        let dir = spelaionssh_testing::folder();
        let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
        for n in 0..300u64 {
            let mut entry = call(&format!("{TEXT} {}", "x".repeat(size)), n);
            entry.client = format!("{TEXT} {n}");
            entry.connection = Some(ConnectionRef::personal(TEXT));
            entry.message = TEXT.repeat(usize::try_from(n % 7).unwrap());
            store.append_audit(entry).await.unwrap();
        }
        assert!(!files_with(dir.path(), TEXT).is_empty(), "{size}");
        store.clear_audit(300, clearing).await.unwrap().unwrap();
        assert_eq!(files_with(dir.path(), TEXT), [""; 0], "{size}");
        assert_eq!(all(&store).await.len(), 1);
    }
}

/// Another program in the middle of reading keeps the log from being emptied: the clearing is
/// done all the same, and the reader goes on seeing what it was reading.
#[tokio::test]
async fn a_reader_does_not_stop_a_clearing() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let store = with_calls(&path, &["one", "two"]).await;
    let mut raw = rusqlite::Connection::open(&path).unwrap();
    let reading = raw.transaction().unwrap();
    let count = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row("SELECT count(*) FROM audit_entry", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(count(&reading), 2);
    assert_eq!(
        store.clear_audit(2, clearing).await.unwrap().unwrap().count,
        2
    );
    assert_eq!(sequences(&all(&store).await), [3]);
    assert_eq!(count(&reading), 2);
    drop(reading);
    // The store goes on working, with writes that wait for other programs as before.
    assert_eq!(store.append_audit(call("after", 9_500)).await.unwrap(), 4);
}

/// Proposals and their answers are in tables of their own (ADR-035): a clearing touches none.
#[tokio::test]
async fn proposals_are_kept() {
    use spelaionssh_store::{NewProposal, ProposalState};
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    let new = NewProposal {
        received_at: at(1_000),
        client: "codex".into(),
        items: vec![(1, r#"{"host":"web-9"}"#.into())],
    };
    store
        .add_proposal(new, 10, |_| AuditEntry {
            connection: None,
            action: AuditAction::ProposeConnections,
            ..call("", 1_000)
        })
        .await
        .unwrap();
    store.clear_audit(1, clearing).await.unwrap().unwrap();
    let waiting = store.proposals(ProposalState::Waiting).await.unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].items.len(), 1);
}
