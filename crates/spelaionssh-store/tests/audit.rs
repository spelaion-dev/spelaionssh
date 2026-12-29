//! The audit (SSH-60, ADR-011, ADR-013): appended, read back in order, kept across processes,
//! and never changed or deleted, not even by SQL from another program.

use std::time::{Duration, SystemTime};

use spelaionssh_store::{
    AuditAction, AuditEntry, AuditOutcome, AuditQuery, AuditSession, ConnectionRef, FILE_NAME,
    Store,
};

fn entry(request: &str, outcome: AuditOutcome) -> AuditEntry {
    AuditEntry {
        at: SystemTime::UNIX_EPOCH + Duration::from_millis(1_700_000_000_123),
        client: "codex-cli 0.146".into(),
        session: None,
        duration: None,
        connection: Some(ConnectionRef::in_folder("/teams/ops", "prod/web-1")),
        cluster: None,
        inside: None,
        proposal: None,
        action: AuditAction::RunCommand,
        request: request.into(),
        outcome,
        message: "exit 0".into(),
    }
}

#[tokio::test]
async fn entries_are_appended_and_read_back_latest_first() {
    let dir = spelaionssh_testing::folder();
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
    let dir = spelaionssh_testing::folder();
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

#[tokio::test]
async fn entries_are_filtered_by_connection_tool_and_outcome() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    let team = entry("uptime", AuditOutcome::Done);
    let failed = entry("false", AuditOutcome::Failed);
    let personal = AuditEntry {
        connection: Some(ConnectionRef::personal("prod/web-1")),
        action: AuditAction::ReadFile,
        request: "/etc/hostname".into(),
        ..entry("", AuditOutcome::Refused)
    };
    let listing = AuditEntry {
        connection: None,
        action: AuditAction::ListConnections,
        request: String::new(),
        ..entry("", AuditOutcome::Done)
    };
    for each in [&team, &failed, &personal, &listing] {
        store.append_audit(each.clone()).await.unwrap();
    }
    let read = |query: AuditQuery| {
        let store = store.clone();
        async move {
            store
                .audit_query(query)
                .await
                .unwrap()
                .into_iter()
                .map(|record| record.entry)
                .collect::<Vec<_>>()
        }
    };
    let all = AuditQuery::latest(10);

    // The team's server and the personal one share an id: the folder tells them apart.
    let of_team = AuditQuery {
        connection: Some(ConnectionRef::in_folder("/teams/ops", "prod/web-1")),
        ..all.clone()
    };
    assert_eq!(read(of_team.clone()).await, [failed.clone(), team.clone()]);
    let of_personal = AuditQuery {
        connection: Some(ConnectionRef::personal("prod/web-1")),
        ..all.clone()
    };
    assert_eq!(read(of_personal).await, std::slice::from_ref(&personal));

    let reads = AuditQuery {
        action: Some(AuditAction::ReadFile),
        ..all.clone()
    };
    assert_eq!(read(reads).await, std::slice::from_ref(&personal));
    let done = AuditQuery {
        outcome: Some(AuditOutcome::Done),
        ..all.clone()
    };
    assert_eq!(read(done).await, [listing.clone(), team.clone()]);
    let team_done = AuditQuery {
        outcome: Some(AuditOutcome::Done),
        ..of_team.clone()
    };
    assert_eq!(read(team_done).await, std::slice::from_ref(&team));
    let one = AuditQuery {
        limit: 1,
        ..of_team
    };
    assert_eq!(read(one).await, [failed]);

    // A connection written like SQL is only a name: it matches nothing.
    let injected = AuditQuery {
        connection: Some(ConnectionRef::personal("x' OR '1'='1")),
        ..all
    };
    assert!(read(injected).await.is_empty());
}

