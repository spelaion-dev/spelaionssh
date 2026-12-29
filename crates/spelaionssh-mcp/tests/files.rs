//! The file tools (SSH-63, MCP-3): each under its own capability, refused without it and
//! audited with its path; size limits; binary content said as such. A real MCP client against
//! testing/docker's target: without its variables each test says it was skipped, and skipped
//! is not tested.

use std::path::Path;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use spelaionssh_config::AGENTS_FILE;
use spelaionssh_core::agents::{CommandLimits, FileLimits};
use spelaionssh_mcp::{DATA_NOTE, McpServer};
use spelaionssh_store::{AuditAction, AuditOutcome, FILE_NAME, Store};
use spelaionssh_testing as env;

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The same target four times: `reader` may read files, `writer` may read and write them,
/// `runner` may only run commands, `both` may read files and run commands.
fn personal() -> Option<spelaionssh_testing::Folder> {
    let target = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    let dir = spelaionssh_testing::folder();
    let (host, port) = target.rsplit_once(':').unwrap();
    let key = keys.join("id_ed25519");
    for id in ["reader", "writer", "runner", "both"] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\n",
                env::SSH_USER,
                key.display()
            ),
        );
    }
    write(
        dir.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"reader\"\nread_files = true\n\n\
         [[access]]\nserver = \"writer\"\nread_files = true\nwrite_files = true\n\n\
         [[access]]\nserver = \"runner\"\nrun_commands = true\n\n\
         [[access]]\nserver = \"both\"\nread_files = true\nrun_commands = true\n",
    );
    std::fs::copy(keys.join("known_hosts"), dir.path().join("known_hosts")).unwrap();
    Some(dir)
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

async fn connect(personal: &Path) -> Client {
    let limits = FileLimits {
        read_bytes: 4096,
        write_bytes: 4096,
        entries: 1000,
    };
    connect_with(personal, Duration::from_secs(300), limits).await
}

/// The same, with connections kept for `idle` after an agent's last call on them.
async fn connect_with(personal: &Path, idle: Duration, limits: FileLimits) -> Client {
    let server = McpServer::open(personal, CommandLimits::default())
        .await
        .unwrap()
        .with_file_limits(limits);
    server.set_agent_idle(idle);
    let (server_io, client_io) = tokio::io::duplex(1 << 16);
    tokio::spawn(server.serve(tokio::io::split(server_io)));
    ().serve(tokio::io::split(client_io)).await.unwrap()
}

async fn call(client: &Client, tool: &str, arguments: serde_json::Value) -> CallToolResult {
    let mut params = CallToolRequestParams::new(tool.to_owned());
    params.arguments = arguments.as_object().cloned();
    tokio::time::timeout(Duration::from_secs(60), client.call_tool(params))
        .await
        .expect("in time")
        .expect("a tool result")
}

/// Removes the files a test wrote on the server when dropped, so a check that fails does not
/// leave them there: the environment is shared, and each run would leave more.
struct Removed<'a> {
    client: &'a Client,
    paths: [&'a str; 2],
}

