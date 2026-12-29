//! What agents have under way, told between processes (SSH-428): this test looks as the app does,
//! and the app's own program, started with `mcp` as an MCP client starts it, is the other one. No
//! SSH server is needed: the server is a port that takes a connection and says nothing, so a
//! command on it stays under way.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use spelaionssh_core::agents_work::AgentsWork;
use spelaionssh_store::{AuditAction, AuditOutcome, FILE_NAME, Store};
use tokio::net::{TcpListener, TcpStream};

const SOON: Duration = Duration::from_secs(30);

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

/// The app's program as an agents' server over `personal`, and a client of it.
async fn started(personal: &Path) -> (tokio::process::Child, Client) {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_spelaionssh-desktop"));
    command
        .arg("mcp")
        .env("SPELAION_USER_DIR", personal)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    // CREATE_NO_WINDOW: a console of its own would be on the person's screen.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let mut child = command.spawn().unwrap();
    let io = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
    let client = tokio::time::timeout(SOON, ().serve(io))
        .await
        .expect("the server starts")
        .unwrap();
    (child, client)
}

async fn call(
    client: &rmcp::service::Peer<rmcp::RoleClient>,
    tool: &'static str,
    arguments: serde_json::Value,
) -> Result<CallToolResult, rmcp::ServiceError> {
    let mut params = CallToolRequestParams::new(tool);
    params.arguments = arguments.as_object().cloned();
    client.call_tool(params).await
}

fn text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|content| content.as_text().map(|text| text.text.clone()))
        .collect()
}

async fn knock(listener: &TcpListener) -> TcpStream {
    tokio::time::timeout(SOON, listener.accept())
        .await
        .expect("the command reaches the server")
        .unwrap()
        .0
}

async fn until_nothing_is_under_way(work: &AgentsWork) {
    let asked = std::time::Instant::now();
    while work.under_way() {
        assert!(asked.elapsed() < SOON, "still under way");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_sees_what_an_agent_runs_and_lets_nothing_start_while_it_updates() {
    let personal = spelaionssh_testing::folder();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    write(
        personal.path(),
        "servers/silent.toml",
        &format!(
            "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\nconnect_timeout = 120\n",
            personal.path().join("no_such_key").display()
        ),
    );
    write(
        personal.path(),
        "ssh/agents.toml",
        "schema_version = 1\npropose_connections = true\n\n[[access]]\nserver = \"silent\"\n\
         run_commands = true\nread_files = true\n",
    );
    let app = AgentsWork::new(personal.path());
    let (mut child, client) = started(personal.path()).await;

    // A server with nothing to do is not in the way.
    let listed = call(&client, "list_connections", serde_json::json!({})).await;
    assert_ne!(listed.unwrap().is_error, Some(true));
    until_nothing_is_under_way(&app).await;

    let running = tokio::spawn({
        let client = client.peer().clone();
        async move {
            let arguments = serde_json::json!({ "connection": "silent", "command": "sleep 60" });
            call(&client, "run_command", arguments).await
        }
    });
    let _silent = knock(&listener).await;
    assert!(app.under_way());

    // The last look of an update: the command goes on, and nothing else starts.
    let held = app.hold().await.unwrap();
    assert!(held.under_way());
    let refused = [
        ("list_connections", serde_json::json!({})),
        (
            "run_command",
            serde_json::json!({ "connection": "silent", "command": "id" }),
        ),
        (
            "read_file",
            serde_json::json!({ "connection": "silent", "path": "/etc/hostname" }),
        ),
        (
            "propose_connections",
            serde_json::json!({ "connections": [{ "host": "web-9.example" }] }),
        ),
    ];
    for (tool, arguments) in refused.clone() {
        let result = tokio::time::timeout(SOON, call(&client, tool, arguments))
            .await
            .expect("an answer at once")
            .unwrap();
        assert_eq!(result.is_error, Some(true), "{tool}: {}", text(&result));
        let said = text(&result);
        assert!(
            said.contains("an update of SpelaionSSH is being installed"),
            "{tool}: {said}"
        );
    }
    assert!(!running.is_finished());
    let store = Store::open(personal.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let entries = store.audit(50).await.unwrap();
    for action in [
        AuditAction::ListConnections,
        AuditAction::RunCommand,
        AuditAction::ReadFile,
        AuditAction::ProposeConnections,
    ] {
        assert!(
            entries.iter().any(|record| record.entry.action == action
                && record.entry.outcome == AuditOutcome::Refused
                && record.entry.message.contains("an update")),
            "{action:?}: {entries:?}"
        );
    }

    // The update was not installed after all: agents work again.
    drop(held);
    let listed = call(&client, "list_connections", serde_json::json!({})).await;
    assert_ne!(listed.unwrap().is_error, Some(true));
    assert!(app.under_way());

    // Closed as an installer does, it leaves nothing under way behind.
    child.kill().await.unwrap();
    until_nothing_is_under_way(&app).await;
}
