//! A real MCP client and agents' shells of their own (ADR-028, SSH-216): through two hops, a
//! shell is opened, typed into, read and closed; what is not allowed is refused as a tool
//! result, and every call is in the audit. Against testing/docker's servers: without their
//! variables each test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use spelaionssh_config::AGENTS_FILE;
use spelaionssh_core::agents::CommandLimits;
use spelaionssh_core::agents_work::AgentsWork;
use spelaionssh_mcp::{McpServer, SCREEN_NOTE};
use spelaionssh_store::{AuditAction, AuditOutcome, FILE_NAME, Store};
use spelaionssh_testing as env;

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A personal folder whose `target` is reached through two bastions, agents given shells on it
/// and nothing else, its containers given commands; `hidden` beside it, which they may not see.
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
        "schema_version = 1\n\n[[access]]\nserver = \"target\"\ninteractive_shells = true\n\n\
         [[access]]\nserver = \"target\"\ncontainers = true\nrun_commands = true\n",
    );
    std::fs::copy(keys.join("known_hosts"), dir.path().join("known_hosts")).unwrap();
    Some(dir)
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

async fn connect(personal: &Path) -> Client {
    let server = McpServer::open(personal, CommandLimits::default())
        .await
        .unwrap();
    served(server).await
}

async fn served(server: McpServer) -> Client {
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

fn json(result: &CallToolResult) -> serde_json::Value {
    assert_ne!(result.is_error, Some(true), "{}", text(result));
    serde_json::from_str(&text(result)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_opens_types_into_reads_and_closes_a_shell_of_its_own() {
    let Some(dir) = personal() else {
        return;
    };
    let client = connect(dir.path()).await;
    let tools = client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    for tool in ["open_shell", "send_input", "read_screen", "close_shell"] {
        assert!(names.contains(&tool), "{tool} in {names:?}");
    }
    let read_screen = tools
        .iter()
        .find(|tool| tool.name == "read_screen")
        .unwrap();
    let described = read_screen.description.as_deref().unwrap_or_default();
    assert!(described.contains("40 lines"), "{described}");
    assert!(described.contains("run_command"), "{described}");

    // Listed with shells alone; never shells in its containers.
    let listed = json(&call(&client, "list_connections", serde_json::json!({})).await);
    assert_eq!(listed[0]["connection"], "target");
    assert_eq!(listed[0]["can"], serde_json::json!(["interactive_shells"]));
    assert_eq!(
        listed[0]["containers_can"],
        serde_json::json!(["run_commands"])
    );
    // A shell does not give commands, and another server gets no shell.
    let ran = call(
        &client,
        "run_command",
        serde_json::json!({ "connection": "target", "command": "true" }),
    )
    .await;
    assert_eq!(ran.is_error, Some(true), "{}", text(&ran));
    let hidden = call(
        &client,
        "open_shell",
        serde_json::json!({ "connection": "hidden" }),
    )
    .await;
    assert_eq!(hidden.is_error, Some(true));
    assert!(
        text(&hidden).contains("no connection hidden"),
        "{}",
        text(&hidden)
    );

    let opened = json(
        &call(
            &client,
            "open_shell",
            serde_json::json!({ "connection": "target" }),
        )
        .await,
    );
    let shell = opened["shell"].as_str().unwrap().to_owned();
    assert_eq!(
        (opened["columns"].clone(), opened["rows"].clone()),
        (120.into(), 40.into())
    );
    json(
        &call(
            &client,
            "read_screen",
            serde_json::json!({ "shell": shell, "wait_for_quiet": true }),
        )
        .await,
    );
    json(
        &call(
            &client,
            "send_input",
            serde_json::json!({ "shell": shell, "text": "echo hi-$((6*7))\n" }),
        )
        .await,
    );
    let screen = json(
        &call(
            &client,
            "read_screen",
            serde_json::json!({ "shell": shell, "wait_for_text": "hi-42", "timeout_seconds": 20 }),
        )
        .await,
    );
    assert_eq!(screen["note"], SCREEN_NOTE);
    assert_eq!(screen["waited"], "text_found");
    assert_eq!(screen["lines"].as_array().unwrap().len(), 40);
    assert_eq!(screen["alternate_screen"], false);
    assert!(screen["lines"].to_string().contains("hi-42"), "{screen}");

    // A raw escape, a control character and a key off the list are refused as results.
    for refused in [
        serde_json::json!({ "shell": shell, "text": "echo \u{1b}[2J" }),
        serde_json::json!({ "shell": shell, "text": "echo a\u{8}b" }),
        serde_json::json!({ "shell": shell, "keys": ["\u{1b}[A"] }),
        serde_json::json!({ "shell": shell, "keys": ["Alt+F4"] }),
    ] {
        let result = call(&client, "send_input", refused.clone()).await;
        assert_eq!(result.is_error, Some(true), "{refused}");
        assert!(
            text(&result).contains("nothing was sent"),
            "{}",
            text(&result)
        );
    }

    json(
        &call(
            &client,
            "close_shell",
            serde_json::json!({ "shell": shell }),
        )
        .await,
    );
    let after = call(
        &client,
        "read_screen",
        serde_json::json!({ "shell": shell }),
    )
    .await;
    assert_eq!(after.is_error, Some(true));
    assert!(text(&after).contains("has ended"), "{}", text(&after));
    client.cancel().await.ok();

    // Every call is in the person's audit, and no screen is.
    let store = Store::open(dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let audit = store.audit(100).await.unwrap();
    for action in [
        AuditAction::OpenShell,
        AuditAction::SendInput,
        AuditAction::ReadScreen,
        AuditAction::CloseShell,
    ] {
        assert!(
            audit.iter().any(|record| record.entry.action == action
                && record.entry.outcome == AuditOutcome::Done),
            "{action:?}"
        );
    }
    assert!(
        audit
            .iter()
            .all(|record| !record.entry.message.contains("hi-42"))
    );
    let refused = audit
        .iter()
        .filter(|record| {
            record.entry.action == AuditAction::SendInput
                && record.entry.outcome == AuditOutcome::Refused
        })
        .count();
    assert_eq!(refused, 4);
}

/// A shell may stay open for hours with no call: an update would cut it, so it is told to the app
/// for as long as it is open. While one is installed nothing more is typed into it, and it goes
/// on if in the end none was (SSH-428).
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_is_under_way_for_the_app_until_it_closes() {
    let Some(dir) = personal() else {
        return;
    };
    let server = McpServer::open(dir.path(), CommandLimits::default())
        .await
        .unwrap();
    server.tell_the_app();
    let client = served(server).await;
    let app = AgentsWork::new(dir.path());

    let opened = json(
        &call(
            &client,
            "open_shell",
            serde_json::json!({ "connection": "target" }),
        )
        .await,
    );
    let shell = opened["shell"].clone();
    assert!(app.under_way());

    let held = app.hold().await.unwrap();
    assert!(held.under_way());
    for (tool, arguments) in [
        ("open_shell", serde_json::json!({ "connection": "target" })),
        (
            "send_input",
            serde_json::json!({ "shell": shell, "text": "exit\n" }),
        ),
        ("read_screen", serde_json::json!({ "shell": shell })),
        ("close_shell", serde_json::json!({ "shell": shell })),
    ] {
        let refused = call(&client, tool, arguments).await;
        assert_eq!(refused.is_error, Some(true), "{tool}: {}", text(&refused));
        assert!(
            text(&refused).contains("is being installed"),
            "{tool}: {}",
            text(&refused)
        );
    }
    drop(held);

    json(
        &call(
            &client,
            "read_screen",
            serde_json::json!({ "shell": shell }),
        )
        .await,
    );
    assert!(app.under_way());
    json(
        &call(
            &client,
            "close_shell",
            serde_json::json!({ "shell": shell }),
        )
        .await,
    );
    let asked = std::time::Instant::now();
    while app.under_way() {
        assert!(asked.elapsed() < Duration::from_secs(30), "still under way");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
