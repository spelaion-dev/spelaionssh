//! A real MCP client against the server (SSH-61): it lists, runs a command through two hops,
//! hits each limit and gets a clear result every time; a refusal is a tool result marked as an
//! error, never a protocol error. Against testing/docker's servers: without their variables
//! each test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use spelaionssh_config::AGENTS_FILE;
use spelaionssh_core::agents::CommandLimits;
use spelaionssh_mcp::{DATA_NOTE, McpServer};
use spelaionssh_store::{AuditOutcome, FILE_NAME, Store};
use spelaionssh_testing as env;

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A personal folder whose `target` is reached through two bastions, agents allowed to run
/// commands on it, and `hidden` beside it, which they may not see.
fn personal() -> Option<spelaionssh_testing::Folder> {
    let bastion = env::address(env::SSH_BASTION)?;
    let keys = env::keys()?;
    let dir = spelaionssh_testing::folder();
    let (host, port) = bastion.rsplit_once(':').unwrap();
    let key = keys.join("id_ed25519");
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    let (target, target_port) = env::inside::TARGET.rsplit_once(':').unwrap();
    let user = env::SSH_USER;
    let key = key.display();
    write(
        dir.path(),
        "tunnels/two.toml",
        &format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\nport = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n"
        ),
    );
    for id in ["target", "hidden"] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"{target}\"\nport = {target_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\ntunnel = \"two\"\n"
            ),
        );
    }
    write(
        dir.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"target\"\nrun_commands = true\n",
    );
    // The server checks host keys against the person's own file, as the app does.
    std::fs::copy(keys.join("known_hosts"), dir.path().join("known_hosts")).unwrap();
    Some(dir)
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

async fn connect(personal: &Path, limits: CommandLimits) -> Client {
    let server = McpServer::open(personal, limits).await.unwrap();
    let (server_io, client_io) = tokio::io::duplex(1 << 16);
    tokio::spawn(server.serve(tokio::io::split(server_io)));
    ().serve(tokio::io::split(client_io)).await.unwrap()
}

async fn call(client: &Client, tool: &str, arguments: serde_json::Value) -> CallToolResult {
    let mut params = CallToolRequestParams::new(tool.to_owned());
    params.arguments = arguments.as_object().cloned();
    tokio::time::timeout(Duration::from_secs(60), client.call_tool(params))
        .await
        .expect("an answer in time")
        .expect("a tool result, not a protocol error")
}

fn text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|content| content.as_text().map(|text| text.text.clone()))
        .collect()
}

/// ADR-031: an agent never gets a snippet, a team folder's or the person's. No tool's name,
/// description or input names one, so no tool lists, reads or sends one.
#[tokio::test(flavor = "multi_thread")]
async fn no_tool_reaches_a_snippet() {
    let dir = spelaionssh_testing::folder();
    let client = connect(dir.path(), CommandLimits::default()).await;
    let tools = client.list_all_tools().await.unwrap();
    assert!(!tools.is_empty());
    for tool in &tools {
        let described = serde_json::to_string(tool).unwrap().to_lowercase();
        assert!(!described.contains("snippet"), "{described}");
    }
    client.cancel().await.ok();
}

/// SSH-300: only the person, in the window, has an AI client's configuration written. No tool
/// speaks of it, and neither this server nor the command line has the call that does it.
#[tokio::test(flavor = "multi_thread")]
async fn no_tool_sets_up_an_ai_client() {
    let dir = spelaionssh_testing::folder();
    let client = connect(dir.path(), CommandLimits::default()).await;
    for tool in client.list_all_tools().await.unwrap() {
        let described = serde_json::to_string(&tool).unwrap().to_lowercase();
        for word in ["mcpservers", "mcp_servers", "ai client", "claude", "codex"] {
            assert!(!described.contains(word), "{word}: {described}");
        }
    }
    client.cancel().await.ok();

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut folders = vec![
        root.join("crates/spelaionssh-mcp/src"),
        root.join("apps/cli/src"),
    ];
    let mut read = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let code = std::fs::read_to_string(&path).unwrap();
                for name in ["set_up_client", "client_change", "ClientHomes"] {
                    assert!(!code.contains(name), "{} has {name}", path.display());
                }
                read += 1;
            }
        }
    }
    assert!(read > 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_lists_and_runs_a_command_through_two_hops() {
    let Some(dir) = personal() else {
        return;
    };
    let client = connect(dir.path(), CommandLimits::default()).await;
    let tools = client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert!(
        names.contains(&"list_connections") && names.contains(&"run_command"),
        "{names:?}"
    );

    let listed = call(&client, "list_connections", serde_json::json!({})).await;
    let rows: serde_json::Value = serde_json::from_str(&text(&listed)).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1, "{rows}");
    assert_eq!(rows[0]["connection"], "target");
    assert_eq!(rows[0]["can"], serde_json::json!(["run_commands"]));

    let ran = call(
        &client,
        "run_command",
        serde_json::json!({ "connection": "target", "command": "echo hello-$((6*7)); echo oops >&2; exit 5" }),
    )
    .await;
    assert_ne!(ran.is_error, Some(true), "{}", text(&ran));
    let output: serde_json::Value = serde_json::from_str(&text(&ran)).unwrap();
    assert_eq!(output["note"], DATA_NOTE);
    assert_eq!(output["stdout"], "hello-42\n");
    assert_eq!(output["stderr"], "oops\n");
    assert_eq!(output["exit_status"], 5);
    assert_eq!(output["truncated"], false);
    client.cancel().await.ok();

    // Every call is in the person's audit, with the client's name.
    let store = Store::open(dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let audit = store.audit(10).await.unwrap();
    assert_eq!(audit.len(), 2);
    assert!(
        audit
            .iter()
            .all(|record| record.entry.outcome == AuditOutcome::Done)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_limit_and_each_refusal_is_a_clear_result() {
    let Some(dir) = personal() else {
        return;
    };
    let client = connect(
        dir.path(),
        CommandLimits {
            output_bytes: 100,
            timeout: Duration::from_secs(1),
        },
    )
    .await;
    let long = call(
        &client,
        "run_command",
        serde_json::json!({ "connection": "target", "command": "head -c 5000 /dev/zero | tr '\\0' 'y'" }),
    )
    .await;
    let output: serde_json::Value = serde_json::from_str(&text(&long)).unwrap();
    assert_eq!(output["truncated"], true);
    assert_eq!(output["stdout"].as_str().unwrap().len(), 100);

    let slow = call(
        &client,
        "run_command",
        serde_json::json!({ "connection": "target", "command": "sleep 30" }),
    )
    .await;
    let output: serde_json::Value = serde_json::from_str(&text(&slow)).unwrap();
    assert_eq!(output["timed_out"], true);

    // A connection agents may not use, and one that does not exist: refused alike, as a tool
    // result marked as an error that says what to do.
    for connection in ["hidden", "nowhere"] {
        let refused = call(
            &client,
            "run_command",
            serde_json::json!({ "connection": connection, "command": "id" }),
        )
        .await;
        assert_eq!(refused.is_error, Some(true));
        let said = text(&refused);
        assert!(
            said.starts_with("Refused: there is no connection"),
            "{said}"
        );
        assert!(said.contains("SpelaionSSH"), "{said}");
    }
    client.cancel().await.ok();
    let store = Store::open(dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let audit = store.audit(10).await.unwrap();
    assert_eq!(audit.len(), 4);
    assert_eq!(audit[0].entry.outcome, AuditOutcome::Refused);
}
