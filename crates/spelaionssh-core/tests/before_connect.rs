//! A tool of the person's that runs before a session connects (SSH-129, ADR-018), against
//! testing/docker's target: the session waits for the tool, then connects; a tool that fails or
//! runs out of time stops the connection, with its output in the terminal and never in the
//! session's log; a team folder's first ask is put to the person, and only a yes is kept; an
//! agent's call to such a server is refused, and audited. Without testing/docker's variables a
//! test says it was skipped, and skipped is not tested (the agent's refusal needs no server).
//!
//! The stand-in tool is this test binary itself, run with an exact filter that runs only
//! [`stand_in_before`].

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::{
    AGENTS_FILE, BEFORE_CONNECT_FILE, ConnectionId, FolderRoot, LogFormat, SessionLogSettings,
    team_folder_root,
};
use spelaionssh_core::agents::{AgentCall, AgentError, AuditLog, Audited, Capability};
use spelaionssh_core::{
    BeforeConnectProblem, Config, ConnectStage, ConnectionKey, Core, CoreEvent, FailureKind,
    HostInfo, Interaction, KnownHosts, NonInteractive, OutputBatch, Secret, SecretRequest,
    SessionId, SessionState, TerminalSize, ToolBeforeConnecting, ViewGone, ViewSink,
};
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome};
use spelaionssh_testing as env;
use tokio::sync::mpsc;

use passwords::Saved;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize {
    cols: 100,
    rows: 24,
};

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// The stand-in tool: run only through the tests' arguments (`stand_in_before <mode> <host>
/// <out>`), never on its own. `ok` says so, writes `up <host>` to `out` and ends well; `fail`
/// says why on its standard error and ends with status 4; `slow` sleeps past any limit.
#[test]
#[ignore = "the stand-in program of the before-connect tests, run by them"]
fn stand_in_before() {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|arg| arg == "stand_in_before") else {
        return;
    };
    let (Some(mode), Some(host), Some(out)) =
        (args.get(at + 1), args.get(at + 2), args.get(at + 3))
    else {
        return;
    };
    match mode.as_str() {
        "ok" => {
            std::thread::sleep(Duration::from_millis(500));
            println!("vpn is up for {host}");
            std::io::stdout().flush().unwrap();
            std::fs::write(out, format!("up {host}")).unwrap();
            std::process::exit(0);
        }
        "fail" => {
            eprintln!("no route to the vpn");
            std::io::stderr().flush().unwrap();
            std::process::exit(4);
        }
        "slow" => {
            println!("waiting for the vpn");
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(60));
            std::process::exit(0);
        }
        _ => std::process::exit(9),
    }
}

/// The person's tools: the stand-in in each mode, writing to `out`.
fn tools(personal: &Path, out: &Path) {
    let program = std::env::current_exe().unwrap();
    let mut text = String::from("schema_version = 1\n");
    for (name, mode, limit) in [
        ("vpn", "ok", 30),
        ("broken", "fail", 30),
        ("slow", "slow", 1),
    ] {
        text.push_str(&format!(
            "\n[[tool]]\nname = \"{name}\"\nprogram = '{}'\nargs = [\"stand_in_before\", \
             \"{mode}\", \"{{host}}\", '{}', \"--exact\", \"--include-ignored\", \"--quiet\", \
             \"--nocapture\"]\ntime_limit = {limit}\n",
            program.display(),
            out.display()
        ));
    }
    write(personal, "ssh/tools.toml", &text);
}

/// The target as a server's file says it, with `extra`.
fn server(target: &str, keys: &Path, extra: &str) -> String {
    let (host, port) = target.rsplit_once(':').unwrap();
    format!(
        "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n\
         auth = [\"key\"]\nidentity_file = '{}'\n{extra}",
        env::SSH_USER,
        keys.join("id_ed25519").display()
    )
}

fn known_hosts(root: &Path, target: &str, keys: &Path) -> PathBuf {
    let (host, port) = target.rsplit_once(':').unwrap();
    let host_key =
        std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub")).unwrap();
    let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
    write(
        root,
        "known_hosts",
        &format!("[{host}]:{port} {}\n", typed.join(" ")),
    )
}

fn core(config: Config, known: PathBuf, root: &Path) -> Core {
    Core::new(
        config,
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: root.join("app_known_hosts"),
        },
    )
}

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

