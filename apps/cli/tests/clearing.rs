//! Only the person clears the agents' audit, in the app (ADR-038): this binary, as an agent's
//! MCP client starts it and as a command line, has no way to it.

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome, AuditRecord, FILE_NAME, Store};

/// A personal folder whose audit has one call.
async fn one_call(personal: &Path) -> Store {
    std::fs::create_dir_all(personal.join("ssh")).unwrap();
    let store = Store::open(personal.join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    store
        .append_audit(AuditEntry {
            at: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            client: "agent 1".into(),
            session: Some("s-1".into()),
            duration: Some(Duration::from_millis(5)),
            connection: None,
            cluster: None,
            inside: None,
            proposal: None,
            action: AuditAction::RunCommand,
            request: "rm -rf /srv/data".into(),
            outcome: AuditOutcome::Done,
            message: "exit 0".into(),
        })
        .await
        .unwrap();
    store
}

/// The call is where it was, and nothing says the audit was cleared.
fn still_there(records: &[AuditRecord], what: &str) {
    assert_eq!(
        records.last().map(|first| first.entry.request.as_str()),
        Some("rm -rf /srv/data"),
        "{what}: {records:?}"
    );
    assert!(
        records
            .iter()
            .all(|record| record.entry.action != AuditAction::ClearAudit),
        "{what}: {records:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_tool_of_the_mcp_server_clears_the_audit() {
    let personal = spelaionssh_testing::folder();
    let store = one_call(personal.path()).await;
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_spelaionssh"))
        .arg("mcp")
        .env("SPELAION_USER_DIR", personal.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let io = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
    let client = ().serve(io).await.unwrap();

    // By name, by what each says of itself, and by the arguments each takes.
    let tools = client.list_all_tools().await.unwrap();
    assert!(tools.len() > 10, "{tools:?}");
    for tool in &tools {
        for word in ["clear", "audit", "purge", "erase", "wipe"] {
            assert!(!tool.name.contains(word), "a tool named {}", tool.name);
            let arguments = tool.input_schema.get("properties");
            let named = arguments
                .and_then(|properties| properties.as_object())
                .is_some_and(|properties| properties.keys().any(|key| key.contains(word)));
            assert!(!named, "{} takes `{word}`: {arguments:?}", tool.name);
        }
    }
    // One that is not listed is not there either: refused, and recorded.
    let hidden = [
        "clear_audit",
        "clear_agent_audit",
        "agent_audit_clearable",
        "clear_log",
    ];
    for name in hidden {
        let answer = tokio::time::timeout(
            Duration::from_secs(30),
            client.call_tool(CallToolRequestParams::new(name)),
        )
        .await
        .expect("an answer in time");
        assert!(answer.is_err(), "{name}: {answer:?}");
        still_there(&store.audit(100).await.unwrap(), name);
    }
    assert_eq!(store.audit(100).await.unwrap().len(), 1 + hidden.len());
}

#[tokio::test]
async fn no_command_of_the_command_line_clears_the_audit() {
    let personal = spelaionssh_testing::folder();
    let store = one_call(personal.path()).await;
    let run = |arguments: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_spelaionssh"))
            .args(arguments)
            .env("SPELAION_USER_DIR", personal.path())
            .current_dir(personal.path())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let help = run(&["--help"]);
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("spelaionssh mcp"), "{help}");
    assert!(!help.to_lowercase().contains("clear"), "{help}");
    for arguments in [
        &["clear"][..],
        &["clear-audit"],
        &["clear_audit"],
        &["audit", "clear"],
        &["audit"],
        &["mcp", "clear"],
        &["mcp", "--clear-audit"],
        &["check", "--clear-audit"],
        &["import", "--clear-audit"],
    ] {
        let output = run(arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}: {output:?}");
        let records = store.audit(100).await.unwrap();
        assert_eq!(records.len(), 1, "{arguments:?}");
        still_there(&records, &format!("{arguments:?}"));
    }
}

/// Neither crate names the functions that clear: what calls them is the app alone.
#[test]
fn neither_the_mcp_server_nor_the_command_line_calls_the_clearing() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut folders = vec![
        here.join("src"),
        here.join("../../crates/spelaionssh-mcp/src"),
    ];
    let mut read = 0;
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).unwrap() {
            let file = file.unwrap().path();
            if file.is_dir() {
                folders.push(file);
                continue;
            }
            let source = std::fs::read_to_string(&file).unwrap();
            for name in ["clear_agent_audit", "clear_audit", "audit_clearable"] {
                assert!(!source.contains(name), "{} has {name}", file.display());
            }
            read += 1;
        }
    }
    assert!(read >= 3, "only {read} files read");
}
