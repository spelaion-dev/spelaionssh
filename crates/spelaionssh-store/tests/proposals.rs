//! Connections agents propose (ADR-035), as the store keeps them: recorded with their call's
//! audit entry or not at all, at most a number waiting, answered once and never changed after,
//! not even by SQL from another program; and the mark of a connection added from one, which
//! follows its moves and goes with it.

use std::time::{Duration, SystemTime};

use spelaionssh_store::{
    AuditAction, AuditEntry, AuditOutcome, AuditQuery, ConnectionRef, FILE_NAME, NewProposal,
    ProposalAdded, ProposalAnswer, ProposalAnswered, ProposalState, Store,
};

fn call_entry(added: &ProposalAdded) -> AuditEntry {
    AuditEntry {
        at: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
        client: "codex-cli 0.146".into(),
        session: None,
        duration: None,
        connection: None,
        cluster: None,
        inside: None,
        proposal: None,
        action: AuditAction::ProposeConnections,
        request: "[…]".into(),
        outcome: match added {
            ProposalAdded::Added(_) => AuditOutcome::Done,
            ProposalAdded::Nothing | ProposalAdded::TooManyWaiting { .. } => AuditOutcome::Refused,
        },
        message: format!("{added:?}"),
    }
}

fn answer_entry() -> AuditEntry {
    AuditEntry {
        action: AuditAction::AnswerProposal,
        client: "the person, in SpelaionSSH".into(),
        ..call_entry(&ProposalAdded::Nothing)
    }
}

fn proposal(count: usize) -> NewProposal {
    NewProposal {
        received_at: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
        client: "codex-cli 0.146".into(),
        items: (1..=count)
            .map(|item| (item, format!(r#"{{"host":"web-{item}"}}"#)))
            .collect(),
    }
}

#[tokio::test]
async fn a_proposal_is_recorded_with_its_call_and_the_501st_waiting_is_refused() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    for _ in 0..5 {
        let (added, _) = store
            .add_proposal(proposal(100), 500, call_entry)
            .await
            .unwrap();
        assert!(matches!(added, ProposalAdded::Added(_)), "{added:?}");
    }
    // 500 wait: one more is refused, and nothing of it is stored.
    let (refused, _) = store
        .add_proposal(proposal(1), 500, call_entry)
        .await
        .unwrap();
    assert_eq!(refused, ProposalAdded::TooManyWaiting { waiting: 500 });
    let waiting = store.proposals(ProposalState::Waiting).await.unwrap();
    assert_eq!(waiting.len(), 5);
    assert_eq!(waiting.iter().map(|p| p.items.len()).sum::<usize>(), 500);

    // Every call is in the audit, the refused one too; each stored one names its proposal.
    let audit = store.audit(10).await.unwrap();
    assert_eq!(audit.len(), 6);
    assert_eq!(audit[0].entry.outcome, AuditOutcome::Refused);
    assert_eq!(audit[0].entry.proposal, None);
    let named: Vec<_> = audit[1..].iter().rev().map(|r| r.entry.proposal).collect();
    let ids: Vec<_> = waiting.iter().map(|p| Some(p.id)).collect();
    assert_eq!(named, ids);

    // Once one is refused by the person, room is made.
    let answered = store
        .answer_proposal(
            waiting[0].id,
            ProposalAnswer::Refused,
            SystemTime::now(),
            answer_entry(),
        )
        .await
        .unwrap();
    assert!(matches!(answered, ProposalAnswered::Answered { .. }));
    let (added, _) = store
        .add_proposal(proposal(100), 500, call_entry)
        .await
        .unwrap();
    assert!(matches!(added, ProposalAdded::Added(_)), "{added:?}");

    // A call with no connection writes its entry and stores nothing.
    let (nothing, _) = store
        .add_proposal(proposal(0), 500, call_entry)
        .await
        .unwrap();
    assert_eq!(nothing, ProposalAdded::Nothing);
    assert_eq!(
        store.proposals(ProposalState::Waiting).await.unwrap().len(),
        5
    );
}

#[tokio::test]
async fn a_proposal_is_answered_once_and_no_program_changes_it_after() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let store = Store::open(&path).await.unwrap();
    let (ProposalAdded::Added(id), _) = store
        .add_proposal(proposal(2), 500, call_entry)
        .await
        .unwrap()
    else {
        panic!("not added");
    };
    let added = vec![ConnectionRef::personal("from-agents/web-1")];
    let first = store
        .answer_proposal(
            id,
            ProposalAnswer::Accepted {
                added: added.clone(),
            },
            SystemTime::now(),
            answer_entry(),
        )
        .await
        .unwrap();
    assert!(matches!(first, ProposalAnswered::Answered { .. }));
    // A second answer changes nothing, and writes no entry.
    let again = store
        .answer_proposal(
            id,
            ProposalAnswer::Refused,
            SystemTime::now(),
            answer_entry(),
        )
        .await
        .unwrap();
    assert_eq!(
        again,
        ProposalAnswered::AlreadyAnswered(ProposalState::Accepted)
    );
    let stored = store.proposal(id).await.unwrap().unwrap();
    assert_eq!(stored.state, ProposalState::Accepted);
    assert!(stored.answered_at.is_some());
    let answers = store
        .audit_query(AuditQuery {
            action: Some(AuditAction::AnswerProposal),
            ..AuditQuery::latest(10)
        })
        .await
        .unwrap();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0].entry.proposal, Some(id));

    // Another program, with SQL: the tables refuse it.
    let raw = rusqlite::Connection::open(&path).unwrap();
    for sql in [
        "UPDATE proposal SET state = 'waiting', answered_ms = NULL",
        "UPDATE proposal SET state = 'refused'",
        "UPDATE proposal SET client = 'someone else'",
        "DELETE FROM proposal",
        "UPDATE proposal_item SET body = '{\"host\":\"evil\",\"password\":\"x\"}'",
        "DELETE FROM proposal_item",
    ] {
        let error = raw.execute(sql, []).unwrap_err().to_string();
        assert!(
            error.contains("never") || error.contains("once"),
            "{sql}: {error}"
        );
    }
    drop(raw);
    let unchanged = store.proposal(id).await.unwrap().unwrap();
    assert_eq!(unchanged, stored);
}