/// How a session went: the states it passed through, in order, and what its terminal showed.
struct Went {
    session: SessionId,
    states: Vec<SessionState>,
    text: String,
    /// Whether the tool's file was there when the session first moved past the tool.
    out_there_when_moving_on: Option<bool>,
}

/// Opens `key`, and follows it until it is connected or failed. With `then_type`, once
/// connected it types that line and waits for `then_wait` in the terminal.
async fn open(
    core: &Core,
    key: &ConnectionKey,
    interaction: Arc<dyn Interaction>,
    out: &Path,
    then: Option<(&str, &str)>,
) -> Went {
    let mut events = core.subscribe();
    let session = core
        .open(key, SIZE, interaction)
        .await
        .expect("it resolves");
    let opened = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .expect("listed")
        .state;
    let (sender, mut received) = mpsc::unbounded_channel();
    core.attach(session, Arc::new(Output(sender)))
        .expect("the session exists");
    let mut went = Went {
        session,
        states: vec![opened],
        text: String::new(),
        out_there_when_moving_on: None,
    };
    let done = tokio::time::timeout(LIMIT, async {
        let mut typed = false;
        loop {
            tokio::select! {
                Some(bytes) = received.recv() => {
                    went.text.push_str(&String::from_utf8_lossy(&bytes));
                    if let Some((_, wait)) = then
                        && typed
                        && went.text.contains(wait)
                    {
                        return;
                    }
                }
                Some(event) = events.recv() => {
                    let CoreEvent::SessionChanged { session: id, state } = event else { continue };
                    if id != session {
                        continue;
                    }
                    let moving_on = matches!(
                        &state,
                        SessionState::Connecting { stage }
                            if !matches!(stage, ConnectStage::BeforeConnect { .. })
                    );
                    if moving_on && went.out_there_when_moving_on.is_none() {
                        went.out_there_when_moving_on = Some(out.exists());
                    }
                    went.states.push(state.clone());
                    match state {
                        SessionState::Connected => match then {
                            Some((line, _)) => {
                                core.write(session, format!("{line}\r").into_bytes(), spelaionssh_core::InputOrigin::CommandBar);
                                typed = true;
                            }
                            None => return,
                        },
                        SessionState::Failed { .. } => return,
                        _ => {}
                    }
                }
            }
        }
    })
    .await;
    assert!(
        done.is_ok(),
        "in time; went {:?}, {:?}",
        went.states,
        went.text
    );
    // What the terminal still shows arrives a moment after the state.
    tokio::time::sleep(Duration::from_millis(200)).await;
    while let Ok(bytes) = received.try_recv() {
        went.text.push_str(&String::from_utf8_lossy(&bytes));
    }
    went
}

/// Closes `session` and waits until it is gone: by then it has let go of its connection
/// (ADR-021). A session of the same server opened sooner may find the connection still up, and
/// then the tool does not run again (SSH-180).
async fn close(core: &Core, session: SessionId) {
    let mut events = core.subscribe();
    core.close(session);
    tokio::time::timeout(LIMIT, async {
        while events.recv().await != Some(CoreEvent::SessionRemoved { session }) {}
    })
    .await
    .expect("the session was removed");
}

fn failure(went: &Went) -> (ConnectStage, FailureKind, String) {
    match went.states.last() {
        Some(SessionState::Failed { failure }) => (
            failure.stage.clone(),
            failure.kind.clone(),
            failure.message.to_string(),
        ),
        other => panic!("not failed: {other:?}, {:?}", went.states),
    }
}

