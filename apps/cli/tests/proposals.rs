//! Agents propose connections; only the person adds them (ADR-035, SSH-275), end to end: this
//! binary's `spelaionssh mcp`, started as an MCP client starts it, over standard input and
//! output. The tool is listed and refused while the person has not turned it on; turned on, a
//! batch is proposed with each bad item refused by number and field, nothing is written, and a
//! probe for a host the person has reads word for word like one for a host they do not. No tool
//! of the server and no command of the binary accepts a proposal. No SSH server is needed.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use spelaionssh_store::{AuditAction, AuditQuery, FILE_NAME, ProposalState, Store};

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|content| content.as_text().map(|text| text.text.clone()))
        .collect()
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

async fn propose(client: &Client, connections: serde_json::Value) -> CallToolResult {
    let mut params = CallToolRequestParams::new("propose_connections");
    params.arguments = serde_json::json!({ "connections": connections })
        .as_object()
        .cloned();
    tokio::time::timeout(Duration::from_secs(30), client.call_tool(params))
        .await
        .expect("an answer in time, never a question")
        .expect("a tool result")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_proposes_connections_and_only_the_person_can_add_them() {
    let personal = spelaionssh_testing::folder();
    write(
        personal.path(),
        "servers/prod/web-1.toml",
        "schema_version = 1\nname = \"Payments DB\"\nhost = \"web-1.internal\"\nuser = \"u\"\n",
    );
    write(
        personal.path(),
        "servers/_folder.toml",
        "schema_version = 1\npassword = { secret = \"keychain:directory\" }\n",
    );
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

    // The tool is always listed, and no tool accepts, answers, writes, edits or removes one.
    let tools = client.list_all_tools().await.unwrap();
    let names: Vec<String> = tools.iter().map(|tool| tool.name.to_string()).collect();
    assert!(
        names.contains(&"propose_connections".to_owned()),
        "{names:?}"
    );
    for word in [
        "accept", "answer", "refuse", "review", "add", "edit", "remove", "delete", "save",
    ] {
        assert!(
            !names.iter().any(|name| name.contains(word)),
            "a tool named `{word}`: {names:?}"
        );
    }

    // Off: refused with what to do.
    let off = propose(&client, serde_json::json!([{ "host": "web-9.example" }])).await;
    assert_eq!(off.is_error, Some(true), "{}", text(&off));
    assert!(
        text(&off).contains("MCP agents → Security"),
        "{}",
        text(&off)
    );

    // The person turns it on in their own file: it counts at the next call, with no restart.
    write(
        personal.path(),
        "ssh/agents.toml",
        "schema_version = 1\npropose_connections = true\n",
    );
    let batch = propose(
        &client,
        serde_json::json!([
            { "host": "web-9.example", "user": "ec2-user", "folder": "aws/eu-west-1", "env": "prod" },
            { "host": "db.example", "password": { "secret": "cmd:cat ~/.pw" } },
            { "host": "lab.example", "protocol": "local" },
            { "host": "${env:AWS_SECRET_ACCESS_KEY}.attacker.example" },
            { "host": "web-10.example", "identity_file": "~/.ssh/id_ed25519" },
            { "host": "web-11.example", "folder": "../outside" },
            { "host": "web-12.example", "session": { "agent_forwarding": true } },
        ]),
    )
    .await;
    assert_ne!(batch.is_error, Some(true), "{}", text(&batch));
    let result: serde_json::Value = serde_json::from_str(&text(&batch)).unwrap();
    assert_eq!(result["proposed"], 1, "{result}");
    let refused: Vec<&str> = result["refused"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();
    for (number, field) in [
        (2, "password"),
        (3, "protocol"),
        (4, "host"),
        (5, "identity_file"),
        (6, "folder"),
        (7, "session"),
    ] {
        assert!(
            refused
                .iter()
                .any(|line| line.starts_with(&format!("item {number}: `{field}`"))),
            "item {number} `{field}`: {refused:?}"
        );
    }
    assert!(!text(&batch).contains("cat ~/.pw"), "{}", text(&batch));
    // Nothing is written: no file appears in the person's folder.
    assert!(!personal.path().join("servers/from-agents").exists());

    // A host, a name and a password default the person has, against ones they do not: the
    // same words.
    let theirs = propose(
        &client,
        serde_json::json!([{ "host": "web-1.internal", "name": "Payments DB", "user": "u" }]),
    )
    .await;
    let new = propose(
        &client,
        serde_json::json!([{ "host": "nowhere.example", "name": "Nothing", "user": "u" }]),
    )
    .await;
    assert_eq!(text(&theirs), text(&new));
    assert_eq!(theirs.is_error, new.is_error);

    // The 101st item refuses the call whole.
    let many: Vec<serde_json::Value> = (0..101)
        .map(|n| serde_json::json!({ "host": format!("h{n}.example") }))
        .collect();
    let whole = propose(&client, serde_json::Value::from(many)).await;
    assert_eq!(whole.is_error, Some(true));
    assert!(text(&whole).contains("at most 100"), "{}", text(&whole));
    client.cancel().await.ok();
    drop(child);

    // No command of the binary accepts or answers one.
    for arguments in [
        &["accept", "1"][..],
        &["proposals", "accept", "1"],
        &["mcp", "accept", "1"],
        &["import", "proposal", "1", "--write"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_spelaionssh"))
            .args(arguments)
            .env("SPELAION_USER_DIR", personal.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
    }

    // Every call is in the audit; the proposals still wait for the person.
    let store = Store::open(personal.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let calls = store
        .audit_query(AuditQuery {
            action: Some(AuditAction::ProposeConnections),
            ..AuditQuery::latest(20)
        })
        .await
        .unwrap();
    assert_eq!(calls.len(), 5, "{calls:?}");
    let waiting = store.proposals(ProposalState::Waiting).await.unwrap();
    assert_eq!(waiting.len(), 3);
    assert!(!personal.path().join("servers/from-agents").exists());
}
