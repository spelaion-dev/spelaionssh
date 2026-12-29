//! Agents' shells of their own (ADR-028, SSH-216), against testing/docker's target: each test
//! tries to get around one rule. Without testing/docker's variables each test says it was
//! skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use spelaion_transport::NonInteractive;
use spelaionssh_config::{AGENTS_FILE, ConnectionId};
use spelaionssh_core::agent_shells::{ShellLimits, WaitFor, Waited};
use spelaionssh_core::agents::{AgentError, CommandLimits};
use spelaionssh_core::session::TerminalSize;
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts};
use spelaionssh_store::{AuditAction, AuditOutcome, FILE_NAME, Store};
use spelaionssh_testing as env;

const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn host_key(keys: &Path, server: &str) -> String {
    let path = keys
        .join("hostkeys")
        .join(server)
        .join("ssh_host_ed25519_key.pub");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut fields = text.split_whitespace();
    format!("{} {}", fields.next().unwrap(), fields.next().unwrap())
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

/// Every `[session]` setting the person may give a server, each turned on: none of them may
/// reach an agent's shell.
const EVERY_SESSION_SETTING: &str = "\n[session]\nagent_forwarding = true\nx11 = true\n\
    login_commands = [\"echo LOGIN-COMMAND-$$((6*7))\"]\n\
    command = '''echo COMMAND-$$((6*7)); exec sh'''\n\
    start_directory = \"/tmp\"\n\
    env = { SPELAION_SHELL_TEST = \"from-the-session\" }\n\n\
    [[forwards]]\ntype = \"dynamic\"\nport = 0\nwith_session = true\n";

struct Fixture {
    dir: spelaionssh_testing::Folder,
    core: Core,
    store: Store,
    keys: std::path::PathBuf,
    target: (String, u16),
}

/// A personal folder with servers on the target, each with every `[session]` setting on:
/// `web`, `db` and `cache` with interactive shells, `runs` with run commands only, and
/// `hidden` with nothing. `agents` is the file of agent access.
async fn fixture_with(agents: &str) -> Option<Fixture> {
    let target = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    let dir = spelaionssh_testing::folder();
    let (host, port) = target.rsplit_once(':').unwrap();
    let port: u16 = port.parse().unwrap();
    for id in ["web", "db", "cache", "runs", "hidden"] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\n{EVERY_SESSION_SETTING}",
                env::SSH_USER,
                keys.join("id_ed25519").display(),
            ),
        );
    }
    write(
        dir.path(),
        "servers/router.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"127.0.0.1\"\nport = 24230\n",
    );
    write(dir.path(), AGENTS_FILE, agents);
    std::fs::write(
        dir.path().join("known_hosts"),
        format!("[{host}]:{port} {}\n", host_key(&keys, "target")),
    )
    .unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("known_hosts"),
        },
    );
    let store = Store::open(dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    Some(Fixture {
        dir,
        core,
        store,
        keys,
        target: (host.to_owned(), port),
    })
}

const AGENTS: &str = "schema_version = 1\n\n\
    [[access]]\nserver = \"web\"\ninteractive_shells = true\nrun_commands = true\n\n\
    [[access]]\nserver = \"db\"\ninteractive_shells = true\n\n\
    [[access]]\nserver = \"cache\"\ninteractive_shells = true\n\n\
    [[access]]\nserver = \"runs\"\nrun_commands = true\n\n\
    [[access]]\nserver = \"runs\"\ncontainers = true\nrun_commands = true\n\n\
    [[access]]\nserver = \"router\"\ninteractive_shells = true\n";

async fn fixture() -> Option<Fixture> {
    fixture_with(AGENTS).await
}

const CLIENT: &str = "test-agent";

/// The screen once it holds `text`.
async fn screen_with(fixture: &Fixture, shell: &str, text: &str) -> String {
    let read = fixture
        .core
        .agent_read_screen(
            &fixture.store,
            CLIENT,
            shell,
            WaitFor::Text(text.to_owned()),
            Duration::from_secs(20),
        )
        .await
        .unwrap();
    let screen = read.lines.join("\n");
    assert_eq!(read.waited, Waited::TextFound, "{screen}");
    screen
}