#[tokio::test]
async fn a_call_in_a_container_or_a_pod_says_where_it_ran() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    let in_container = AuditEntry {
        inside: Some("container web-1".into()),
        proposal: None,
        ..entry("ls /", AuditOutcome::Done)
    };
    let in_pod = AuditEntry {
        connection: None,
        cluster: Some(ConnectionRef::in_folder("/teams/ops", "shop")),
        inside: Some("pod shop-7d9 (container app)".into()),
        proposal: None,
        ..entry("uptime", AuditOutcome::Done)
    };
    let pods = AuditEntry {
        connection: None,
        cluster: Some(ConnectionRef::personal("lab")),
        action: AuditAction::ListPods,
        request: String::new(),
        ..entry("", AuditOutcome::Done)
    };
    for each in [&in_container, &in_pod, &pods] {
        store.append_audit(each.clone()).await.unwrap();
    }
    let read: Vec<AuditEntry> = store
        .audit(10)
        .await
        .unwrap()
        .into_iter()
        .map(|record| record.entry)
        .collect();
    assert_eq!(read, [pods.clone(), in_pod.clone(), in_container.clone()]);

    let of_cluster = AuditQuery {
        cluster: Some(ConnectionRef::in_folder("/teams/ops", "shop")),
        ..AuditQuery::latest(10)
    };
    let found: Vec<AuditEntry> = store
        .audit_query(of_cluster)
        .await
        .unwrap()
        .into_iter()
        .map(|record| record.entry)
        .collect();
    assert_eq!(found, [in_pod]);
}

/// The sequences of a page, as they were read.
fn sequences(records: &[spelaionssh_store::AuditRecord]) -> Vec<u64> {
    records.iter().map(|record| record.sequence).collect()
}

#[tokio::test]
async fn pages_after_a_cursor_neither_overlap_nor_skip_while_entries_are_appended() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let store = Store::open(&path).await.unwrap();
    // The MCP process is another process with the same file: it appends between the pages.
    let other = Store::open(&path).await.unwrap();
    let mut appended = Vec::new();
    for n in 0..450 {
        let outcome = if n % 3 == 0 {
            AuditOutcome::Refused
        } else {
            AuditOutcome::Done
        };
        appended.push(
            store
                .append_audit(entry(&format!("echo {n}"), outcome))
                .await
                .unwrap(),
        );
    }

    let mut seen: Vec<u64> = Vec::new();
    let mut cursor = None;
    let mut pages = 0;
    loop {
        let page = store
            .audit_query(AuditQuery {
                older_than: cursor,
                ..AuditQuery::latest(200)
            })
            .await
            .unwrap();
        pages += 1;
        // Newer calls appended after the first page never enter a later one.
        for n in 0..5 {
            other
                .append_audit(entry(&format!("later {pages} {n}"), AuditOutcome::Done))
                .await
                .unwrap();
        }
        let Some(last) = page.last() else { break };
        assert!(
            page.windows(2).all(|two| two[0].sequence > two[1].sequence),
            "a page is the latest first"
        );
        cursor = Some(last.sequence);
        seen.extend(sequences(&page));
    }
    assert_eq!(pages, 4, "200, 200, 50, then an empty page");
    let mut expected = appended.clone();
    expected.reverse();
    assert_eq!(seen, expected, "every entry once, in order");

    // With a filter, the cursor pages through only what the filter keeps.
    let refused: Vec<u64> = {
        let mut cursor = None;
        let mut found = Vec::new();
        loop {
            let page = store
                .audit_query(AuditQuery {
                    outcome: Some(AuditOutcome::Refused),
                    older_than: cursor,
                    ..AuditQuery::latest(70)
                })
                .await
                .unwrap();
            let Some(last) = page.last() else { break };
            cursor = Some(last.sequence);
            found.extend(sequences(&page));
        }
        found
    };
    let expected_refused: Vec<u64> = appended
        .iter()
        .enumerate()
        .rev()
        .filter(|(n, _)| n % 3 == 0)
        .map(|(_, sequence)| *sequence)
        .collect();
    assert_eq!(refused, expected_refused);

    // A cursor at the first entry leaves nothing older.
    let none = store
        .audit_query(AuditQuery {
            older_than: Some(appended[0]),
            ..AuditQuery::latest(200)
        })
        .await
        .unwrap();
    assert!(none.is_empty());
}

