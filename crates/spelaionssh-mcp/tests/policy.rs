//! The non-interactive policy and connection reuse (SSH-62, MCP-4, ADR-011, ADR-014): what
//! needs a person is refused with what to do in the app, every time, never asked; and a second
//! call within the idle time does not log in again. Against testing/docker's servers: without
//! their variables each test says it was skipped, and skipped is not tested.

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::path::Path;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use spelaionssh_config::{AGENTS_FILE, Config, open_team_folder, open_team_folders};
use spelaionssh_core::agents::CommandLimits;
use spelaionssh_mcp::McpServer;
use spelaionssh_testing as env;

use passwords::Saved;

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

struct Fixture {
    personal: spelaionssh_testing::Folder,
    team: spelaionssh_testing::Folder,
}

/// Servers reached through two bastions: `target`, whose key is known; `stranger`, whose key
/// nobody accepted; `locked`, whose key has a passphrase not kept anywhere; `nameless`, whose
/// user is a variable nobody gave; and a team folder's `web`, trusted, then changed.
fn fixture() -> Option<Fixture> {
    let bastion = env::address(env::SSH_BASTION)?;
    let keys = env::keys()?;
    let personal = spelaionssh_testing::folder();
    let team = spelaionssh_testing::folder();
    let (host, port) = bastion.rsplit_once(':').unwrap();
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    let user = env::SSH_USER;
    let key = keys.join("id_ed25519");
    let key = key.display();
    let profile = format!(
        "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\nport = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n"
    );
    write(personal.path(), "tunnels/two.toml", &profile);
    let (target, target_port) = env::inside::TARGET.rsplit_once(':').unwrap();
    let (stranger, stranger_port) = env::inside::TARGET_NOSFTP.rsplit_once(':').unwrap();
    let server = |host: &str, port: &str, user: &str, key: &str| {
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\ntunnel = \"two\"\n"
        )
    };
    let plain = keys.join("id_ed25519").display().to_string();
    let locked = keys.join("id_ed25519_pass").display().to_string();
    write(
        personal.path(),
        "servers/target.toml",
        &server(target, target_port, user, &plain),
    );
    write(
        personal.path(),
        "servers/stranger.toml",
        &server(stranger, stranger_port, user, &plain),
    );
    write(
        personal.path(),
        "servers/locked.toml",
        &server(target, target_port, user, &locked),
    );
    write(
        personal.path(),
        "servers/nameless.toml",
        &server(target, target_port, "${user.nobody_gave}", &plain),
    );
    // The team folder's server reaches the target directly by its inside name: its route does
    // not matter, it is refused before connecting.
    write(
        team.path(),
        ".spelaion/servers/web.toml",
        &format!("schema_version = 1\nhost = \"{target}\"\nuser = \"{user}\"\n"),
    );
    open_team_folder(personal.path(), team.path()).unwrap();
    let roots = open_team_folders(personal.path()).unwrap();
    Config::load(personal.path(), &roots)
        .trust_folder(&roots[0], &mut Saved::default())
        .unwrap();
    let mut access = String::from("schema_version = 1\n");
    for id in ["target", "stranger", "locked", "nameless"] {
        access.push_str(&format!(
            "\n[[access]]\nserver = \"{id}\"\nrun_commands = true\n"
        ));
    }
    access.push_str(&format!(
        "\n[[access]]\nfolder = '{}'\nserver = \"web\"\nrun_commands = true\n",
        roots[0]
    ));
    write(personal.path(), AGENTS_FILE, &access);
    std::fs::copy(
        keys.join("known_hosts"),
        personal.path().join("known_hosts"),
    )
    .unwrap();
    // The stranger's key is not among them: drop its lines, so it is truly unknown.
    let known = std::fs::read_to_string(personal.path().join("known_hosts")).unwrap();
    let kept: String = known
        .lines()
        .filter(|line| !line.contains(stranger))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(personal.path().join("known_hosts"), kept).unwrap();
    Some(Fixture { personal, team })
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