impl Drop for Removed<'_> {
    fn drop(&mut self) {
        let mut params = CallToolRequestParams::new("run_command");
        params.arguments = serde_json::json!({
            "connection": "runner",
            "command": format!("rm -f {}", self.paths.join(" ")),
        })
        .as_object()
        .cloned();
        let removed = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                tokio::time::timeout(Duration::from_secs(60), self.client.call_tool(params)).await
            })
        });
        let said = match removed {
            Ok(Ok(result)) => {
                let said = text(&result);
                let ran = serde_json::from_str::<serde_json::Value>(&said);
                if ran.is_ok_and(|ran| ran["exit_status"] == 0) {
                    return;
                }
                said
            }
            Ok(Err(error)) => error.to_string(),
            Err(late) => late.to_string(),
        };
        let left = format!("{:?} stay on the server: {said}", self.paths);
        // A panic during a failed check's own would end the whole run.
        if std::thread::panicking() {
            eprintln!("{left}");
        } else {
            panic!("{left}");
        }
    }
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
async fn each_file_tool_is_refused_without_its_capability_and_audited_with_its_path() {
    let Some(dir) = personal() else {
        return;
    };
    let client = connect(dir.path()).await;
    let path = format!("/tmp/spelaion-agent-{}.txt", std::process::id());
    let refusals = [
        (
            "list_directory",
            "runner",
            serde_json::json!({ "connection": "runner", "path": "/tmp" }),
        ),
        (
            "read_file",
            "runner",
            serde_json::json!({ "connection": "runner", "path": path }),
        ),
        (
            "write_file",
            "runner",
            serde_json::json!({ "connection": "runner", "path": path, "content": "x" }),
        ),
        (
            "write_file",
            "reader",
            serde_json::json!({ "connection": "reader", "path": path, "content": "x" }),
        ),
    ];
    for (tool, connection, arguments) in refusals {
        let refused = call(&client, tool, arguments).await;
        assert_eq!(
            refused.is_error,
            Some(true),
            "{tool} on {connection}: {}",
            text(&refused)
        );
        assert!(
            text(&refused).contains("is not turned on for agents"),
            "{}",
            text(&refused)
        );
    }
    client.cancel().await.ok();
    let store = Store::open(dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let audit = store.audit(10).await.unwrap();
    assert_eq!(audit.len(), 4);
    assert!(
        audit
            .iter()
            .all(|record| record.entry.outcome == AuditOutcome::Refused)
    );
    let actions: Vec<AuditAction> = audit
        .iter()
        .rev()
        .map(|record| record.entry.action)
        .collect();
    assert_eq!(
        actions,
        [
            AuditAction::ListDirectory,
            AuditAction::ReadFile,
            AuditAction::WriteFile,
            AuditAction::WriteFile
        ]
    );
    assert!(
        audit
            .iter()
            .all(|record| record.entry.request.contains("/tmp")),
        "{audit:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn text_and_bytes_are_written_listed_and_read_back_within_the_limits() {
    let Some(dir) = personal() else {
        return;
    };
    let client = connect(dir.path()).await;
    let folder = format!("/tmp/spelaion-agent-files-{}", std::process::id());
    let text_path = format!("{folder}.txt");
    let bin_path = format!("{folder}.bin");
    let removed = Removed {
        client: &client,
        paths: [&text_path, &bin_path],
    };

    let wrote = json(&call(&client, "write_file", serde_json::json!({ "connection": "writer", "path": text_path, "content": "hello, files\n" })).await);
    assert_eq!(wrote["written"], 13);
    let read = json(
        &call(
            &client,
            "read_file",
            serde_json::json!({ "connection": "reader", "path": text_path }),
        )
        .await,
    );
    assert_eq!(read["encoding"], "utf-8");
    // A file's content is data from the server, and says so (MCP-7).
    assert_eq!(read["note"], DATA_NOTE);
    assert_eq!(read["content"], "hello, files\n");

    // Bytes that are not text go in and come out as base64.
    let bytes = "AP8AAQIDgIGC/w==";
    json(&call(&client, "write_file", serde_json::json!({ "connection": "writer", "path": bin_path, "content": bytes, "encoding": "base64" })).await);
    let read = json(
        &call(
            &client,
            "read_file",
            serde_json::json!({ "connection": "reader", "path": bin_path }),
        )
        .await,
    );
    assert_eq!(read["encoding"], "base64");
    assert_eq!(read["content"], bytes);

    let listed = json(
        &call(
            &client,
            "list_directory",
            serde_json::json!({ "connection": "reader", "path": "/tmp" }),
        )
        .await,
    );
    assert_eq!(listed["note"], DATA_NOTE);
    let names: Vec<&str> = listed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["name"].as_str())
        .collect();
    assert!(
        names.iter().any(|name| text_path.ends_with(name)),
        "{names:?}"
    );

    // Over the limits: refused, with the size.
    let big = "y".repeat(5000);
    let too_big = call(
        &client,
        "write_file",
        serde_json::json!({ "connection": "writer", "path": text_path, "content": big }),
    )
    .await;
    assert_eq!(too_big.is_error, Some(true));
    assert!(text(&too_big).contains("5000 bytes"), "{}", text(&too_big));
    let read_big = call(
        &client,
        "read_file",
        serde_json::json!({ "connection": "reader", "path": "/etc/services" }),
    )
    .await;
    assert_eq!(read_big.is_error, Some(true), "{}", text(&read_big));
    assert!(
        text(&read_big).contains("bytes, more than"),
        "{}",
        text(&read_big)
    );
    drop(removed);
    client.cancel().await.ok();
}

/// The client ports of the TCP connections established to `server_port`, from the lines of
/// `/proc/net/tcp` or `/proc/net/tcp6` (`sl local rem st ...`, ports in hexadecimal).
fn established_from(table: &str, server_port: u16) -> Vec<u16> {
    let port = |address: &str| {
        address
            .rsplit_once(':')
            .and_then(|(_, port)| u16::from_str_radix(port, 16).ok())
    };
    table
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            match fields.as_slice() {
                [_, local, remote, "01", ..] if port(local) == Some(server_port) => port(remote),
                _ => None,
            }
        })
        .collect()
}

