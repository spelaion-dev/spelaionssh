//! The person clears the agents' audit from the app (SSH-317, ADR-038): the record the core
//! leaves, and what the page's calls, total, sessions and exports say afterwards.

use std::path::Path;
use std::time::{Duration, SystemTime};

use spelaionssh_core::agents::{AuditCleared, AuditQuery, ConnectionRef};
use spelaionssh_core::audit_export::AuditFormat;
use spelaionssh_core::proposals::PERSON;
use spelaionssh_core::{Config, Core, KnownHosts};
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome, FILE_NAME, Store};

/// 2026-12-22T09:30:00Z.
const MORNING: u64 = 1_797_931_800_000;

fn core(personal: &Path) -> Core {
    Core::new(
        Config::load(personal, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: personal.join("known_hosts"),
        },
    )
}

fn at(minutes: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_millis(MORNING + minutes * 60_000)
}

/// A call as `spelaionssh mcp` appends it.
fn call(session: &str, minutes: u64) -> AuditEntry {
    AuditEntry {
        at: at(minutes),
        client: "agent 1".into(),
        session: Some(session.into()),
        duration: Some(Duration::from_millis(40)),
        connection: Some(ConnectionRef::personal("lab")),
        cluster: None,
        inside: None,
        proposal: None,
        action: AuditAction::RunCommand,
        request: format!("echo {session}"),
        outcome: AuditOutcome::Done,
        message: "exit 0".into(),
    }
}

/// The core over a personal folder whose audit has two calls, and the store another program of
/// ours has open.
async fn two_calls(personal: &Path) -> (Core, Store) {
    std::fs::create_dir_all(personal.join("ssh")).unwrap();
    let store = Store::open(personal.join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    for minutes in [0, 5] {
        store.append_audit(call("s-1", minutes)).await.unwrap();
    }
    (core(personal), store)
}

#[tokio::test]
async fn the_record_says_the_person_cleared_it_how_many_went_and_from_when_to_when() {
    let personal = spelaionssh_testing::folder();
    let (core, _store) = two_calls(personal.path()).await;
    let clearable = core.agent_audit_clearable().await.unwrap().unwrap();
    let whole = AuditCleared {
        count: 2,
        oldest: at(0),
        newest: at(5),
    };
    assert_eq!((clearable.what, clearable.up_to), (whole, 2));

    let before = SystemTime::now() - Duration::from_millis(1);
    let cleared = core.clear_agent_audit(clearable.up_to).await.unwrap();
    assert_eq!(cleared, Some(whole));
    let page = core.agent_audit(AuditQuery::latest(10)).await.unwrap();
    assert_eq!((page.records.len(), page.total), (1, 1));
    let record = &page.records[0];
    assert_eq!(record.cleared, Some(whole));
    let entry = &record.entry;
    assert!(entry.at >= before, "{entry:?}");
    assert_eq!(
        *entry,
        AuditEntry {
            at: entry.at,
            client: PERSON.into(),
            session: None,
            duration: None,
            connection: None,
            cluster: None,
            inside: None,
            proposal: None,
            action: AuditAction::ClearAudit,
            request: String::new(),
            outcome: AuditOutcome::Done,
            message: "2 calls deleted, from 2026-12-22T09:30:00.000Z to 2026-12-22T09:35:00.000Z"
                .into(),
        }
    );
    // Nothing is left to clear, and asking again leaves no second record.
    assert_eq!(core.agent_audit_clearable().await.unwrap(), None);
    assert_eq!(core.clear_agent_audit(2).await.unwrap(), None);
    let page = core.agent_audit(AuditQuery::latest(10)).await.unwrap();
    assert_eq!(page.total, 1);
}

#[tokio::test]
async fn one_call_is_said_as_one() {
    let personal = spelaionssh_testing::folder();
    let (core, _store) = two_calls(personal.path()).await;
    core.clear_agent_audit(1).await.unwrap().unwrap();
    let page = core.agent_audit(AuditQuery::latest(1)).await.unwrap();
    assert_eq!(
        page.records[0].entry.message,
        "1 call deleted, of 2026-12-22T09:30:00.000Z"
    );
}

#[tokio::test]
async fn after_a_clearing_sessions_and_exports_have_only_what_stays() {
    let personal = spelaionssh_testing::folder();
    let (core, store) = two_calls(personal.path()).await;
    let counted = core.agent_audit_clearable().await.unwrap().unwrap();
    // Two calls come while the dialog is open: one of the session that goes, one of another.
    store.append_audit(call("s-1", 6)).await.unwrap();
    store.append_audit(call("s-2", 7)).await.unwrap();
    core.clear_agent_audit(counted.up_to).await.unwrap();

    let sessions: Vec<(String, u64, SystemTime)> = core
        .agent_audit_sessions(10)
        .await
        .unwrap()
        .into_iter()
        .map(|session| (session.session, session.calls, session.last_call))
        .collect();
    assert_eq!(
        sessions,
        [("s-2".into(), 1, at(7)), ("s-1".into(), 1, at(6))]
    );
    // The clearing is of no session: opening one does not show it.
    let of_session = AuditQuery {
        session: Some("s-1".into()),
        ..AuditQuery::latest(10)
    };
    assert_eq!(core.agent_audit(of_session).await.unwrap().total, 1);
    // The page's header looks for the last call, and the clearing is none.
    let last = core
        .agent_audit(AuditQuery {
            calls_only: true,
            ..AuditQuery::latest(1)
        })
        .await
        .unwrap();
    assert_eq!(last.records[0].entry.request, "echo s-2");
    assert_eq!(last.total, 2);

    let file = personal.path().join("audit.csv");
    let count = core
        .export_agent_audit(AuditQuery::latest(1), AuditFormat::Csv, &file)
        .await
        .unwrap();
    assert_eq!(count, 3);
    let csv = std::fs::read_to_string(&file).unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 4, "{csv}");
    let when = lines[1].split(',').next().unwrap();
    assert_eq!(
        lines[1],
        format!(
            "{when},,\"{PERSON}\",,,,,clear_audit,,done,,\"2 calls deleted, from \
             2026-12-22T09:30:00.000Z to 2026-12-22T09:35:00.000Z\""
        )
    );
    assert!(!csv.contains("2026-12-22T09:30:00.000Z,s-1"), "{csv}");
}
