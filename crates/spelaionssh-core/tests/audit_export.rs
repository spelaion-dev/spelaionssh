//! What the audit says of the calls of one run of the MCP server, and the file the person
//! exports from it (SSH-301): the session and duration of every kind of entry, and what an
//! agent wrote made harmless in a CSV and kept exactly in a JSON file.

use std::path::Path;
use std::time::{Duration, SystemTime};

use spelaionssh_core::agents::{AgentCall, AuditQuery, Audited, Capability, ConnectionRef};
use spelaionssh_core::audit_export::{AuditExportError, AuditFormat};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts};
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome, FILE_NAME, Store};

struct Fixture {
    personal: spelaionssh_testing::Folder,
    core: Core,
    store: Store,
}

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

impl Fixture {
    async fn new() -> Self {
        let personal = spelaionssh_testing::folder();
        std::fs::create_dir_all(personal.path().join("servers")).unwrap();
        std::fs::create_dir_all(personal.path().join("ssh")).unwrap();
        std::fs::write(
            personal.path().join("servers").join("lab.toml"),
            "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
        )
        .unwrap();
        std::fs::write(
            personal.path().join("ssh").join("agents.toml"),
            "schema_version = 1\n\n[[access]]\nserver = \"lab\"\nread_files = true\n",
        )
        .unwrap();
        let store = Store::open(personal.path().join("ssh").join(FILE_NAME))
            .await
            .unwrap();
        Self {
            core: core(personal.path()),
            personal,
            store,
        }
    }

    async fn export(&self, query: AuditQuery, format: AuditFormat, name: &str) -> (u64, String) {
        let file = self.personal.path().join(name);
        let count = self
            .core
            .export_agent_audit(query, format, &file)
            .await
            .unwrap();
        (count, std::fs::read_to_string(file).unwrap())
    }
}

#[derive(Debug)]
struct Nothing;

impl Audited for Nothing {
    fn audit_message(&self) -> String {
        "done".into()
    }
}

/// A call on `server` that takes `took` once it runs.
fn call(server: &str) -> AgentCall {
    AgentCall {
        client: "agent 1".into(),
        connection: ConnectionKey::personal(spelaionssh_config::ConnectionId::new(server)),
        capability: Capability::ReadFiles,
        action: AuditAction::ReadFile,
        request: "/etc/hostname".into(),
    }
}