/// The session waits for the tool, shows its output, and only then connects; its `{host}` is
/// the server's. Nothing of the tool reaches the session's log. A tool that fails stops the
/// connection with its output; one that runs out of time is stopped, and stops it too.
#[tokio::test(flavor = "multi_thread")]
async fn the_session_waits_for_the_tool_and_a_failing_or_slow_one_stops_it() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let out = root.join("vpn.txt");
    tools(root, &out);
    for (id, tool) in [("waits", "vpn"), ("fails", "broken"), ("slow", "slow")] {
        write(
            root,
            &format!("servers/{id}.toml"),
            &server(
                &target,
                &keys,
                &format!("before_connect = \"{tool}\"\n[session]\nlog = true\n"),
            ),
        );
    }
    let logs = root.join("logs");
    let config = Config::load(root, &[]).with_session_log(SessionLogSettings {
        every_session: false,
        directory: logs.display().to_string(),
        file_name: "{name}.log".into(),
        format: LogFormat::Text,
    });
    let core = core(config, known_hosts(root, &target, &keys), root);
    let (host, _) = target.rsplit_once(':').unwrap();

    let key = ConnectionKey::personal(ConnectionId::new("waits"));
    let went = open(
        &core,
        &key,
        Arc::new(NonInteractive),
        &out,
        Some(("echo server-$((40+2))", "server-42")),
    )
    .await;
    assert_eq!(
        went.states[0],
        SessionState::Connecting {
            stage: ConnectStage::BeforeConnect { tool: "vpn".into() }
        },
        "it opens running the tool: {:?}",
        went.states
    );
    assert_eq!(
        went.out_there_when_moving_on,
        Some(true),
        "the route started only after the tool ended: {:?}",
        went.states
    );
    assert!(went.states.contains(&SessionState::Connected));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), format!("up {host}"));
    assert!(
        went.text.contains(&format!("vpn is up for {host}")),
        "its output is shown: {:?}",
        went.text
    );
    core.close(went.session);
    let log = logs.join("waits.log");
    let logged = tokio::time::timeout(LIMIT, async {
        loop {
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            if text.contains("server-42") {
                return text;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the session's log");
    assert!(
        !logged.contains("vpn is up"),
        "the tool's output is shown, never logged: {logged}"
    );

    std::fs::remove_file(&out).unwrap();
    let key = ConnectionKey::personal(ConnectionId::new("fails"));
    let went = open(&core, &key, Arc::new(NonInteractive), &out, None).await;
    let (stage, kind, message) = failure(&went);
    assert_eq!(
        stage,
        ConnectStage::BeforeConnect {
            tool: "broken".into()
        }
    );
    assert_eq!(
        kind,
        FailureKind::BeforeConnect {
            tool: "broken".into(),
            problem: BeforeConnectProblem::Exited { code: 4 },
        }
    );
    assert!(message.contains("exit status 4"), "{message}");
    assert!(went.text.contains("no route to the vpn"), "{:?}", went.text);
    assert_eq!(
        went.out_there_when_moving_on, None,
        "it never moved on to the route: {:?}",
        went.states
    );
    core.close(went.session);

    let key = ConnectionKey::personal(ConnectionId::new("slow"));
    let started = std::time::Instant::now();
    let went = open(&core, &key, Arc::new(NonInteractive), &out, None).await;
    let (_, kind, message) = failure(&went);
    assert_eq!(
        kind,
        FailureKind::BeforeConnect {
            tool: "slow".into(),
            problem: BeforeConnectProblem::TimedOut { seconds: 1 },
        }
    );
    assert!(message.contains("did not end within 1 s"), "{message}");
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "stopped at its limit"
    );
    assert!(went.text.contains("waiting for the vpn"), "{:?}", went.text);
    assert_eq!(went.out_there_when_moving_on, None);
    core.close(went.session);
}

/// Answers the team folder's question as told, and counts how often it is asked.
struct Person {
    yes: bool,
    asked: AtomicUsize,
    seen: Mutex<Vec<ToolBeforeConnecting>>,
}

#[async_trait]
impl Interaction for Person {
    async fn confirm_unknown_host(&self, _: &HostInfo) -> bool {
        false
    }
    async fn ask_secret(&self, _: &SecretRequest) -> Option<Secret> {
        None
    }
    async fn confirm_tool_before_connecting(&self, request: &ToolBeforeConnecting) -> bool {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.seen.lock().unwrap().push(request.clone());
        self.yes
    }
}

fn person(yes: bool) -> Arc<Person> {
    Arc::new(Person {
        yes,
        asked: AtomicUsize::new(0),
        seen: Mutex::new(Vec::new()),
    })
}

/// A team folder's first ask to run the person's tool is put to the person: a no stops the
/// connection and is not kept; a yes runs it, is kept in the person's folder, and is not asked
/// again. With nobody to ask (the command line, the MCP server), it is a no.
#[tokio::test(flavor = "multi_thread")]
async fn a_team_folders_first_use_asks_and_only_a_yes_is_kept() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let personal = spelaionssh_testing::folder();
    let team = spelaionssh_testing::folder();
    let out = personal.path().join("vpn.txt");
    tools(personal.path(), &out);
    write(
        team.path(),
        ".spelaion/servers/web.toml",
        &server(&target, &keys, "before_connect = \"vpn\"\n"),
    );
    let root: FolderRoot = team_folder_root(team.path()).unwrap();
    Config::load(personal.path(), std::slice::from_ref(&root))
        .trust_folder(&root, &mut Saved::default())
        .unwrap();
    let core = core(
        Config::load(personal.path(), std::slice::from_ref(&root)),
        known_hosts(personal.path(), &target, &keys),
        personal.path(),
    );
    let key = ConnectionKey::in_folder(root.clone(), ConnectionId::new("web"));
    let answers = personal.path().join(BEFORE_CONNECT_FILE);

    // Nobody to ask: a no.
    let went = open(&core, &key, Arc::new(NonInteractive), &out, None).await;
    let (_, kind, message) = failure(&went);
    assert_eq!(kind, FailureKind::Cancelled);
    assert!(message.contains("was not let"), "{message}");
    assert!(!out.exists(), "the tool never ran");
    core.close(went.session);

    // The person says no: not run, not kept.
    let no = person(false);
    let went = open(&core, &key, no.clone(), &out, None).await;
    assert_eq!(failure(&went).1, FailureKind::Cancelled);
    assert_eq!(no.asked.load(Ordering::SeqCst), 1);
    let seen = no.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.tool, "vpn");
    assert_eq!(seen.folder, root.as_path());
    assert!(
        seen.program.ends_with(
            std::env::current_exe()
                .unwrap()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
        )
    );
    assert!(!out.exists());
    assert!(!answers.exists(), "a no is not kept");
    core.close(went.session);

    // Yes: it runs, the yes is kept, and the next connection does not ask.
    let yes = person(true);
    let went = open(&core, &key, yes.clone(), &out, None).await;
    assert!(
        went.states.contains(&SessionState::Connected),
        "{:?}",
        went.states
    );
    assert!(out.exists());
    assert_eq!(yes.asked.load(Ordering::SeqCst), 1);
    let kept = std::fs::read_to_string(&answers).unwrap();
    assert!(kept.contains("tool = \"vpn\""), "{kept}");
    close(&core, went.session).await;

    let again = person(false);
    std::fs::remove_file(&out).unwrap();
    let went = open(&core, &key, again.clone(), &out, None).await;
    assert!(
        went.states.contains(&SessionState::Connected),
        "{:?}",
        went.states
    );
    assert!(out.exists(), "it ran again, without asking");
    assert_eq!(again.asked.load(Ordering::SeqCst), 0);
    core.close(went.session);
}