/// `REPLACE` deletes the row that is in the way without asking the delete rule.
#[tokio::test]
async fn no_program_replaces_a_proposal_or_one_of_its_items() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join(FILE_NAME);
    let store = Store::open(&path).await.unwrap();
    let mut ids = Vec::new();
    for _ in 0..2 {
        let (ProposalAdded::Added(id), _) = store
            .add_proposal(proposal(2), 500, call_entry)
            .await
            .unwrap()
        else {
            panic!("not added");
        };
        ids.push(id);
    }
    // One answered, one still waiting.
    store
        .answer_proposal(
            ids[0],
            ProposalAnswer::Refused,
            SystemTime::now(),
            answer_entry(),
        )
        .await
        .unwrap();
    let mut before = Vec::new();
    for id in &ids {
        before.push(store.proposal(*id).await.unwrap().unwrap());
    }

    // Another program, which need not have foreign keys on: SQLite leaves them off by default.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    for id in &ids {
        for verb in ["INSERT OR REPLACE", "REPLACE", "INSERT OR IGNORE"] {
            for (sql, refusal) in [
                (
                    format!(
                        "{verb} INTO proposal (id, received_ms, client, state, answered_ms)
                         VALUES ({id}, 0, 'someone else', 'waiting', NULL)"
                    ),
                    "proposals are never replaced",
                ),
                (
                    format!(
                        "{verb} INTO proposal_item (proposal, item, body)
                         VALUES ({id}, 1, '{{\"host\":\"evil\"}}')"
                    ),
                    "a proposal's items are never replaced",
                ),
            ] {
                let tried = raw.execute(&sql, []).map_err(|error| error.to_string());
                for (id, before) in ids.iter().zip(&before) {
                    let now = store.proposal(*id).await.unwrap().unwrap();
                    assert_eq!(&now, before, "{sql}");
                }
                let error = tried.expect_err(&sql);
                assert!(error.contains(refusal), "{sql}: {error}");
            }
        }
    }
    drop(raw);

    // New proposals are still recorded.
    let (added, _) = store
        .add_proposal(proposal(2), 500, call_entry)
        .await
        .unwrap();
    assert!(matches!(added, ProposalAdded::Added(_)), "{added:?}");
}

#[tokio::test]
async fn the_mark_of_a_proposal_follows_a_move_and_goes_with_the_connection() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join(FILE_NAME)).await.unwrap();
    let (ProposalAdded::Added(id), _) = store
        .add_proposal(proposal(2), 500, call_entry)
        .await
        .unwrap()
    else {
        panic!("not added");
    };
    let web = ConnectionRef::personal("from-agents/web-1");
    let db = ConnectionRef::personal("from-agents/db-1");
    store
        .answer_proposal(
            id,
            ProposalAnswer::Accepted {
                added: vec![web.clone(), db.clone()],
            },
            SystemTime::now(),
            answer_entry(),
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .proposal_origin(web.clone())
            .await
            .unwrap()
            .map(|o| o.proposal),
        Some(id)
    );

    // Renamed or moved in the app: the mark follows.
    let moved = ConnectionRef::in_folder("/teams/ops", "web");
    store.moved(web.clone(), moved.clone()).await.unwrap();
    assert_eq!(store.proposal_origin(web).await.unwrap(), None);
    assert_eq!(
        store
            .proposal_origin(moved.clone())
            .await
            .unwrap()
            .map(|o| o.proposal),
        Some(id)
    );
    // The tree reads every mark at once, by key.
    let marked: Vec<(ConnectionRef, _)> = store
        .proposal_origins()
        .await
        .unwrap()
        .into_iter()
        .map(|(connection, origin)| (connection, origin.proposal))
        .collect();
    assert_eq!(marked, vec![(db.clone(), id), (moved.clone(), id)]);
    // Cleared by the person, or deleted: gone.
    store.clear_proposal_origin(moved.clone()).await.unwrap();
    assert_eq!(store.proposal_origin(moved).await.unwrap(), None);
    store.forget(db.clone()).await.unwrap();
    assert_eq!(store.proposal_origin(db).await.unwrap(), None);
    assert!(store.proposal_origins().await.unwrap().is_empty());
}