/// Types `line` and Enter.
async fn type_line(fixture: &Fixture, shell: &str, line: &str) {
    fixture
        .core
        .agent_send_input(
            &fixture.store,
            CLIENT,
            shell,
            &format!("{line}\n"),
            &[],
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap();
}

async fn quiet(fixture: &Fixture, shell: &str) -> String {
    fixture
        .core
        .agent_read_screen(
            &fixture.store,
            CLIENT,
            shell,
            WaitFor::Quiet,
            Duration::from_secs(10),
        )
        .await
        .unwrap()
        .lines
        .join("\n")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_is_typed_into_and_read_and_no_session_setting_reaches_it() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let opened = fixture
        .core
        .agent_open_shell(&fixture.store, CLIENT, key("web"))
        .await
        .unwrap();
    let shell = opened.shell.to_string();
    assert_eq!(shell, "shell-1");
    quiet(&fixture, &shell).await;
    type_line(
        &fixture,
        &shell,
        "echo \"[A=$SSH_AUTH_SOCK][D=$DISPLAY][E=$SPELAION_SHELL_TEST][T=$TERM]\"; pwd; \
         stty size; echo END-$((6*7))",
    )
    .await;
    let screen = screen_with(&fixture, &shell, "END-42").await;
    // No agent forwarding, no X11, no variable of the session, the fixed terminal type.
    assert!(
        screen.contains("[A=][D=][E=][T=xterm-256color]"),
        "{screen}"
    );
    // The account's login directory, not `start_directory`; 120 by 40.
    assert!(
        screen.contains(&format!("/home/{}", env::SSH_USER)),
        "{screen}"
    );
    assert!(!screen.contains("\n/tmp"), "{screen}");
    assert!(screen.contains("40 120"), "{screen}");
    // Neither the login commands nor the session's command ran.
    assert!(!screen.contains("LOGIN-COMMAND-42"), "{screen}");
    assert!(!screen.contains("COMMAND-42"), "{screen}");
    // No forward started with it.
    assert!(fixture.core.forwards().list().is_empty());
    // It is no session of the person's.
    assert!(fixture.core.sessions().is_empty());
    let read = fixture
        .core
        .agent_read_screen(
            &fixture.store,
            CLIENT,
            &shell,
            WaitFor::Nothing,
            Duration::ZERO,
        )
        .await
        .unwrap();
    assert_eq!(read.lines.len(), 40);
    assert!(!read.alternate_screen);
    fixture
        .core
        .agent_close_shell(&fixture.store, CLIENT, &shell)
        .await
        .unwrap();
    let after = fixture
        .core
        .agent_read_screen(
            &fixture.store,
            CLIENT,
            &shell,
            WaitFor::Nothing,
            Duration::ZERO,
        )
        .await
        .unwrap_err();
    assert!(matches!(after, AgentError::ShellEnded { .. }), "{after}");
    // Every call is in the audit, with its server, and no screen in it.
    let audit = fixture.store.audit(50).await.unwrap();
    let actions: Vec<AuditAction> = audit.iter().map(|record| record.entry.action).collect();
    for action in [
        AuditAction::OpenShell,
        AuditAction::SendInput,
        AuditAction::ReadScreen,
        AuditAction::CloseShell,
    ] {
        assert!(actions.contains(&action), "{action:?} in {actions:?}");
    }
    for record in &audit {
        assert!(!record.entry.message.contains("END-42"), "{record:?}");
        assert!(!record.entry.message.contains("/home"), "{record:?}");
    }
    let refused = audit
        .iter()
        .find(|record| record.entry.outcome == AuditOutcome::Refused)
        .expect("the read after closing is refused and audited");
    assert_eq!(refused.entry.action, AuditAction::ReadScreen);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_server_a_container_or_a_telnet_device_gets_no_shell() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let core = &fixture.core;
    // Run commands does not give a shell.
    let runs = core
        .agent_open_shell(&fixture.store, CLIENT, key("runs"))
        .await
        .unwrap_err();
    assert!(
        matches!(&runs, AgentError::NotGranted { capability, .. } if *capability == "interactive shells"),
        "{runs}"
    );
    // A shell does not give run commands.
    let db = core
        .agent_run_command(
            &fixture.store,
            CLIENT,
            key("db"),
            "true",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap_err();
    assert!(matches!(db, AgentError::NotGranted { .. }), "{db}");
    // A server agents may not use, and one that does not exist, read alike.
    let hidden = core
        .agent_open_shell(&fixture.store, CLIENT, key("hidden"))
        .await
        .unwrap_err();
    let missing = core
        .agent_open_shell(&fixture.store, CLIENT, key("nowhere"))
        .await
        .unwrap_err();
    assert!(matches!(hidden, AgentError::NotVisible { .. }), "{hidden}");
    assert_eq!(
        hidden.to_string().replace("hidden", "X"),
        missing.to_string().replace("nowhere", "X")
    );
    // A Telnet device gets no shell, even turned on.
    let router = core
        .agent_open_shell(&fixture.store, CLIENT, key("router"))
        .await
        .unwrap_err();
    assert!(router.to_string().contains("SSH only"), "{router}");
    // A server's id spelled another way names nothing.
    for other in ["Web", "./web", "web ", "web.toml"] {
        let refused = core
            .agent_open_shell(&fixture.store, CLIENT, key(other))
            .await
            .unwrap_err();
        assert!(matches!(refused, AgentError::NotVisible { .. }), "{other}");
    }
    // Nothing opened, and every refusal audited.
    let audit = fixture.store.audit(50).await.unwrap();
    assert!(
        audit
            .iter()
            .filter(|record| record.entry.action == AuditAction::OpenShell)
            .all(|record| record.entry.outcome != AuditOutcome::Done)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_containers_or_a_clusters_entry_cannot_turn_shells_on() {
    let Some(fixture) = fixture_with(
        "schema_version = 1\n\n[[access]]\nserver = \"web\"\ninteractive_shells = true\n\n\
         [[access]]\nserver = \"runs\"\ncontainers = true\ninteractive_shells = true\n",
    )
    .await
    else {
        return;
    };
    // The file does not load: no agent gets anything, the server's shells included.
    let refused = fixture
        .core
        .agent_open_shell(&fixture.store, CLIENT, key("web"))
        .await
        .unwrap_err();
    assert!(
        matches!(refused, AgentError::NotVisible { .. }),
        "{refused}"
    );
    assert!(
        fixture
            .core
            .agent_servers()
            .problem
            .is_some_and(|problem| problem.contains("interactive_shells"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_third_shell_on_a_server_and_a_fifth_in_all_are_refused() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let core = &fixture.core;
    let open = |id: &'static str| core.agent_open_shell(&fixture.store, CLIENT, key(id));
    open("web").await.unwrap();
    open("web").await.unwrap();
    let third = open("web").await.unwrap_err();
    assert!(
        matches!(third, AgentError::TooManyShellsHere { most: 2, .. }),
        "{third}"
    );
    open("db").await.unwrap();
    let fourth = open("cache").await.unwrap();
    let fifth = open("db").await.unwrap_err();
    assert!(
        matches!(fifth, AgentError::TooManyShells { most: 4 }),
        "{fifth}"
    );
    // Closing one makes room.
    core.agent_close_shell(&fixture.store, CLIENT, &fourth.shell.to_string())
        .await
        .unwrap();
    open("cache").await.unwrap();
    let audit = fixture.store.audit(50).await.unwrap();
    let refused = audit
        .iter()
        .filter(|record| {
            record.entry.action == AuditAction::OpenShell
                && record.entry.outcome == AuditOutcome::Refused
        })
        .count();
    assert_eq!(refused, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_raw_escape_or_a_control_character_is_refused_and_nothing_is_sent() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let core = &fixture.core;
    let shell = core
        .agent_open_shell(&fixture.store, CLIENT, key("web"))
        .await
        .unwrap()
        .shell
        .to_string();
    let before = quiet(&fixture, &shell).await;
    let attempts: [(&str, Vec<String>); 6] = [
        ("echo \x1b[31mred", vec![]),
        ("echo one\recho two", vec![]),
        ("\x03", vec![]),
        ("echo \u{9b}31m", vec![]),
        ("", vec!["\x1b[A".to_owned()]),
        ("echo fine", vec!["Enter".to_owned(), "Alt+F4".to_owned()]),
    ];
    for (text, keys) in &attempts {
        let refused = core
            .agent_send_input(
                &fixture.store,
                CLIENT,
                &shell,
                text,
                keys,
                spelaionssh_core::approval::Withdrawal::never(),
            )
            .await
            .unwrap_err();
        assert!(matches!(refused, AgentError::InputRefused(_)), "{refused}");
    }
    // Nothing reached the shell.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(quiet(&fixture, &shell).await, before);
    let audit = fixture.store.audit(50).await.unwrap();
    let refused: Vec<_> = audit
        .iter()
        .filter(|record| record.entry.action == AuditAction::SendInput)
        .collect();
    assert_eq!(refused.len(), attempts.len());
    for record in refused {
        assert_eq!(record.entry.outcome, AuditOutcome::Refused);
        // The size, never the text.
        assert!(!record.entry.request.contains("echo"), "{record:?}");
        assert!(record.entry.connection.is_some(), "{record:?}");
    }
    // The named keys reach the program as keys: Ctrl+C ends what runs. The program itself says that
    // it runs: a shell that has said so, and has not given the terminal to the program yet, keeps
    // the Ctrl+C until the program ends (SSH-426).
    type_line(
        &fixture,
        &shell,
        "sh -c 'echo SLEEPS-$((1+1)); exec sleep 300'",
    )
    .await;
    screen_with(&fixture, &shell, "SLEEPS-2").await;
    core.agent_send_input(
        &fixture.store,
        CLIENT,
        &shell,
        "",
        &["Ctrl+C".to_owned()],
        spelaionssh_core::approval::Withdrawal::never(),
    )
    .await
    .unwrap();
    type_line(&fixture, &shell, "echo AFTER-$((2+3))").await;
    screen_with(&fixture, &shell, "AFTER-5").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_typed_at_a_prompt_that_does_not_echo_is_never_in_the_audit() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let core = &fixture.core;
    let shell = core
        .agent_open_shell(&fixture.store, CLIENT, key("web"))
        .await
        .unwrap()
        .shell
        .to_string();
    quiet(&fixture, &shell).await;
    // A line that came back on the screen is kept.
    type_line(&fixture, &shell, "echo shown-on-screen").await;
    screen_with(&fixture, &shell, "\nshown-on-screen").await;
    // A prompt that does not echo: what is typed at it is not.
    type_line(
        &fixture,
        &shell,
        "stty -echo; printf 'Pass''word: '; read secret; stty echo; echo; echo got-${#secret}",
    )
    .await;
    screen_with(&fixture, &shell, "Password:").await;
    quiet(&fixture, &shell).await;
    let password = "hunter2-not-for-the-audit";
    type_line(&fixture, &shell, password).await;
    let screen = screen_with(&fixture, &shell, &format!("got-{}", password.len())).await;
    assert!(!screen.contains(password), "{screen}");
    // A full-screen program: doubt, not kept.
    type_line(&fixture, &shell, "vim -u NONE").await;
    let read = core
        .agent_read_screen(
            &fixture.store,
            CLIENT,
            &shell,
            WaitFor::Quiet,
            Duration::from_secs(10),
        )
        .await
        .unwrap();
    assert!(read.alternate_screen);
    core.agent_send_input(
        &fixture.store,
        CLIENT,
        &shell,
        "itext-in-vi-7",
        &["Escape".to_owned()],
        spelaionssh_core::approval::Withdrawal::never(),
    )
    .await
    .unwrap();
    core.agent_send_input(
        &fixture.store,
        CLIENT,
        &shell,
        ":q!\n",
        &[],
        spelaionssh_core::approval::Withdrawal::never(),
    )
    .await
    .unwrap();
    let audit = fixture.store.audit(100).await.unwrap();
    let all: String = audit
        .iter()
        .map(|record| format!("{} {}\n", record.entry.request, record.entry.message))
        .collect();
    assert!(all.contains("\"echo shown-on-screen\""), "{all}");
    assert!(!all.contains(password), "{all}");
    assert!(!all.contains("text-in-vi-7"), "{all}");
    assert!(all.contains("input not shown on the screen"), "{all}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_never_reaches_a_session_of_the_persons() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let core = &fixture.core;
    // The person has a session open on the same server.
    let session = core
        .open(&key("web"), SIZE, Arc::new(NonInteractive))
        .await
        .unwrap();
    let shell = core
        .agent_open_shell(&fixture.store, CLIENT, key("web"))
        .await
        .unwrap();
    // Its id, its number, any other spelling: none names it to an agent.
    let number = format!("{session:?}")
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>();
    for name in [
        number.clone(),
        format!("session-{number}"),
        format!("{session:?}"),
        "shell-0".to_owned(),
        "shell-99".to_owned(),
    ] {
        let read = core
            .agent_read_screen(
                &fixture.store,
                CLIENT,
                &name,
                WaitFor::Nothing,
                Duration::ZERO,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(read, AgentError::NoSuchShell { .. }),
            "{name}: {read}"
        );
        let typed = core
            .agent_send_input(
                &fixture.store,
                CLIENT,
                &name,
                "echo typed\n",
                &[],
                spelaionssh_core::approval::Withdrawal::never(),
            )
            .await
            .unwrap_err();
        assert!(matches!(typed, AgentError::NoSuchShell { .. }), "{name}");
    }
    // The person's sessions are the person's: the agent's shell is not among them.
    let sessions = core.sessions();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session, session);
    assert!(core.groups().is_empty());
    core.agent_close_shell(&fixture.store, CLIENT, &shell.shell.to_string())
        .await
        .unwrap();
    core.close(session);
}

/// A TCP relay to the target that the test can cut, the way a network dies.
struct Relay {
    port: u16,
    dead: Arc<std::sync::Mutex<Vec<Arc<AtomicBool>>>>,
}

impl Relay {
    async fn to(server: &(String, u16)) -> Relay {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let dead: Arc<std::sync::Mutex<Vec<Arc<AtomicBool>>>> = Arc::default();
        let target = format!("{}:{}", server.0, server.1);
        let connections = dead.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let Ok(server) = tokio::net::TcpStream::connect(&target).await else {
                    continue;
                };
                let cut = Arc::new(AtomicBool::new(false));
                connections.lock().unwrap().push(cut.clone());
                let (client_read, client_write) = client.into_split();
                let (server_read, server_write) = server.into_split();
                tokio::spawn(pump(client_read, server_write, cut.clone()));
                tokio::spawn(pump(server_read, client_write, cut));
            }
        });
        Relay { port, dead }
    }

    fn cut(&self) {
        for cut in self.dead.lock().unwrap().iter() {
            cut.store(true, Ordering::SeqCst);
        }
    }
}

async fn pump(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    dead: Arc<AtomicBool>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buffer = vec![0; 16 * 1024];
    loop {
        let read = match from.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        if dead.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        if to.write_all(&buffer[..read]).await.is_err() {
            break;
        }
    }
    let _ = to.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_connection_ends_its_shells_and_nothing_is_sent_again() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let relay = Relay::to(&fixture.target).await;
    let root = fixture.dir.path();
    write(
        root,
        "servers/far.toml",
        &format!(
            "schema_version = 1\nhost = \"127.0.0.1\"\nport = {}\nuser = \"{}\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\nkeepalive_interval = 1\nkeepalive_count = 2\n",
            relay.port,
            env::SSH_USER,
            fixture.keys.join("id_ed25519").display()
        ),
    );
    write(
        root,
        AGENTS_FILE,
        &format!("{AGENTS}\n[[access]]\nserver = \"far\"\ninteractive_shells = true\n"),
    );
    let known_hosts = root.join("known_hosts");
    let mut lines = std::fs::read_to_string(&known_hosts).unwrap();
    lines.push_str(&format!(
        "[127.0.0.1]:{} {}\n",
        relay.port,
        host_key(&fixture.keys, "target")
    ));
    std::fs::write(&known_hosts, lines).unwrap();
    fixture.core.reload(Config::load(root, &[]));
    let core = &fixture.core;
    let first = core
        .agent_open_shell(&fixture.store, CLIENT, key("far"))
        .await
        .unwrap()
        .shell
        .to_string();
    let second = core
        .agent_open_shell(&fixture.store, CLIENT, key("far"))
        .await
        .unwrap()
        .shell
        .to_string();
    quiet(&fixture, &first).await;
    type_line(&fixture, &first, "echo BEFORE-$((1+1))").await;
    screen_with(&fixture, &first, "BEFORE-2").await;

    // The network dies: both shells of the connection end, and say so.
    relay.cut();
    let mut ended = 0;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        ended = 0;
        for shell in [&first, &second] {
            let read = core
                .agent_read_screen(
                    &fixture.store,
                    CLIENT,
                    shell,
                    WaitFor::Nothing,
                    Duration::ZERO,
                )
                .await;
            if let Err(AgentError::ShellEnded { why, .. }) = read {
                assert!(why.contains("connection"), "{why}");
                ended += 1;
            }
        }
        if ended == 2 {
            break;
        }
    }
    assert_eq!(ended, 2, "both shells ended with their connection");
    // What the agent types now goes nowhere: refused, never kept for later.
    let typed = core
        .agent_send_input(
            &fixture.store,
            CLIENT,
            &first,
            "echo AGAIN-$((1+2))\n",
            &[],
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap_err();
    assert!(matches!(typed, AgentError::ShellEnded { .. }), "{typed}");
    // Nothing reconnects on its own; a new shell is a new login, with nothing sent again.
    let fresh = core
        .agent_open_shell(&fixture.store, CLIENT, key("far"))
        .await
        .unwrap()
        .shell
        .to_string();
    assert_ne!(fresh, first);
    let screen = quiet(&fixture, &fresh).await;
    assert!(!screen.contains("BEFORE"), "{screen}");
    assert!(!screen.contains("AGAIN"), "{screen}");
    type_line(&fixture, &fresh, "echo FRESH-$((2+2))").await;
    let screen = screen_with(&fixture, &fresh, "FRESH-4").await;
    assert!(!screen.contains("AGAIN-3"), "{screen}");
}

/// The client port of the connection a shell or a command is on.
fn client_port(text: &str) -> String {
    let at = text.find("C=").expect("the line printed");
    text[at + 2..]
        .split_whitespace()
        .nth(1)
        .expect("SSH_CLIENT's port")
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_shell_holds_its_connection_and_an_idle_one_is_closed() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let core = &fixture.core;
    core.set_agent_idle(Duration::from_millis(300));
    let shell = core
        .agent_open_shell(&fixture.store, CLIENT, key("web"))
        .await
        .unwrap()
        .shell
        .to_string();
    quiet(&fixture, &shell).await;
    type_line(
        &fixture,
        &shell,
        "echo \"C=$SSH_CLIENT\"; echo PORT-$((1+1))",
    )
    .await;
    let screen = screen_with(&fixture, &shell, "PORT-2").await;
    let shells_port = client_port(&screen.replace("C=$SSH_CLIENT", ""));
    // Past the kept connection's own idle time, with the shell open: the same connection.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let ran = core
        .agent_run_command(
            &fixture.store,
            CLIENT,
            key("web"),
            "echo \"C=$SSH_CLIENT\"",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap();
    assert_eq!(
        client_port(&String::from_utf8_lossy(&ran.stdout)),
        shells_port
    );
    // Once its last shell closed, the connection's idle time runs: a new login.
    core.agent_close_shell(&fixture.store, CLIENT, &shell)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let ran = core
        .agent_run_command(
            &fixture.store,
            CLIENT,
            key("web"),
            "echo \"C=$SSH_CLIENT\"",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap();
    assert_ne!(
        client_port(&String::from_utf8_lossy(&ran.stdout)),
        shells_port
    );

    // A shell nobody types into or reads is closed after the idle time, and says so.
    core.set_agent_shell_limits(ShellLimits {
        idle: Duration::from_secs(1),
        ..ShellLimits::default()
    });
    let idle = core
        .agent_open_shell(&fixture.store, CLIENT, key("web"))
        .await
        .unwrap()
        .shell
        .to_string();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let read = core
        .agent_read_screen(
            &fixture.store,
            CLIENT,
            &idle,
            WaitFor::Nothing,
            Duration::ZERO,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&read, AgentError::ShellEnded { why, .. } if why.contains("1 second")),
        "{read}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_whose_access_is_turned_off_is_refused_and_closed() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let core = &fixture.core;
    let shell = core
        .agent_open_shell(&fixture.store, CLIENT, key("db"))
        .await
        .unwrap()
        .shell
        .to_string();
    quiet(&fixture, &shell).await;
    // The person turns shells off for `db`.
    write(
        fixture.dir.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"db\"\nrun_commands = true\n",
    );
    core.reload(Config::load(fixture.dir.path(), &[]));
    let refused = core
        .agent_send_input(
            &fixture.store,
            CLIENT,
            &shell,
            "echo still\n",
            &[],
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(refused, AgentError::NotGranted { .. }),
        "{refused}"
    );
    // And it is closed: turned on again, the old shell is not back.
    write(fixture.dir.path(), AGENTS_FILE, AGENTS);
    core.reload(Config::load(fixture.dir.path(), &[]));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let gone = core
        .agent_read_screen(
            &fixture.store,
            CLIENT,
            &shell,
            WaitFor::Nothing,
            Duration::ZERO,
        )
        .await
        .unwrap_err();
    assert!(matches!(gone, AgentError::ShellEnded { .. }), "{gone}");
}

/// The next question of the app's endpoint, past the ends of earlier ones.
async fn asked(
    notices: &mut spelaionssh_core::approval::ApprovalNotices,
) -> spelaionssh_core::approval::ApprovalRequest {
    use spelaionssh_core::approval::ApprovalNotice;
    loop {
        match tokio::time::timeout(Duration::from_secs(20), notices.recv())
            .await
            .expect("a question within 20 s")
            .expect("the endpoint is open")
        {
            ApprovalNotice::Asked(request) => return *request,
            ApprovalNotice::Ended { .. } => {}
        }
    }
}

/// On a server where the person approves each call in the app (ADR-034), input is sent only
/// once approved, with the screen the person saw, and only while the screen is still that one;
/// a refused input never reaches the shell. A command approved runs and gives its output.
#[tokio::test(flavor = "multi_thread")]
async fn input_approved_in_the_app_holds_for_the_screen_the_person_saw() {
    use spelaionssh_core::approval::{ApprovalAnswer, ApprovalCall, ApprovalEndpoint, Withdrawal};
    let Some(fixture) = fixture_with(
        "schema_version = 1\n\n[[access]]\nserver = \"web\"\ninteractive_shells = true\n\
         run_commands = true\napprove_in_app = true\n",
    )
    .await
    else {
        return;
    };
    let fixture = Arc::new(fixture);
    let (endpoint, mut notices) = ApprovalEndpoint::open(fixture.dir.path()).unwrap();
    // Opening a shell and reading its screen are not asked.
    let shell = fixture
        .core
        .agent_open_shell(&fixture.store, CLIENT, key("web"))
        .await
        .unwrap()
        .shell
        .to_string();
    let before = quiet(&fixture, &shell).await;
    let send = |text: &'static str| {
        let fixture = fixture.clone();
        let shell = shell.clone();
        tokio::spawn(async move {
            fixture
                .core
                .agent_send_input(
                    &fixture.store,
                    CLIENT,
                    &shell,
                    text,
                    &["Enter".to_owned()],
                    Withdrawal::never(),
                )
                .await
        })
    };

    // Approved: the person saw the text, the key and the screen as read_screen gives it.
    let typed = send("echo approved-$((6*7))");
    let question = asked(&mut notices).await;
    match &question.call {
        ApprovalCall::SendInput {
            shell: asked_shell,
            text,
            keys,
            screen,
        } => {
            assert_eq!(asked_shell, &shell);
            assert_eq!(text, "echo approved-$((6*7))");
            assert_eq!(keys, &["Enter".to_owned()]);
            assert_eq!(screen.join("\n"), before);
        }
        other => panic!("expected an input, got {other:?}"),
    }
    endpoint
        .answer(&question.id, ApprovalAnswer::Approve)
        .unwrap();
    typed.await.unwrap().unwrap();
    screen_with(&fixture, &shell, "approved-42").await;

    // Refused: nothing of it reaches the shell.
    let typed = send("echo refused-$((6*7))");
    let question = asked(&mut notices).await;
    endpoint
        .answer(&question.id, ApprovalAnswer::Refuse)
        .unwrap();
    let refused = typed.await.unwrap().unwrap_err();
    assert!(
        matches!(refused, AgentError::NotApproved { .. }),
        "{refused}"
    );
    assert!(!quiet(&fixture, &shell).await.contains("refused"));

    // A screen that changes while the person reads it: approved, and not sent.
    let typed = send("for i in 1 2 3 4; do sleep 1; echo tick$i; done");
    endpoint
        .answer(&asked(&mut notices).await.id, ApprovalAnswer::Approve)
        .unwrap();
    typed.await.unwrap().unwrap();
    screen_with(&fixture, &shell, "tick1").await;
    let typed = send("echo late-$((6*7))");
    let question = asked(&mut notices).await;
    screen_with(&fixture, &shell, "tick3").await;
    endpoint
        .answer(&question.id, ApprovalAnswer::Approve)
        .unwrap();
    let changed = typed.await.unwrap().unwrap_err();
    assert!(changed.to_string().contains("screen changed"), "{changed}");
    let screen = screen_with(&fixture, &shell, "tick4").await;
    assert!(!screen.contains("late"), "{screen}");

    // A command approved runs, and its output comes back.
    let run = {
        let fixture = fixture.clone();
        tokio::spawn(async move {
            fixture
                .core
                .agent_run_command(
                    &fixture.store,
                    CLIENT,
                    key("web"),
                    "echo ran-$((6*7))",
                    CommandLimits::default(),
                    Withdrawal::never(),
                )
                .await
        })
    };
    let question = asked(&mut notices).await;
    endpoint
        .answer(&question.id, ApprovalAnswer::Approve)
        .unwrap();
    let output = run.await.unwrap().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ran-42");

    // The audit keeps each approval's answer and the input's size, never a text that did not
    // come back on the screen.
    let records = fixture.store.audit(100).await.unwrap();
    let approvals: Vec<_> = records
        .iter()
        .filter(|record| record.entry.action == AuditAction::ApproveInApp)
        .collect();
    assert_eq!(approvals.len(), 5);
    assert!(
        records
            .iter()
            .all(|record| !record.entry.request.contains("refused-")
                && !record.entry.message.contains("refused-")),
        "a refused input's text is in the audit"
    );
}