#[tokio::test]
async fn search_finds_the_request_the_message_and_the_server_and_its_wildcards_are_literal() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    let percent = entry("df -h | grep 100%", AuditOutcome::Done);
    let underscore = entry("cat /etc/my_app.conf", AuditOutcome::Done);
    let bang = entry("echo done!", AuditOutcome::Done);
    let plain = entry("uptime", AuditOutcome::Done);
    let failed = AuditEntry {
        message: "the server could not be reached".into(),
        ..entry("ls", AuditOutcome::Failed)
    };
    let other_server = AuditEntry {
        connection: Some(ConnectionRef::personal("lab/sandbox")),
        ..entry("whoami", AuditOutcome::Done)
    };
    let in_cluster = AuditEntry {
        connection: None,
        cluster: Some(ConnectionRef::personal("shop")),
        inside: Some("pod shop-7d9".into()),
        proposal: None,
        ..entry("hostname", AuditOutcome::Done)
    };
    for each in [
        &percent,
        &underscore,
        &bang,
        &plain,
        &failed,
        &other_server,
        &in_cluster,
    ] {
        store.append_audit(each.clone()).await.unwrap();
    }
    let find = |text: &str| {
        let store = store.clone();
        let query = AuditQuery {
            search: Some(text.to_owned()),
            ..AuditQuery::latest(100)
        };
        async move {
            store
                .audit_query(query)
                .await
                .unwrap()
                .into_iter()
                .map(|record| record.entry)
                .collect::<Vec<_>>()
        }
    };

    // `%` and `_` are only themselves: they match no other character.
    assert_eq!(find("%").await, std::slice::from_ref(&percent));
    assert_eq!(find("100%").await, std::slice::from_ref(&percent));
    assert_eq!(find("_").await, std::slice::from_ref(&underscore));
    assert_eq!(find("y_a").await, std::slice::from_ref(&underscore));
    assert!(find("my%conf").await.is_empty());
    assert!(find("u_time").await.is_empty());
    // The escape character itself is literal too.
    assert_eq!(find("done!").await, std::slice::from_ref(&bang));
    assert!(find("!").await.iter().all(|found| found == &bang));

    // The request, ignoring case; the message; the server; the cluster entry.
    assert_eq!(find("UPTIME").await, std::slice::from_ref(&plain));
    assert_eq!(find("could not be").await, std::slice::from_ref(&failed));
    assert_eq!(find("sandbox").await, std::slice::from_ref(&other_server));
    assert_eq!(find("shop").await, std::slice::from_ref(&in_cluster));
    // Every entry has the server `prod/web-1`, but the cluster's.
    assert_eq!(find("web-1").await.len(), 5);

    // Searched with a filter, both apply.
    let failed_ls = store
        .audit_query(AuditQuery {
            search: Some("ls".into()),
            outcome: Some(AuditOutcome::Failed),
            ..AuditQuery::latest(100)
        })
        .await
        .unwrap();
    assert_eq!(failed_ls.len(), 1);
    assert_eq!(failed_ls[0].entry, failed);

    // Text written like SQL is only text.
    assert!(find("' OR '1'='1").await.is_empty());
}

/// A call of the run `session`, that took `took` milliseconds and ended at `at`, both in
/// milliseconds.
fn timed(session: &str, at: u64, took: u64, outcome: AuditOutcome) -> AuditEntry {
    AuditEntry {
        at: SystemTime::UNIX_EPOCH + Duration::from_millis(at),
        session: Some(session.into()),
        duration: Some(Duration::from_millis(took)),
        ..entry("uptime", outcome)
    }
}

#[tokio::test]
async fn an_entry_keeps_its_session_and_its_duration() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    let call = timed("s-1", 5_000, 1_234, AuditOutcome::Done);
    store.append_audit(call.clone()).await.unwrap();
    // One without either, as the person's answer to a proposal is.
    store
        .append_audit(entry("x", AuditOutcome::Done))
        .await
        .unwrap();
    let read = store.audit(10).await.unwrap();
    assert_eq!(read[1].entry, call);
    assert_eq!(
        (&read[0].entry.session, read[0].entry.duration),
        (&None, None)
    );
}

#[tokio::test]
async fn a_page_says_how_many_entries_its_filters_keep_in_all() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    let nothing = store.audit_page(AuditQuery::latest(2)).await.unwrap();
    assert_eq!((nothing.records.len(), nothing.total), (0, 0));
    for n in 0..7 {
        let outcome = if n % 2 == 0 {
            AuditOutcome::Refused
        } else {
            AuditOutcome::Done
        };
        store
            .append_audit(timed("s-1", n, 0, outcome))
            .await
            .unwrap();
    }
    let first = store.audit_page(AuditQuery::latest(2)).await.unwrap();
    assert_eq!((first.records.len(), first.total), (2, 7));
    // The next page's total is the same: neither the cursor nor the limit counts.
    let next = store
        .audit_page(AuditQuery {
            older_than: Some(first.records[1].sequence),
            ..AuditQuery::latest(2)
        })
        .await
        .unwrap();
    assert_eq!((next.records.len(), next.total), (2, 7));
    // Each filter counts.
    let refused = AuditQuery {
        outcome: Some(AuditOutcome::Refused),
        ..AuditQuery::latest(1)
    };
    assert_eq!(store.audit_page(refused).await.unwrap().total, 4);
    let none = AuditQuery {
        search: Some("%".into()),
        ..AuditQuery::latest(1)
    };
    assert_eq!(store.audit_page(none).await.unwrap().total, 0);
}