/// A file call is an agent's call to the route too (ADR-021): the connection it opened is kept
/// for the agent's idle time, and the next call runs on it instead of logging in again. Were
/// it the person's work, the connection would close with the file call's channel, and the
/// command would log in anew, from a port not open while the file was read.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_calls_connection_is_kept_for_the_agents_next_call() {
    let Some(dir) = personal() else {
        return;
    };
    let limits = FileLimits {
        read_bytes: 1024 * 1024,
        ..FileLimits::default()
    };
    let client = connect_with(dir.path(), Duration::from_secs(30), limits).await;
    // The connections open on the target while the file call's own is.
    let mut table = String::new();
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let read = json(
            &call(
                &client,
                "read_file",
                serde_json::json!({ "connection": "both", "path": path }),
            )
            .await,
        );
        table.push_str(read["content"].as_str().unwrap());
    }
    let ran = json(
        &call(
            &client,
            "run_command",
            serde_json::json!({ "connection": "both", "command": "echo $SSH_CONNECTION" }),
        )
        .await,
    );
    let seen = ran["stdout"].as_str().unwrap().trim().to_owned();
    let fields: Vec<&str> = seen.split(' ').collect();
    let [_, client_port, _, server_port] = fields.as_slice() else {
        panic!("not an SSH_CONNECTION: {seen}");
    };
    let open = established_from(&table, server_port.parse().unwrap());
    assert!(
        open.contains(&client_port.parse().unwrap()),
        "the command logged in anew (from port {client_port}) instead of running on the file \
         call's kept connection; open then: {open:?}"
    );
    client.cancel().await.ok();
}

