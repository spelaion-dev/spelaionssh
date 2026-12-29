//! Agents in containers and pods through MCP (SSH-106, CONT-12, ADR-011, ADR-015), with a real
//! MCP client against testing/docker: `dockerhost`'s containers and the k3s's pods, reached by
//! the person's own `kubectl` and by `kubehost`'s, both hosts behind both bastions. It lists and
//! runs a command in a container and in a pod, reads and writes a file in each, is refused
//! without each capability, cannot reach a pod the cluster entry does not mean nor a server
//! from its containers' access, and every call is in the audit with where it ran. Without
//! testing/docker's variables (the pods need `--profile kube`) each test says it was skipped,
//! and skipped is not tested.

use std::path::Path;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use spelaionssh_config::AGENTS_FILE;
use spelaionssh_core::agents::CommandLimits;
use spelaionssh_mcp::McpServer;
use spelaionssh_store::{AuditAction, AuditOutcome, AuditQuery, ConnectionRef, FILE_NAME, Store};
use spelaionssh_testing as env;

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn kubectl_program() -> String {
    std::env::var(env::KUBECTL)
        .ok()
        .filter(|program| !program.is_empty())
        .unwrap_or_else(|| "kubectl".into())
}

/// The agents' file of every test: `dockerhost`'s containers (all three capabilities) and
/// `dockerro`'s (reading only), nothing on either server itself; the cluster entries `trio`
/// (all three, through `kubehost`'s `kubectl`) and `local` (running commands, through the
/// person's own `kubectl`); `apps` has nothing.
const AGENTS: &str = "schema_version = 1\n\n\
    [[access]]\nserver = \"dockerhost\"\ncontainers = true\n\
    run_commands = true\nread_files = true\nwrite_files = true\n\n\
    [[access]]\nserver = \"dockerro\"\ncontainers = true\nread_files = true\n\n\
    [[access]]\ncluster = \"trio\"\nrun_commands = true\nread_files = true\nwrite_files = true\n\n\
    [[access]]\ncluster = \"local\"\nrun_commands = true\n";

/// A personal folder with the Docker host (as `dockerhost` and `dockerro`), the host that has
/// `kubectl`, three cluster entries and the agents' file. `None` without the variables.
fn personal(kube: bool) -> Option<spelaionssh_testing::Folder> {
    let bastion = env::address(env::SSH_BASTION)?;
    let _docker = env::address(env::SSH_DOCKER)?;
    let kube_address = if kube {
        let _host = env::address(env::SSH_KUBE)?;
        Some(env::address(env::KUBE)?)
    } else {
        None
    };
    let keys = env::keys()?;
    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let key = keys.join("id_ed25519");
    let (host, port) = bastion.rsplit_once(':').unwrap();
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    let user = env::SSH_USER;
    write(
        root,
        "tunnels/route.toml",
        &format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
             auth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\n\
             port = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
            key = key.display(),
        ),
    );
    let (kubehost, kube_port) = env::inside::KUBEHOST.rsplit_once(':').unwrap();
    for (id, target, target_port) in [
        ("dockerhost", "dockerhost", "22"),
        ("dockerro", "dockerhost", "22"),
        ("kubehost", kubehost, kube_port),
    ] {
        write(
            root,
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"{target}\"\nport = {target_port}\nuser = \"{user}\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\ntunnel = \"route\"\n",
                key.display()
            ),
        );
    }
    // Every cluster entry names the context `test`, as `kubehost`'s kubeconfig and the test's
    // own do.
    write(
        root,
        "clusters/trio.toml",
        "schema_version = 1\ncontext = \"test\"\nnamespace = \"spelaion-panes\"\n\
         server = \"kubehost\"\n\n[workload]\nkind = \"deployment\"\nname = \"trio\"\n",
    );
    write(
        root,
        "clusters/local.toml",
        "schema_version = 1\ncontext = \"test\"\nnamespace = \"spelaion-panes\"\n\n\
         [selector]\napp = \"trio\"\n",
    );
    write(
        root,
        "clusters/apps.toml",
        "schema_version = 1\ncontext = \"test\"\nnamespace = \"spelaion-apps\"\n",
    );
    if let Some(address) = kube_address {
        let kubeconfig = root.join("kubeconfig.yaml");
        std::fs::write(
            &kubeconfig,
            format!(
                "apiVersion: v1\nkind: Config\nclusters:\n\
                 - name: test\n  cluster:\n    server: https://{address}\n    insecure-skip-tls-verify: true\n\
                 users:\n- name: admin\n  user:\n    token: {token}\n\
                 contexts:\n- name: test\n  context:\n    cluster: test\n    user: admin\n\
                 current-context: test\n",
                token = env::KUBE_ADMIN_TOKEN,
            ),
        )
        .unwrap();
        write(
            root,
            "ssh/settings.toml",
            &format!(
                "schema_version = 1\n\n[kubernetes]\nkubectl = '{}'\nkubeconfig = '{}'\n",
                kubectl_program(),
                kubeconfig.display()
            ),
        );
    }
    write(root, AGENTS_FILE, AGENTS);
    let hostkey = |server: &str| {
        let text = std::fs::read_to_string(
            keys.join("hostkeys")
                .join(server)
                .join("ssh_host_ed25519_key.pub"),
        )
        .unwrap();
        let mut fields = text.split_whitespace();
        format!("{} {}", fields.next().unwrap(), fields.next().unwrap())
    };
    std::fs::write(
        root.join("known_hosts"),
        format!(
            "[{host}]:{port} {}\nbastion2 {}\ndockerhost {}\nkubehost {}\n",
            hostkey("bastion1"),
            hostkey("bastion2"),
            hostkey("dockerhost"),
            hostkey("kubehost"),
        ),
    )
    .unwrap();
    Some(dir)
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ()>;