#[tokio::test]
async fn sessions_say_their_client_their_first_and_last_call_and_how_the_calls_ended() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    let other = |at, took, outcome| AuditEntry {
        client: "claude-code 2.1".into(),
        ..timed("s-2", at, took, outcome)
    };
    // A call of a tool that does not exist: no server, and nothing of its request.
    let unknown = AuditEntry {
        connection: None,
        action: AuditAction::UnknownTool,
        request: String::new(),
        ..other(9_000, 0, AuditOutcome::Refused)
    };
    // The person's answer in the app is of the session, and is not a call.
    let answer = AuditEntry {
        action: AuditAction::ApproveInApp,
        ..other(7_500, 400, AuditOutcome::Refused)
    };
    for each in [
        timed("s-1", 2_000, 500, AuditOutcome::Done),
        other(6_000, 1_000, AuditOutcome::Failed),
        timed("s-1", 3_000, 10, AuditOutcome::Done),
        answer,
        other(8_000, 900, AuditOutcome::Refused),
        unknown.clone(),
        // From before sessions were recorded: in none.
        entry("uptime", AuditOutcome::Done),
    ] {
        store.append_audit(each).await.unwrap();
    }
    let at = |ms| SystemTime::UNIX_EPOCH + Duration::from_millis(ms);
    let second = AuditSession {
        session: "s-2".into(),
        client: "claude-code 2.1".into(),
        started: at(5_000),
        last_call: at(9_000),
        calls: 3,
        refused: 2,
        failed: 1,
    };
    let first = AuditSession {
        session: "s-1".into(),
        client: "codex-cli 0.146".into(),
        started: at(1_500),
        last_call: at(3_000),
        calls: 2,
        refused: 0,
        failed: 0,
    };
    assert_eq!(
        store.audit_sessions(10).await.unwrap(),
        [second.clone(), first],
        "the one that called last first"
    );
    assert_eq!(store.audit_sessions(1).await.unwrap(), [second]);

    // Opening one shows its entries only, the answer in the app too.
    let page = store
        .audit_page(AuditQuery {
            session: Some("s-2".into()),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!((page.records.len(), page.total), (4, 4));
    assert_eq!(page.records[0].entry, unknown);
}

/// A state file written by SpelaionSSH 0.10.0's own store (its tag, three calls of agents).
#[tokio::test]
async fn a_file_of_the_released_version_keeps_its_entries_with_no_session_and_no_duration() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let released = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/state-0.10.0.db"
    );
    std::fs::copy(released, &path).unwrap();
    let store = Store::open(&path).await.unwrap();
    let page = store.audit_page(AuditQuery::latest(10)).await.unwrap();
    assert_eq!(page.total, 3);
    let requests: Vec<&str> = page
        .records
        .iter()
        .map(|record| record.entry.request.as_str())
        .collect();
    assert_eq!(requests, ["/etc/motd", "uptime", ""]);
    for record in &page.records {
        assert_eq!(record.entry.client, "codex-cli 0.146.0");
        assert_eq!(
            (&record.entry.session, record.entry.duration),
            (&None, None),
            "{record:?}"
        );
    }
    assert!(store.audit_sessions(10).await.unwrap().is_empty());

    // New calls go after them, and the old ones still cannot be changed.
    let new = store
        .append_audit(timed("s-1", 5_000, 7, AuditOutcome::Done))
        .await
        .unwrap();
    assert_eq!(new, 4);
    assert_eq!(store.audit_sessions(10).await.unwrap().len(), 1);
    let raw = rusqlite::Connection::open(&path).unwrap();
    let error = raw
        .execute(
            "UPDATE audit_entry SET session = 's-1', duration_ms = 1",
            [],
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("audit entries are never changed"), "{error}");
}