/// An entry as another program of ours would have appended it.
fn entry(at_ms: u64, request: &str) -> AuditEntry {
    AuditEntry {
        at: SystemTime::UNIX_EPOCH + Duration::from_millis(at_ms),
        client: "agent 1".into(),
        session: Some("s-1".into()),
        duration: Some(Duration::from_millis(1_234)),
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

#[tokio::test]
async fn every_entry_of_a_run_has_its_session_and_how_long_the_call_took() {
    let fx = Fixture::new().await;
    let took = Duration::from_millis(80);
    fx.core.agent_visible(&fx.store, "agent 1").await.unwrap();
    fx.core
        .agent_call(&fx.store, call("lab"), |_| async move {
            tokio::time::sleep(took).await;
            Ok(Nothing)
        })
        .await
        .unwrap();
    fx.core
        .agent_call(&fx.store, call("lab"), |_| async move {
            Err::<Nothing, _>("it broke".to_owned())
        })
        .await
        .unwrap_err();
    fx.core
        .agent_call(&fx.store, call("other"), |_| async move { Ok(Nothing) })
        .await
        .unwrap_err();
    // Refused before it runs: arguments that cannot be read, and a tool that does not exist.
    fx.core
        .agent_invalid_arguments(
            &fx.store,
            "agent 1",
            AuditAction::RunCommand,
            "run_command",
            "arguments of the wrong type",
        )
        .await
        .unwrap();
    fx.core
        .agent_unknown_tool(&fx.store, "agent 1")
        .await
        .unwrap();
    // Refused whole: the person has not turned proposing on.
    fx.core
        .agent_propose_connections(&fx.store, "agent 1", &[])
        .await
        .unwrap_err();

    let page = fx.core.agent_audit(AuditQuery::latest(50)).await.unwrap();
    assert_eq!(page.total, 7);
    let session = page.records[0].entry.session.clone();
    assert!(session.as_ref().is_some_and(|id| !id.is_empty()));
    for record in &page.records {
        assert_eq!(record.entry.session, session, "{record:?}");
        assert!(record.entry.duration.is_some(), "{record:?}");
    }
    let slow = &page.records[5].entry;
    assert_eq!(slow.message, "done");
    assert!(slow.duration >= Some(took), "{slow:?}");

    // Another run of the server is another session.
    let again = core(fx.personal.path());
    again.agent_visible(&fx.store, "agent 1").await.unwrap();
    let sessions = fx.core.agent_audit_sessions(10).await.unwrap();
    let counts: Vec<_> = sessions
        .iter()
        .map(|session| (session.calls, session.refused, session.failed))
        .collect();
    assert_eq!(counts, [(1, 0, 0), (7, 4, 1)]);
    assert_eq!(Some(&sessions[1].session), session.as_ref());
}

#[tokio::test]
async fn a_csv_has_what_the_filters_keep_and_no_cell_a_spreadsheet_runs() {
    let fx = Fixture::new().await;
    for each in [
        entry(1_765_000_000_125, "uptime"),
        entry(
            1_765_000_001_000,
            "=HYPERLINK(\"http://x.invalid\",\"open\")",
        ),
        AuditEntry {
            client: "@agent".into(),
            ..entry(1_765_000_002_000, "echo a;=1+1")
        },
        // From before sessions and durations were kept, about no server.
        AuditEntry {
            session: None,
            duration: None,
            connection: None,
            action: AuditAction::UnknownTool,
            outcome: AuditOutcome::Refused,
            message: "a tool that does not exist".into(),
            ..entry(1_765_000_003_000, "")
        },
    ] {
        fx.store.append_audit(each).await.unwrap();
    }
    // Its page does not count: the file has everything the filters keep.
    let (count, csv) = fx
        .export(AuditQuery::latest(1), AuditFormat::Csv, "all.csv")
        .await;
    assert_eq!(count, 4);
    assert_eq!(
        csv,
        "time,session,client,folder,server,cluster,inside,tool,request,outcome,duration_ms,message\r\n\
         2025-12-06T05:46:43.000Z,,agent 1,,,,,unknown_tool,,refused,,a tool that does not exist\r\n\
         2025-12-06T05:46:42.000Z,s-1,\"'@agent\",,lab,,,run_command,\"echo a;'=1+1\",done,1234,exit 0\r\n\
         2025-12-06T05:46:41.000Z,s-1,agent 1,,lab,,,run_command,\"'=HYPERLINK(\"\"http://x.invalid\"\",\"\"open\"\")\",done,1234,exit 0\r\n\
         2025-12-06T05:46:40.125Z,s-1,agent 1,,lab,,,run_command,uptime,done,1234,exit 0\r\n"
    );
    let filtered = AuditQuery {
        search: Some("uptime".into()),
        ..AuditQuery::latest(1)
    };
    let (count, csv) = fx.export(filtered, AuditFormat::Csv, "one.csv").await;
    assert_eq!((count, csv.lines().count()), (1, 2), "{csv}");
}

#[tokio::test]
async fn a_json_file_keeps_every_text_exactly_and_says_none_as_null() {
    let fx = Fixture::new().await;
    let asked = "=1+1;\"\n\t…";
    fx.store
        .append_audit(entry(1_765_000_000_125, asked))
        .await
        .unwrap();
    fx.store
        .append_audit(AuditEntry {
            session: None,
            duration: None,
            connection: None,
            cluster: Some(ConnectionRef {
                folder: Some("/teams/ops".into()),
                id: "k8s".into(),
            }),
            inside: Some("pod/web".into()),
            ..entry(1_765_000_001_000, "")
        })
        .await
        .unwrap();
    let (count, json) = fx
        .export(AuditQuery::latest(1), AuditFormat::Json, "all.json")
        .await;
    assert_eq!(count, 2);
    let read: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        read,
        serde_json::json!([
            {
                "time": "2025-12-06T05:46:41.000Z", "session": null, "client": "agent 1",
                "folder": "/teams/ops", "server": null, "cluster": "k8s", "inside": "pod/web",
                "tool": "run_command", "request": "", "outcome": "done", "duration_ms": null,
                "message": "exit 0"
            },
            {
                "time": "2025-12-06T05:46:40.125Z", "session": "s-1", "client": "agent 1",
                "folder": null, "server": "lab", "cluster": null, "inside": null,
                "tool": "run_command", "request": asked, "outcome": "done",
                "duration_ms": 1234, "message": "exit 0"
            }
        ])
    );
    // Nothing kept is still a file that can be read.
    let nothing = AuditQuery {
        search: Some("no such text".into()),
        ..AuditQuery::latest(1)
    };
    let (count, json) = fx.export(nothing, AuditFormat::Json, "none.json").await;
    assert_eq!(
        (count, serde_json::from_str(&json).unwrap()),
        (0, serde_json::json!([]))
    );
}

#[tokio::test]
async fn an_audit_of_several_pages_is_exported_whole_and_once() {
    let fx = Fixture::new().await;
    for n in 0..2_001 {
        fx.store
            .append_audit(entry(n, &format!("call {n}")))
            .await
            .unwrap();
    }
    let (count, json) = fx
        .export(AuditQuery::latest(1), AuditFormat::Json, "all.json")
        .await;
    assert_eq!(count, 2_001);
    let read: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    let requests: Vec<&str> = read
        .iter()
        .map(|entry| entry["request"].as_str().unwrap())
        .collect();
    let expected: Vec<String> = (0..2_001).rev().map(|n| format!("call {n}")).collect();
    assert_eq!(requests, expected);
}

#[tokio::test]
async fn a_file_that_cannot_be_written_is_said_and_one_that_is_there_is_replaced_whole() {
    let fx = Fixture::new().await;
    fx.store
        .append_audit(entry(1_765_000_000_000, "uptime"))
        .await
        .unwrap();
    let missing = fx.personal.path().join("missing").join("audit.csv");
    let error = fx
        .core
        .export_agent_audit(AuditQuery::latest(1), AuditFormat::Csv, &missing)
        .await
        .unwrap_err();
    assert!(
        matches!(&error, AuditExportError::Io { file, .. } if *file == missing),
        "{error}"
    );
    std::fs::write(fx.personal.path().join("audit.csv"), "x".repeat(10_000)).unwrap();
    let (_, csv) = fx
        .export(AuditQuery::latest(1), AuditFormat::Csv, "audit.csv")
        .await;
    assert!(csv.starts_with("time,") && !csv.contains("xx"), "{csv}");
}