async fn connect(personal: &Path) -> Client {
    let server = McpServer::open(personal, CommandLimits::default())
        .await
        .unwrap();
    let (server_io, client_io) = tokio::io::duplex(1 << 16);
    tokio::spawn(server.serve(tokio::io::split(server_io)));
    ().serve(tokio::io::split(client_io)).await.unwrap()
}

async fn call(client: &Client, tool: &str, arguments: serde_json::Value) -> CallToolResult {
    let mut params = CallToolRequestParams::new(tool.to_owned());
    params.arguments = arguments.as_object().cloned();
    tokio::time::timeout(Duration::from_secs(120), client.call_tool(params))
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

/// The result's JSON, which must not be a refusal.
fn ok(result: &CallToolResult) -> serde_json::Value {
    assert_ne!(result.is_error, Some(true), "{}", text(result));
    serde_json::from_str(&text(result)).unwrap()
}

/// The refusal's words, which must be one.
fn refused(result: &CallToolResult) -> String {
    assert_eq!(result.is_error, Some(true), "{}", text(result));
    text(result)
}

async fn audit(personal: &Path, query: AuditQuery) -> Vec<spelaionssh_store::AuditEntry> {
    Store::open(personal.join("ssh").join(FILE_NAME))
        .await
        .unwrap()
        .audit_query(query)
        .await
        .unwrap()
        .into_iter()
        .map(|record| record.entry)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_uses_a_container_under_its_capabilities_and_each_call_is_audited() {
    let Some(dir) = personal(false) else {
        eprintln!("skipped: testing/docker's variables are not set");
        return;
    };
    let client = connect(dir.path()).await;

    let listed = ok(&call(&client, "list_connections", serde_json::json!({})).await);
    let rows = listed.as_array().unwrap();
    let dockerhost = rows
        .iter()
        .find(|row| row["connection"] == "dockerhost")
        .unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(dockerhost["can"], serde_json::json!([]));
    assert_eq!(
        dockerhost["containers_can"],
        serde_json::json!(["run_commands", "read_files", "write_files"])
    );
    assert!(
        rows.iter().all(|row| row["connection"] != "kubehost"),
        "{listed}"
    );

    let containers = ok(&call(
        &client,
        "list_containers",
        serde_json::json!({ "connection": "dockerhost" }),
    )
    .await);
    assert_eq!(containers["engine"], "docker");
    let names: Vec<&str> = containers["containers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|container| container["name"].as_str())
        .collect();
    assert!(
        names.contains(&"files") && names.contains(&"app"),
        "{containers}"
    );

    // A command, read by the container's `sh`, which reads end of file after it.
    let ran = ok(&call(
        &client,
        "run_in_container",
        serde_json::json!({
            "connection": "dockerhost",
            "container": "files",
            "command": "echo in-$(hostname | wc -c); cat; echo done >&2; exit 3",
        }),
    )
    .await);
    assert_eq!(ran["exit_status"], 3, "{ran}");
    assert!(ran["stdout"].as_str().unwrap().starts_with("in-"), "{ran}");
    assert_eq!(ran["stderr"], "done\n");

    // A file written, then read back, with a quote and a space in its name.
    let path = "/tmp/agent's file.txt";
    let written = ok(&call(
        &client,
        "write_container_file",
        serde_json::json!({
            "connection": "dockerhost",
            "container": "files",
            "path": path,
            "content": "from an agent\n",
        }),
    )
    .await);
    assert_eq!(written["written"], 14);
    let read = ok(&call(
        &client,
        "read_container_file",
        serde_json::json!({ "connection": "dockerhost", "container": "files", "path": path }),
    )
    .await);
    assert_eq!(read["content"], "from an agent\n");
    let missing = refused(
        &call(
            &client,
            "read_container_file",
            serde_json::json!({
                "connection": "dockerhost",
                "container": "files",
                "path": "/no/such/file",
            }),
        )
        .await,
    );
    assert!(missing.contains("there is no /no/such/file"), "{missing}");

    // Reading only: writing and running are refused, and nothing runs.
    let not_granted = refused(
        &call(
            &client,
            "write_container_file",
            serde_json::json!({
                "connection": "dockerro",
                "container": "files",
                "path": "/tmp/never.txt",
                "content": "no",
            }),
        )
        .await,
    );
    assert!(
        not_granted.contains("writing files is not turned on"),
        "{not_granted}"
    );
    let not_granted = refused(
        &call(
            &client,
            "run_in_container",
            serde_json::json!({
                "connection": "dockerro",
                "container": "files",
                "command": "touch /tmp/never-ran",
            }),
        )
        .await,
    );
    assert!(
        not_granted.contains("running commands is not turned on"),
        "{not_granted}"
    );
    let gone = ok(&call(
        &client,
        "run_in_container",
        serde_json::json!({
            "connection": "dockerhost",
            "container": "files",
            "command": "ls /tmp/never.txt /tmp/never-ran 2>&1 | wc -l; ls /tmp/never-ran",
        }),
    )
    .await);
    assert_ne!(gone["exit_status"], 0, "{gone}");

    // Access to a server's containers is not access to the server, nor to a server not listed.
    let server = refused(
        &call(
            &client,
            "run_command",
            serde_json::json!({ "connection": "dockerhost", "command": "id" }),
        )
        .await,
    );
    assert!(
        server.contains("no connection dockerhost that agents may use"),
        "{server}"
    );
    let unlisted = refused(
        &call(
            &client,
            "list_containers",
            serde_json::json!({ "connection": "kubehost" }),
        )
        .await,
    );
    assert!(
        unlisted.contains("whose containers agents may use"),
        "{unlisted}"
    );

    // A name that tries to become a command is refused before the host is asked.
    for hostile in [
        "files; touch /tmp/pwned",
        "$(touch /tmp/pwned)",
        "-it",
        "files sh",
    ] {
        let refusal = refused(
            &call(
                &client,
                "run_in_container",
                serde_json::json!({
                    "connection": "dockerhost",
                    "container": hostile,
                    "command": "true",
                }),
            )
            .await,
        );
        assert!(refusal.contains("is not a container's name"), "{refusal}");
    }
    let unpwned = ok(&call(
        &client,
        "run_in_container",
        serde_json::json!({
            "connection": "dockerhost",
            "container": "files",
            "command": "test -e /tmp/pwned && echo pwned; true",
        }),
    )
    .await);
    assert_eq!(unpwned["stdout"], "", "{unpwned}");
    client.cancel().await.ok();

    // Every call is in the audit, with the container it ran in; refusals too.
    let host = ConnectionRef::personal("dockerhost");
    let calls = audit(
        dir.path(),
        AuditQuery {
            connection: Some(host.clone()),
            ..AuditQuery::latest(100)
        },
    )
    .await;
    let run = calls
        .iter()
        .find(|entry| entry.request.starts_with("echo in-"))
        .unwrap_or_else(|| panic!("{calls:#?}"));
    assert_eq!(run.action, AuditAction::RunCommand);
    assert_eq!(run.outcome, AuditOutcome::Done);
    assert_eq!(run.inside.as_deref(), Some("container files"));
    assert!(run.message.starts_with("exit 3, "), "{}", run.message);
    assert!(!run.message.contains("done"), "{}", run.message);
    assert!(
        calls
            .iter()
            .any(|entry| entry.action == AuditAction::ListContainers
                && entry.outcome == AuditOutcome::Done
                && entry.inside.is_none())
    );
    let failed_read = calls
        .iter()
        .find(|entry| entry.request == "/no/such/file")
        .unwrap();
    assert_eq!(failed_read.outcome, AuditOutcome::Failed);
    let hostile = calls
        .iter()
        .find(|entry| entry.inside.as_deref() == Some("container files; touch /tmp/pwned"))
        .unwrap();
    assert_eq!(hostile.outcome, AuditOutcome::Refused);
    let readonly = audit(
        dir.path(),
        AuditQuery {
            connection: Some(ConnectionRef::personal("dockerro")),
            outcome: Some(AuditOutcome::Refused),
            ..AuditQuery::latest(100)
        },
    )
    .await;
    assert_eq!(readonly.len(), 2, "{readonly:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_uses_the_pods_of_a_cluster_entry_and_only_those() {
    let Some(dir) = personal(true) else {
        eprintln!("skipped: testing/docker's variables, with --profile kube, are not set");
        return;
    };
    let client = connect(dir.path()).await;

    let clusters = ok(&call(&client, "list_clusters", serde_json::json!({})).await);
    let ids: Vec<&str> = clusters
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["cluster"].as_str())
        .collect();
    assert_eq!(ids, ["local", "trio"], "{clusters}");

    // Through the host's `kubectl`.
    let pods = ok(&call(
        &client,
        "list_pods",
        serde_json::json!({ "cluster": "trio" }),
    )
    .await);
    let names: Vec<String> = pods["pods"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|pod| pod["pod"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(names.len(), 3, "{pods}");
    let pod = &names[0];
    let ran = ok(&call(
        &client,
        "run_in_pod",
        serde_json::json!({
            "cluster": "trio",
            "pod": pod,
            "container": "main",
            "command": "echo $((40 + 2)); hostname",
        }),
    )
    .await);
    assert_eq!(ran["exit_status"], 0, "{ran}");
    assert_eq!(ran["stdout"], format!("42\n{pod}\n"));
    let path = "/tmp/it's here.txt";
    ok(&call(
        &client,
        "write_pod_file",
        serde_json::json!({ "cluster": "trio", "pod": pod, "path": path, "content": "pod\n" }),
    )
    .await);
    let read = ok(&call(
        &client,
        "read_pod_file",
        serde_json::json!({ "cluster": "trio", "pod": pod, "path": path }),
    )
    .await);
    assert_eq!(read["content"], "pod\n");

    // A pod of another namespace, which the entry does not mean, is not reached.
    let outside = refused(
        &call(
            &client,
            "run_in_pod",
            serde_json::json!({ "cluster": "trio", "pod": "db-0", "command": "true" }),
        )
        .await,
    );
    assert!(
        outside.contains("is not one of the pods of the cluster trio"),
        "{outside}"
    );
    let hostile = refused(
        &call(
            &client,
            "run_in_pod",
            serde_json::json!({
                "cluster": "trio",
                "pod": format!("{pod};touch /tmp/pwned"),
                "command": "true",
            }),
        )
        .await,
    );
    assert!(hostile.contains("cannot be a pod"), "{hostile}");

    // Through the person's own `kubectl`, running commands only.
    let local = ok(&call(
        &client,
        "list_pods",
        serde_json::json!({ "cluster": "local" }),
    )
    .await);
    assert_eq!(local["pods"].as_array().unwrap().len(), 3, "{local}");
    let ran = ok(&call(
        &client,
        "run_in_pod",
        serde_json::json!({ "cluster": "local", "pod": pod, "command": "cat; echo here" }),
    )
    .await);
    assert_eq!(ran["stdout"], "here\n", "{ran}");
    let not_granted = refused(
        &call(
            &client,
            "read_pod_file",
            serde_json::json!({ "cluster": "local", "pod": pod, "path": path }),
        )
        .await,
    );
    assert!(
        not_granted.contains("reading files is not turned on"),
        "{not_granted}"
    );
    let invisible = refused(
        &call(
            &client,
            "list_pods",
            serde_json::json!({ "cluster": "apps" }),
        )
        .await,
    );
    assert!(
        invisible.contains("no cluster apps whose pods agents may use"),
        "{invisible}"
    );
    client.cancel().await.ok();

    let trio = audit(
        dir.path(),
        AuditQuery {
            cluster: Some(ConnectionRef::personal("trio")),
            ..AuditQuery::latest(100)
        },
    )
    .await;
    let run = trio
        .iter()
        .find(|entry| entry.request.starts_with("echo $((40"))
        .unwrap_or_else(|| panic!("{trio:#?}"));
    assert_eq!(run.connection, None);
    assert_eq!(run.inside, Some(format!("pod {pod} (container main)")));
    assert_eq!(run.outcome, AuditOutcome::Done);
    assert!(
        trio.iter()
            .any(|entry| entry.action == AuditAction::ListPods)
    );
    let outside = trio
        .iter()
        .find(|entry| entry.inside.as_deref() == Some("pod db-0"))
        .unwrap();
    assert_eq!(outside.outcome, AuditOutcome::Failed);
    let apps = audit(
        dir.path(),
        AuditQuery {
            cluster: Some(ConnectionRef::personal("apps")),
            ..AuditQuery::latest(100)
        },
    )
    .await;
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].outcome, AuditOutcome::Refused);
}