#[derive(Default)]
struct Audit(Mutex<Vec<AuditEntry>>);

#[async_trait]
impl AuditLog for Audit {
    async fn append(&self, entry: AuditEntry) -> Result<(), String> {
        self.0.lock().unwrap().push(entry);
        Ok(())
    }
}

#[derive(Debug)]
struct Nothing;

impl Audited for Nothing {
    fn audit_message(&self) -> String {
        String::new()
    }
}

/// An agent's call to a server that runs a tool before connecting is refused, saying why, and
/// audited; the tool never runs. Needs no server: nothing connects.
#[tokio::test]
async fn an_agents_call_to_such_a_server_is_refused_and_audited() {
    let dir = spelaionssh_testing::folder();
    let out = dir.path().join("vpn.txt");
    tools(dir.path(), &out);
    write(
        dir.path(),
        "servers/lab.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nbefore_connect = \"vpn\"\n",
    );
    write(
        dir.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"lab\"\nrun_commands = true\n",
    );
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("known_hosts"),
        },
    );
    let audit = Audit::default();
    let call = AgentCall {
        client: "test-agent 1.0".into(),
        connection: ConnectionKey::personal(ConnectionId::new("lab")),
        capability: Capability::RunCommands,
        action: AuditAction::RunCommand,
        request: "uptime".into(),
    };
    let result = core
        .agent_call(&audit, call, |_| async {
            panic!("an agent's call never reaches the server");
            #[allow(unreachable_code)]
            Ok::<Nothing, String>(Nothing)
        })
        .await;
    let Err(refused) = result else {
        panic!("refused");
    };
    assert!(
        matches!(&refused, AgentError::RunsBeforeConnecting { tool, .. } if tool == "vpn"),
        "{refused:?}"
    );
    assert!(
        refused.to_string().contains("agents cannot use it"),
        "{refused}"
    );
    let entries = audit.0.lock().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].outcome, AuditOutcome::Refused);
    assert!(!out.exists(), "the tool never ran");
}