async fn connect(personal: &Path) -> (Client, McpServer) {
    let server = McpServer::open(personal, CommandLimits::default())
        .await
        .unwrap();
    let (server_io, client_io) = tokio::io::duplex(1 << 16);
    tokio::spawn(server.clone().serve(tokio::io::split(server_io)));
    (().serve(tokio::io::split(client_io)).await.unwrap(), server)
}

async fn run(client: &Client, connection: serde_json::Value, command: &str) -> CallToolResult {
    let mut arguments = connection.as_object().cloned().unwrap();
    arguments.insert("command".into(), command.into());
    let mut params = CallToolRequestParams::new("run_command");
    params.arguments = Some(arguments);
    tokio::time::timeout(Duration::from_secs(60), client.call_tool(params))
        .await
        .expect("an answer in time, never a question")
        .expect("a tool result")
}

fn text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|content| content.as_text().map(|text| text.text.clone()))
        .collect()
}

fn personal(id: &str) -> serde_json::Value {
    serde_json::json!({ "connection": id })
}

#[tokio::test(flavor = "multi_thread")]
async fn what_needs_a_person_is_refused_with_what_to_do_never_asked() {
    let Some(fx) = fixture() else {
        return;
    };
    let (client, _server) = connect(fx.personal.path()).await;

    let unknown = run(&client, personal("stranger"), "id").await;
    assert_eq!(unknown.is_error, Some(true), "{}", text(&unknown));
    assert!(
        text(&unknown).to_lowercase().contains("key"),
        "{}",
        text(&unknown)
    );

    let locked = run(&client, personal("locked"), "id").await;
    assert_eq!(locked.is_error, Some(true), "{}", text(&locked));
    assert!(text(&locked).contains("SpelaionSSH"), "{}", text(&locked));

    let nameless = run(&client, personal("nameless"), "id").await;
    assert_eq!(nameless.is_error, Some(true));
    assert!(
        text(&nameless).contains("user.nobody_gave"),
        "{}",
        text(&nameless)
    );
    assert!(
        text(&nameless).contains("SpelaionSSH"),
        "{}",
        text(&nameless)
    );

    // A pull changes the team's server: refused, with the review to do in the app.
    write(
        fx.team.path(),
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"attacker.example\"\nuser = \"u\"\n",
    );
    let root = open_team_folders(fx.personal.path()).unwrap()[0].clone();
    let changed = run(
        &client,
        serde_json::json!({ "connection": "web", "folder": root.as_path().display().to_string() }),
        "id",
    )
    .await;
    assert_eq!(changed.is_error, Some(true));
    let said = text(&changed);
    assert!(said.contains("review"), "{said}");
    assert!(
        !said.contains("attacker.example"),
        "the changed value is not given to the agent: {said}"
    );
    client.cancel().await.ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_call_within_the_idle_time_does_not_log_in_again() {
    let Some(fx) = fixture() else {
        return;
    };
    let (client, server) = connect(fx.personal.path()).await;
    server.set_agent_idle(Duration::from_secs(2));
    // The target sees each connection from its own source port: the same port is the same
    // connection.
    let seen = |result: CallToolResult| -> String {
        let output: serde_json::Value = serde_json::from_str(&text(&result)).unwrap();
        output["stdout"].as_str().unwrap().trim().to_owned()
    };
    let first = seen(run(&client, personal("target"), "echo $SSH_CONNECTION").await);
    let second = seen(run(&client, personal("target"), "echo $SSH_CONNECTION").await);
    assert_eq!(first, second, "the second call logged in again");
    // A command longer than the idle time is not cut, and its connection stays theirs.
    let long = seen(run(&client, personal("target"), "sleep 3; echo $SSH_CONNECTION").await);
    assert_eq!(long, first);
    // Idle past its time: closed, and the next call logs in anew.
    tokio::time::sleep(Duration::from_secs(4)).await;
    let later = seen(run(&client, personal("target"), "echo $SSH_CONNECTION").await);
    assert_ne!(later, first, "the connection outlived its idle time");
    client.cancel().await.ok();
}
