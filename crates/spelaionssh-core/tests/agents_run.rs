//! A command an agent runs (SSH-61, MCP-3, MCP-7), against testing/docker's servers: through
//! two bastions, its output, error output and exit status; each limit; what needs a person
//! refused; every call in the audit. Without testing/docker's variables each test says it was
//! skipped, and skipped is not tested.

use std::path::Path;
use std::time::Duration;

use spelaionssh_config::{AGENTS_FILE, ConnectionId};
use spelaionssh_core::agents::{AgentError, CommandExit, CommandLimits};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts};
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
/// commands on it; and `stranger`, whose key nobody accepted.
async fn fixture() -> Option<(spelaionssh_testing::Folder, Core, Store)> {
    let bastion = env::address(env::SSH_BASTION)?;
    let keys = env::keys()?;
    let dir = spelaionssh_testing::folder();
    let (host, port) = bastion.rsplit_once(':').unwrap();
    let key = keys.join("id_ed25519");
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    write(
        dir.path(),
        "tunnels/two.toml",
        &format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\nport = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
            user = env::SSH_USER,
            key = key.display(),
        ),
    );
    let (target, target_port) = env::inside::TARGET.rsplit_once(':').unwrap();
    let server = |name: &str, host: &str| {
        format!(
            "schema_version = 1\nname = \"{name}\"\nhost = \"{host}\"\nport = {target_port}\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\ntunnel = \"two\"\n",
            env::SSH_USER,
            key.display()
        )
    };
    write(dir.path(), "servers/target.toml", &server("Target", target));
    write(dir.path(), "servers/hidden.toml", &server("Hidden", target));
    write(
        dir.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"target\"\nrun_commands = true\n",
    );
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(keys.join("known_hosts")),
            app_file: dir.path().join("known_hosts"),
        },
    );
    let store = Store::open(dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    Some((dir, core, store))
}

fn target() -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new("target"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_runs_through_two_hops_with_its_output_error_and_status() {
    let Some((_dir, core, store)) = fixture().await else {
        return;
    };
    let output = core
        .agent_run_command(
            &store,
            "test-agent",
            target(),
            "echo out-$((40+2)); echo err-$((1+1)) >&2; exit 3",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "out-42\n");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "err-2\n");
    assert_eq!(output.exit, CommandExit::Status(3));
    assert!(!output.truncated && !output.timed_out);
    // No PTY: a terminal is not there for the command.
    let tty = core
        .agent_run_command(
            &store,
            "test-agent",
            target(),
            "tty",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&tty.stdout).trim(), "not a tty");
    let audit = store.audit(10).await.unwrap();
    assert_eq!(audit.len(), 2);
    assert_eq!(audit[1].entry.outcome, AuditOutcome::Done);
    assert_eq!(
        audit[1].entry.message,
        "exit 3, 7 bytes of output, 6 of error output"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_limit_ends_the_call_with_a_clear_result() {
    let Some((_dir, core, store)) = fixture().await else {
        return;
    };
    let small = CommandLimits {
        output_bytes: 1000,
        timeout: Duration::from_secs(30),
    };
    let long = core
        .agent_run_command(
            &store,
            "test-agent",
            target(),
            "head -c 100000 /dev/zero | tr '\\0' 'x'",
            small,
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap();
    assert_eq!(long.stdout.len(), 1000);
    assert!(long.truncated);
    let quick = CommandLimits {
        output_bytes: 1000,
        timeout: Duration::from_secs(1),
    };
    let started = std::time::Instant::now();
    let slow = core
        .agent_run_command(
            &store,
            "test-agent",
            target(),
            "echo started; sleep 30",
            quick,
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
    assert!(slow.timed_out);
    assert_eq!(String::from_utf8_lossy(&slow.stdout), "started\n");
    assert_eq!(slow.exit, CommandExit::Unknown);
    let audit = store.audit(10).await.unwrap();
    assert!(
        audit[0].entry.message.contains("timed out"),
        "{:?}",
        audit[0].entry
    );
    assert!(
        audit[1].entry.message.contains("cut at the limit"),
        "{:?}",
        audit[1].entry
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_agents_may_not_use_is_never_reached() {
    let Some((_dir, core, store)) = fixture().await else {
        return;
    };
    let hidden = core
        .agent_run_command(
            &store,
            "test-agent",
            ConnectionKey::personal(ConnectionId::new("hidden")),
            "id",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await;
    assert!(
        matches!(hidden, Err(AgentError::NotVisible { .. })),
        "{hidden:?}"
    );
    assert_eq!(
        store.audit(1).await.unwrap()[0].entry.outcome,
        AuditOutcome::Refused
    );
}

/// MCP threat model: an agent's command is not a session. No session opens, so no view shows
/// it, nobody types into it, and it cannot be in an input group (ADR-009): there is no session
/// for a group to hold. And no input reaches it: it reads end of input at once.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_command_is_no_session_and_reads_no_input() {
    let Some((_dir, core, store)) = fixture().await else {
        return;
    };
    let mut events = core.subscribe();
    let output = core
        .agent_run_command(
            &store,
            "test-agent",
            target(),
            "cat; echo end-of-input",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "end-of-input\n");
    assert!(core.sessions().is_empty(), "{:?}", core.sessions());
    let heard = tokio::time::timeout(std::time::Duration::from_millis(300), events.recv()).await;
    assert!(heard.is_err(), "the core announced something: {heard:?}");
}