/// MCP-4 for the file tools (SSH-169): a file call that needs the person, a server key nobody
/// accepted or a key whose passphrase is kept nowhere, is refused with what they do in
/// SpelaionSSH, never asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_call_that_needs_the_person_says_what_to_do_in_the_app() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(stranger) = env::address(env::SSH_NOSFTP) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let server = |address: &str, key: &str| {
        let (host, port) = address.rsplit_once(':').unwrap();
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\n",
            env::SSH_USER,
            keys.join(key).display()
        )
    };
    write(
        dir.path(),
        "servers/stranger.toml",
        &server(&stranger, "id_ed25519"),
    );
    write(
        dir.path(),
        "servers/locked.toml",
        &server(&target, "id_ed25519_pass"),
    );
    write(
        dir.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"stranger\"\nread_files = true\n\n\
         [[access]]\nserver = \"locked\"\nread_files = true\n",
    );
    // The stranger's key is left out: nobody accepted it.
    let (_, stranger_port) = stranger.rsplit_once(':').unwrap();
    let known: String = std::fs::read_to_string(keys.join("known_hosts"))
        .unwrap()
        .lines()
        .filter(|line| !line.contains(&format!("]:{stranger_port} ")))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(dir.path().join("known_hosts"), known).unwrap();
    let client = connect(dir.path()).await;
    for (connection, about) in [("stranger", "key"), ("locked", "passphrase")] {
        let refused = call(
            &client,
            "read_file",
            serde_json::json!({ "connection": connection, "path": "/etc/hostname" }),
        )
        .await;
        let said = text(&refused);
        assert_eq!(refused.is_error, Some(true), "{connection}: {said}");
        assert!(said.contains("SpelaionSSH"), "{connection}: {said}");
        assert!(said.contains(about), "{connection}: {said}");
    }
    client.cancel().await.ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn forced_scp_file_tools_apply_the_same_read_and_listing_limits() {
    let Some(dir) = personal() else { return };
    let path = dir.path().join("servers/reader.toml");
    let server = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{server}\n[files]\nprotocol = 'scp'\n")).unwrap();
    let client = connect_with(
        dir.path(),
        Duration::from_secs(30),
        FileLimits {
            read_bytes: 64,
            entries: 1,
            ..FileLimits::default()
        },
    )
    .await;
    let listing = json(
        &call(
            &client,
            "list_directory",
            serde_json::json!({"connection":"reader","path":"/etc"}),
        )
        .await,
    );
    assert_eq!(listing["entries"].as_array().unwrap().len(), 1);
    assert_eq!(listing["truncated"], true);
    let read = json(
        &call(
            &client,
            "read_file",
            serde_json::json!({"connection":"reader","path":"/etc/hostname"}),
        )
        .await,
    );
    assert!(!read["content"].as_str().unwrap().is_empty());
    let refused = call(
        &client,
        "read_file",
        serde_json::json!({"connection":"reader","path":"/etc/passwd"}),
    )
    .await;
    assert_eq!(refused.is_error, Some(true));
    assert!(text(&refused).contains("bytes, more than"));
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn malformed_tool_arguments_are_audited_once_without_the_payload() {
    use serde_json::json;
    let dir = spelaionssh_testing::folder();
    let client = connect(dir.path()).await;
    let store = Store::open(dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let marker = "private-marker-573";
    let cases = [
        (
            "write_file",
            json!({"connection":"host","path":"a","content":marker,"encoding":"base64"}),
        ),
        (
            "write_file",
            json!({"connection":"host","path":"a","content":marker,"encoding":marker}),
        ),
        (
            "run_in_container",
            json!({"connection":"host","container":"box","engine":marker,"command":marker}),
        ),
        (
            "read_container_file",
            json!({"connection":"host","container":"box","engine":marker,"path":"a"}),
        ),
        (
            "write_container_file",
            json!({"connection":"host","container":"box","engine":marker,"path":"a","content":marker}),
        ),
        (
            "write_container_file",
            json!({"connection":"host","container":"box","path":"a","content":marker,"encoding":"base64"}),
        ),
        (
            "write_pod_file",
            json!({"cluster":"cluster","pod":"pod","path":"a","content":marker,"encoding":marker}),
        ),
    ];
    for (i, (tool, args)) in cases.into_iter().enumerate() {
        let reply = call(&client, tool, args).await;
        assert_eq!(reply.is_error, Some(true));
        assert!(!text(&reply).contains(marker));
        let records = store.audit(32).await.unwrap();
        assert_eq!(records.len(), i + 1);
        assert_eq!(records[0].entry.request, tool);
        assert_eq!(records[0].entry.outcome, AuditOutcome::Refused);
        assert!(!format!("{records:?}").contains(marker));
    }
}

/// A link is read as what it points at, over SFTP and over commands alike: a link to a file
/// reads (as `/etc/os-release` is on most systems), and a link to a device or a folder is still
/// refused as not a regular file, before anything is opened.
#[tokio::test(flavor = "multi_thread")]
async fn read_file_follows_a_link_to_a_file_and_refuses_one_to_a_device_or_a_folder() {
    for protocol in ["sftp", "scp"] {
        let Some(dir) = personal() else { return };
        if protocol == "scp" {
            let path = dir.path().join("servers/both.toml");
            let server = std::fs::read_to_string(&path).unwrap();
            std::fs::write(&path, format!("{server}\n[files]\nprotocol = 'scp'\n")).unwrap();
        }
        let client = connect(dir.path()).await;
        let folder = format!("/tmp/spelaion-links-{protocol}-{}", std::process::id());
        let made = json(
            &call(
                &client,
                "run_command",
                serde_json::json!({
                    "connection": "both",
                    "command": format!(
                        "rm -rf {folder} && mkdir {folder} && cd {folder} && printf linked > file \
                         && ln -s file to-file && ln -s /dev/null to-device && ln -s /tmp to-folder"
                    ),
                }),
            )
            .await,
        );
        assert_eq!(made["exit_status"], 0, "{protocol}: {made}");
        let read = json(
            &call(
                &client,
                "read_file",
                serde_json::json!({ "connection": "both", "path": format!("{folder}/to-file") }),
            )
            .await,
        );
        assert_eq!(read["content"], "linked", "{protocol}");
        for link in ["to-device", "to-folder"] {
            let refused = call(
                &client,
                "read_file",
                serde_json::json!({ "connection": "both", "path": format!("{folder}/{link}") }),
            )
            .await;
            assert_eq!(refused.is_error, Some(true), "{protocol}: {link}");
            assert!(
                text(&refused).contains("is not a regular file"),
                "{protocol}: {link}: {}",
                text(&refused)
            );
        }
        call(
            &client,
            "run_command",
            serde_json::json!({ "connection": "both", "command": format!("rm -rf {folder}") }),
        )
        .await;
        client.cancel().await.unwrap();
    }
}
