//! A session's options (SSH-71, TERM-7) against testing/docker's target: environment
//! variables (one the server accepts, one its `AcceptEnv` refuses, said in a notice), a command
//! instead of the shell, the terminal type, and agent forwarding, off unless the server's file
//! turns it on, and then said. Without testing/docker's variables a test says it was skipped,
//! and skipped is not tested; the agent's part also needs `SPELAION_TEST_SSH_AGENT` (an agent
//! running here), as the transport's agent tests do.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::{
    Config, ConnectionKey, Core, CoreEvent, KnownHosts, NonInteractive, OutputBatch, SessionId,
    SessionNotice, SessionState, TerminalSize, ViewGone, ViewSink,
};
use spelaionssh_testing as env;
use tokio::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize {
    cols: 120,
    rows: 24,
};

/// What every session runs: the variables, the terminal type and whether an agent is there. In
/// the server's file each `$` is written `$$`, or the app would read it as one of its variables.
const PRINT: &str = r#"printf 'one=%s nope=%s term=%s sock=%s\n' "$SPELAION_ONE" "${NOT_ACCEPTED:-unset}" "$TERM" "${SSH_AUTH_SOCK:+set}"; ssh-add -l >/dev/null 2>&1; echo "agent=$?"; sleep 1"#;

struct Output(mpsc::UnboundedSender<Vec<u8>>);

impl ViewSink for Output {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        self.0.send(batch.bytes).map_err(|_| ViewGone)
    }
    fn state(&self, _: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
    fn screen(&self, _: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
}

fn core(root: &Path, keys: &Path, target: &str, extra: &str) -> Core {
    let (host, port) = target.rsplit_once(':').unwrap();
    std::fs::create_dir_all(root.join("servers")).unwrap();
    std::fs::write(
        root.join("servers/target.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n{extra}",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        ),
    )
    .unwrap();
    let host_key =
        std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub")).unwrap();
    let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
    let known = root.join("known_hosts");
    std::fs::write(&known, format!("[{host}]:{port} {}\n", typed.join(" "))).unwrap();
    Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: root.join("app_known_hosts"),
        },
    )
}

/// Opens the server, and returns what the session printed and the notices it announced.
async fn run(core: &Core) -> (String, Vec<SessionNotice>) {
    let mut events = core.subscribe();
    let key = ConnectionKey::personal(ConnectionId::new("target"));
    let session: SessionId = core
        .open(&key, SIZE, Arc::new(NonInteractive))
        .await
        .expect("the server resolves");
    let (sender, mut received) = mpsc::unbounded_channel();
    core.attach(session, Arc::new(Output(sender)))
        .expect("the session exists");
    let mut notices = Vec::new();
    let mut text = String::new();
    let done = tokio::time::timeout(LIMIT, async {
        loop {
            tokio::select! {
                Some(bytes) = received.recv() => {
                    text.push_str(&String::from_utf8_lossy(&bytes));
                    if let Some(at) = text.find("agent=")
                        && text[at + 6..].starts_with(|c: char| c.is_ascii_digit())
                    {
                        return;
                    }
                }
                Some(event) = events.recv() => match event {
                    CoreEvent::SessionNotices { session: id, notices: said } if id == session => {
                        notices = said;
                    }
                    CoreEvent::SessionChanged { session: id, state: SessionState::Failed { failure } } if id == session => {
                        panic!("the session failed: {failure:?}");
                    }
                    CoreEvent::SessionOpened { .. }
                    | CoreEvent::SessionChanged { .. }
                    | CoreEvent::SessionNotices { .. }
                    | CoreEvent::SessionOnConnection { .. }
                    | CoreEvent::SessionRemoved { .. }
                    | CoreEvent::LegacyAlgorithms { .. }
                    | CoreEvent::KeyExchanges { .. }
                    | CoreEvent::GroupChanged { .. }
                    | CoreEvent::SecretNotSaved { .. }
                    | CoreEvent::HostKeyOffers { .. }
                    | CoreEvent::ServerFigures { .. }
                    | CoreEvent::SessionLogFailed { .. }
                    | CoreEvent::SessionLog { .. } => {}
                },
            }
        }
    })
    .await;
    assert!(done.is_ok(), "the command's output in time; got {text:?}");
    // The notices are announced before the terminal opens, so before any output: when the
    // output is read first, they are already waiting among the events.
    while let Some(event) = events.try_recv() {
        if let CoreEvent::SessionNotices {
            session: id,
            notices: said,
        } = event
            && id == session
        {
            notices = said;
        }
    }
    // The notices are also in the session's summary, for a window that comes later.
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .expect("listed");
    assert_eq!(summary.notices, notices);
    core.close(session);
    (text, notices)
}

/// The variables the server accepts are set and the others said; the command runs instead of
/// the shell, in a terminal of the type the file says; no agent reaches the server unless the
/// file turns it on.
#[tokio::test(flavor = "multi_thread")]
async fn env_command_and_terminal_type_and_no_agent_by_default() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let print = PRINT.replace('$', "$$");
    let core = core(
        dir.path(),
        &keys,
        &target,
        &format!(
            "[terminal]\ntype = \"vt220\"\n\n[session]\ncommand = '''{print}'''\n\
             env = {{ SPELAION_ONE = \"uno\", NOT_ACCEPTED = \"x\" }}\n"
        ),
    );
    let (text, notices) = run(&core).await;
    assert!(
        text.contains("one=uno nope=unset term=vt220 sock="),
        "{text:?}"
    );
    assert!(!text.contains("sock=set"), "no agent socket: {text:?}");
    assert!(text.contains("agent=2"), "no agent reached: {text:?}");
    assert_eq!(
        notices,
        [SessionNotice::EnvRefused {
            names: vec!["NOT_ACCEPTED".into()]
        }],
        "the refused variable is said, and nothing about an agent"
    );
}

/// With `agent_forwarding = true` the server reaches the agent running here, and the session
/// says so.
#[tokio::test(flavor = "multi_thread")]
async fn agent_forwarding_reaches_the_agent_and_says_so() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    if std::env::var("SPELAION_TEST_SSH_AGENT").is_err() {
        eprintln!("SPELAION_TEST_SSH_AGENT not set: test skipped");
        return;
    }
    let dir = spelaionssh_testing::folder();
    let print = PRINT.replace('$', "$$");
    let core = core(
        dir.path(),
        &keys,
        &target,
        &format!("[session]\ncommand = '''{print}'''\nagent_forwarding = true\n"),
    );
    let (text, notices) = run(&core).await;
    assert!(text.contains("sock=set"), "{text:?}");
    // 0: it lists keys; 1: it holds none. Either way it answered (2 is no agent).
    assert!(
        text.contains("agent=0") || text.contains("agent=1"),
        "{text:?}"
    );
    assert_eq!(notices, [SessionNotice::AgentForwarded]);
}
