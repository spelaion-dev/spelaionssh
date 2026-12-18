//! The audit (SSH-60, ADR-011, ADR-013): appended, read back in order, kept across processes,
//! and never changed or deleted, not even by SQL from another program.

use std::time::{Duration, SystemTime};

use spelaionssh_store::{
    AuditAction, AuditEntry, AuditOutcome, AuditQuery, ConnectionRef, FILE_NAME, Store,
};

fn entry(request: &str, outcome: AuditOutcome) -> AuditEntry {
    AuditEntry {
        at: SystemTime::UNIX_EPOCH + Duration::from_millis(1_700_000_000_123),
        client: "codex-cli 0.146".into(),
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

#[tokio::test]
async fn entries_are_filtered_by_connection_tool_and_outcome() {
    let dir = tempfile::tempdir().unwrap();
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
    let dir = tempfile::tempdir().unwrap();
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
    let dir = tempfile::tempdir().unwrap();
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
    let dir = tempfile::tempdir().unwrap();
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
