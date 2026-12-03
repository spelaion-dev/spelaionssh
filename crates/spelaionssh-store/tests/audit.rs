//! The audit (SSH-60, ADR-011, ADR-013): appended, read back in order, kept across processes,
//! and never changed or deleted, not even by SQL from another program.

use std::time::{Duration, SystemTime};

use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome, ConnectionRef, FILE_NAME, Store};

fn entry(request: &str, outcome: AuditOutcome) -> AuditEntry {
    AuditEntry {
        at: SystemTime::UNIX_EPOCH + Duration::from_millis(1_700_000_000_123),
        client: "codex-cli 0.146".into(),
        connection: Some(ConnectionRef::in_folder("/teams/ops", "prod/web-1")),
        action: AuditAction::RunCommand,
        request: request.into(),
        outcome,
        message: "exit 0".into(),
    }
}

#[tokio::test]
async fn entries_are_appended_and_read_back_latest_first() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    let first = store
        .append_audit(entry("uptime", AuditOutcome::Done))
        .await
        .unwrap();
    let listing = AuditEntry {
        connection: None,
        action: AuditAction::ListConnections,
        request: String::new(),
        message: "2 connections".into(),
        ..entry("", AuditOutcome::Done)
    };
    let second = store.append_audit(listing.clone()).await.unwrap();
    let refused = AuditEntry {
        connection: Some(ConnectionRef::personal("lab/sandbox")),
        action: AuditAction::WriteFile,
        request: "/etc/motd".into(),
        message: "writing files is not turned on for this connection".into(),
        ..entry("", AuditOutcome::Refused)
    };
    let third = store.append_audit(refused.clone()).await.unwrap();
    assert!(first < second && second < third);

    let read = store.audit(10).await.unwrap();
    let entries: Vec<&AuditEntry> = read.iter().map(|record| &record.entry).collect();
    assert_eq!(
        entries,
        [&refused, &listing, &entry("uptime", AuditOutcome::Done)]
    );
    assert_eq!(store.audit(1).await.unwrap().len(), 1);

    // Kept across a reopen, as another process sees it.
    drop(store);
    let again = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    assert_eq!(again.audit(10).await.unwrap(), read);
}

#[tokio::test]
async fn no_program_can_change_or_delete_an_entry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    let store = Store::open(&path).await.unwrap();
    store
        .append_audit(entry("rm -rf /tmp/x", AuditOutcome::Done))
        .await
        .unwrap();
    // Another program with the file open, writing SQL: refused by the table itself.
    let raw = rusqlite::Connection::open(&path).unwrap();
    for sql in [
        "UPDATE audit_entry SET request = 'uptime'",
        "UPDATE audit_entry SET outcome = 'refused'",
        "DELETE FROM audit_entry",
    ] {
        let error = raw.execute(sql, []).unwrap_err().to_string();
        assert!(error.contains("audit entries are never"), "{sql}: {error}");
    }
    // An outcome that is not one of the three is refused too.
    assert!(
        raw.execute(
            "INSERT INTO audit_entry (at_ms, client, action, request, outcome, message)
             VALUES (0, 'x', 'run_command', 'x', 'allowed', 'x')",
            [],
        )
        .is_err()
    );
    drop(raw);
    let read = store.audit(10).await.unwrap();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].entry.request, "rm -rf /tmp/x");
}
