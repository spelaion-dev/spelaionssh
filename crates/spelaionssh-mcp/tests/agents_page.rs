//! What the agents page does, end to end (SSH-64): a server turned on through the core, as the
//! page turns it on, is listed by the MCP server at its next call, with no restart; and the
//! calls an agent makes on it appear in the audit the page reads, filtered by that server. No
//! SSH server is needed: the calls tried are listings, a command on a host that does not
//! exist, and a refusal.

use std::path::Path;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use spelaionssh_config::{AgentChange, AgentSwitch, AgentTarget, ConnectionId};
use spelaionssh_core::agents::{
    AuditAction, AuditOutcome, AuditQuery, CommandLimits, ConnectionRef, GuardedConfirmation,
};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts};
use spelaionssh_mcp::McpServer;

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

async fn call(client: &Client, tool: &str, arguments: serde_json::Value) -> CallToolResult {
    let mut params = CallToolRequestParams::new(tool.to_owned());
    params.arguments = arguments.as_object().cloned();
    tokio::time::timeout(Duration::from_secs(30), client.call_tool(params))
        .await
        .expect("in time")
        .expect("a tool result")
}

fn text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|content| content.as_text().map(|text| text.text.clone()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_turned_on_in_the_page_is_listed_and_its_calls_are_in_the_audit() {
    let personal = spelaionssh_testing::folder();
    for id in ["lab", "other"] {
        write(
            personal.path(),
            &format!("servers/{id}.toml"),
            "schema_version = 1\nhost = \"lab.invalid\"\nuser = \"u\"\n",
        );
    }
    let server = McpServer::open(personal.path(), CommandLimits::default())
        .await
        .unwrap();
    let (server_io, client_io) = tokio::io::duplex(1 << 16);
    tokio::spawn(server.serve(tokio::io::split(server_io)));
    let client = ().serve(tokio::io::split(client_io)).await.unwrap();

    // Nothing is turned on yet: the agent sees nothing.
    let listed = text(&call(&client, "list_connections", serde_json::json!({})).await);
    assert!(!listed.contains("\"lab\""), "{listed}");

    // The page turns running commands on, through the app's own core.
    let app = Core::new(
        Config::load(personal.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: personal.path().join("known_hosts"),
        },
    );
    let lab = ConnectionKey::personal(ConnectionId::new("lab"));
    let run = AgentChange {
        switch: AgentSwitch::RunCommands,
        on: true,
    };
    app.change_agent_access(
        &AgentTarget::Server(lab),
        run,
        GuardedConfirmation::NotGiven,
    )
    .unwrap();

    // The MCP server lists it at its next call, with no restart; the other stays invisible.
    let listed = text(&call(&client, "list_connections", serde_json::json!({})).await);
    assert!(listed.contains("\"lab\""), "{listed}");
    assert!(!listed.contains("\"other\""), "{listed}");

    // A command on it: its host does not exist, so it fails, and is recorded. One on the
    // server left off is refused, and recorded under that server.
    let failed = call(
        &client,
        "run_command",
        serde_json::json!({ "connection": "lab", "command": "uptime" }),
    )
    .await;
    assert_eq!(failed.is_error, Some(true), "{}", text(&failed));
    let refused = call(
        &client,
        "run_command",
        serde_json::json!({ "connection": "other", "command": "uptime" }),
    )
    .await;
    assert_eq!(refused.is_error, Some(true), "{}", text(&refused));
    client.cancel().await.ok();

    // The page's audit view, filtered by the server, shows that call.
    let calls = app
        .agent_audit(AuditQuery {
            connection: Some(ConnectionRef::personal("lab")),
            ..AuditQuery::latest(50)
        })
        .await
        .unwrap();
    assert_eq!((calls.records.len(), calls.total), (1, 1), "{calls:?}");
    assert_eq!(calls.records[0].entry.action, AuditAction::RunCommand);
    assert_eq!(calls.records[0].entry.outcome, AuditOutcome::Failed);
    assert_eq!(calls.records[0].entry.request, "uptime");
    let other = app
        .agent_audit(AuditQuery {
            connection: Some(ConnectionRef::personal("other")),
            outcome: Some(AuditOutcome::Refused),
            ..AuditQuery::latest(50)
        })
        .await
        .unwrap();
    assert_eq!(other.total, 1, "{other:?}");
    // And the listings, which name no server, are there unfiltered.
    let listings = app
        .agent_audit(AuditQuery {
            action: Some(AuditAction::ListConnections),
            ..AuditQuery::latest(50)
        })
        .await
        .unwrap();
    assert_eq!(listings.total, 2);

    // They are one session of the server, whose every call says how long it took.
    let sessions = app.agent_audit_sessions(10).await.unwrap();
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    assert_eq!(
        (sessions[0].calls, sessions[0].refused, sessions[0].failed),
        (4, 1, 1)
    );
    let session = Some(sessions[0].session.clone());
    let opened = app
        .agent_audit(AuditQuery {
            session: session.clone(),
            ..AuditQuery::latest(50)
        })
        .await
        .unwrap();
    assert_eq!(opened.total, 4);
    for record in &opened.records {
        assert_eq!(record.entry.session, session);
        assert!(record.entry.duration.is_some(), "{record:?}");
    }
}
