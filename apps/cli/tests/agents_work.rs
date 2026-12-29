//! An update of the app closes its own program and not this binary, so the calls of agents that
//! go through `spelaionssh mcp` are neither told to the app nor refused while it updates
//! (SSH-428). The app's own is in `apps/desktop/src-tauri/tests/agents_work.rs`.

use std::process::Stdio;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use spelaionssh_core::agents_work::AgentsWork;

#[tokio::test(flavor = "multi_thread")]
async fn an_update_of_the_app_does_not_stop_the_agents_of_the_command_line() {
    let personal = spelaionssh_testing::folder();
    let _held = AgentsWork::new(personal.path()).hold().await.unwrap();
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
    let listed = tokio::time::timeout(
        Duration::from_secs(30),
        client.call_tool(CallToolRequestParams::new("list_connections")),
    )
    .await
    .expect("an answer in time")
    .unwrap();
    assert_ne!(listed.is_error, Some(true));
}
