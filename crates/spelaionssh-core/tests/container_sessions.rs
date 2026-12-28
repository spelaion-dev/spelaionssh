//! A container's shell and logs as sessions (SSH-94, CONT-2, CONT-3, ADR-015) against
//! testing/docker's `dockerhost`, reached through both bastions: bastion1 → bastion2 →
//! dockerhost, on exec channels of that one connection. Its containers: `app` (a `sleep`) and
//! `talker` (a numbered line every second). Without the variables the tests say they were
//! skipped.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use spelaionssh_config::ConnectionId;
use spelaionssh_core::containers::{
    ContainerAction, ContainerEngine, ContainerSession, ContainerTarget, HostContainers,
};
use spelaionssh_core::{
    Config, ConnectionKey, Core, DisconnectReason, InputOrigin, KnownHosts, NonInteractive,
    OutputBatch, SessionId, SessionKind, SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// A view that keeps what it got, acknowledging it; one that answers also says where its
/// cursor is the moment it is asked, as xterm.js does.
#[derive(Default)]
struct Seen {
    bytes: Mutex<Vec<u8>>,
    states: Mutex<Vec<SessionState>>,
    core: Mutex<Option<(Core, ViewId, SessionId)>>,
    answers: bool,
    /// When each batch arrived, with where it ends in `bytes`.
    arrivals: Mutex<Vec<(Instant, usize)>>,
}

struct Sink(Arc<Seen>);

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        let asks = batch.bytes.windows(4).any(|window| window == b"\x1b[6n");
        {
            let mut bytes = self.0.bytes.lock().unwrap();
            bytes.extend(batch.bytes);
            let arrived = (Instant::now(), bytes.len());
            self.0.arrivals.lock().unwrap().push(arrived);
        }
        if let Some((core, view, session)) = self.0.core.lock().unwrap().as_ref() {
            core.acknowledge(*view, end);
            if self.0.answers && asks {
                core.write(*session, b"\x1b[1;5R".to_vec(), InputOrigin::View(*view));
            }
        }
        Ok(())
    }
    fn screen(&self, drawing: Vec<u8>) -> Result<(), ViewGone> {
        self.0.bytes.lock().unwrap().extend(drawing);
        Ok(())
    }
    fn state(&self, state: &SessionState) -> Result<(), ViewGone> {
        self.0.states.lock().unwrap().push(state.clone());
        Ok(())
    }
}

struct View {
    seen: Arc<Seen>,
    id: ViewId,
}

impl View {
    fn attach(core: &Core, session: SessionId) -> View {
        View::attach_as(core, session, false)
    }

    /// A view that answers the cursor question, as the window's terminal does.
    fn attach_answering(core: &Core, session: SessionId) -> View {
        View::attach_as(core, session, true)
    }

    fn attach_as(core: &Core, session: SessionId, answers: bool) -> View {
        let seen = Arc::new(Seen {
            answers,
            ..Seen::default()
        });
        let id = core
            .attach(session, Arc::new(Sink(seen.clone())))
            .expect("the session is there");
        *seen.core.lock().unwrap() = Some((core.clone(), id, session));
        View { seen, id }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen.bytes.lock().unwrap()).into_owned()
    }

    fn len(&self) -> usize {
        self.seen.bytes.lock().unwrap().len()
    }

    /// Where `needle` first is in the output.
    fn find(&self, needle: &[u8]) -> Option<usize> {
        self.seen
            .bytes
            .lock()
            .unwrap()
            .windows(needle.len())
            .position(|window| window == needle)
    }

    /// When the byte at `offset` of the output arrived, if it has.
    fn arrived_at(&self, offset: usize) -> Option<Instant> {
        self.seen
            .arrivals
            .lock()
            .unwrap()
            .iter()
            .find(|(_, end)| *end > offset)
            .map(|(at, _)| *at)
    }

    fn last_state(&self) -> Option<SessionState> {
        self.seen.states.lock().unwrap().last().cloned()
    }

    async fn until(&self, what: &str, done: impl Fn(&View) -> bool) {
        let waited = tokio::time::timeout(LIMIT, async {
            while !done(self) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        assert!(
            waited.is_ok(),
            "timed out waiting for {what}; states {:?}; output {:?}",
            self.seen.states.lock().unwrap(),
            self.text()
        );
    }

    async fn until_text(&self, needle: &str) {
        self.until(needle, |view| view.text().contains(needle))
            .await;
    }

    /// Asks inside the container until its terminal has `size`: Docker passes a new one on by
    /// itself, a moment after what is typed (SSH-347).
    async fn until_size(&self, core: &Core, session: SessionId, size: &str) {
        let since = Instant::now();
        for asked in 0.. {
            let answer = format!("size-{asked}-42 ");
            type_line(
                core,
                session,
                self,
                &format!("echo size-{asked}-$((6*7)) $(busybox stty size)."),
            );
            let said = || {
                let text = self.text();
                let (_, said) = text.split_once(&answer)?;
                Some(said.split_once('.')?.0.to_owned())
            };
            self.until(&answer, |_| said().is_some()).await;
            let said = said().expect("it answered");
            if said == size {
                return;
            }
            assert!(since.elapsed() < LIMIT, "still {said}, not {size}");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    async fn until_connected(&self) {
        self.until("connected", |view| {
            view.last_state() == Some(SessionState::Connected)
        })
        .await;
    }
}

/// A core whose personal folder has the Docker host behind both bastions.
fn fixture() -> Option<(Core, tempfile::TempDir)> {
    let bastion = env::address(env::SSH_BASTION)?;
    let _docker = env::address(env::SSH_DOCKER)?;
    let keys = env::keys()?;
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let key = keys.join("id_ed25519");
    let (host, port) = bastion.rsplit_once(':').expect("host:port");
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').expect("host:port");
    let write = |relative: &str, text: String| {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "tunnels/route.toml",
        format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
             auth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\n\
             port = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
            user = env::SSH_USER,
            key = key.display(),
        ),
    );
    // The second is the account of its rootless Podman, the third the one whose `docker` is it.
    for (id, user) in [
        ("dockerhost", env::SSH_USER),
        ("rootless", "spelaion-rootless"),
        ("podman-docker", "spelaion-podman-docker"),
    ] {
        write(
            &format!("servers/{id}.toml"),
            format!(
                "schema_version = 1\nhost = \"dockerhost\"\nuser = \"{user}\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\ntunnel = \"route\"\n",
                key.display()
            ),
        );
    }
    // Each server's key under the name the test reaches it by, from ./keys/hostkeys.
    let hostkey = |server: &str| {
        let text = std::fs::read_to_string(
            keys.join("hostkeys")
                .join(server)
                .join("ssh_host_ed25519_key.pub"),
        )
        .unwrap_or_else(|e| panic!("{server}'s host key: {e}"));
        let mut fields = text.split_whitespace();
        format!(
            "{} {}",
            fields.next().expect("type"),
            fields.next().expect("key")
        )
    };
    let known_hosts = root.join("known_hosts");
    std::fs::write(
        &known_hosts,
        format!(
            "[{host}]:{port} {}\nbastion2 {}\ndockerhost {}\n",
            hostkey("bastion1"),
            hostkey("bastion2"),
            hostkey("dockerhost")
        ),
    )
    .unwrap();
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );
    Some((core, dir))
}

fn host() -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new("dockerhost"))
}

fn target(name: &str, session: ContainerSession) -> ContainerTarget {
    ContainerTarget {
        engine: ContainerEngine::Docker,
        name: name.into(),
        session,
    }
}

fn type_line(core: &Core, session: SessionId, view: &View, line: &str) {
    core.write(
        session,
        format!("{line}\n").into_bytes(),
        InputOrigin::View(view.id),
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_in_a_container_through_two_hops_takes_a_resize_and_ends_as_its_program_says() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    let shell = core
        .open_container(
            &host(),
            target("app", ContainerSession::Shell),
            SIZE,
            Arc::new(NonInteractive),
        )
        .expect("opens");
    let view = View::attach(&core, shell);
    view.until_connected().await;
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == shell)
        .expect("listed");
    assert_eq!(summary.kind, SessionKind::ContainerShell);
    assert_eq!(summary.name, "app");

    // Inside the container: its own hostname (its id) and busybox's shell.
    type_line(
        &core,
        shell,
        &view,
        "echo inside-$((6*7)) $(busybox stty size)",
    );
    view.until_text("inside-42 24 80").await;
    core.resize(
        view.id,
        TerminalSize {
            cols: 100,
            rows: 30,
        },
    );
    view.until_size(&core, shell, "30 100").await;

    // The shell exits on its own; the container still runs: the session ended, no more.
    type_line(&core, shell, &view, "exit 3");
    view.until("ended", |view| {
        matches!(view.last_state(), Some(SessionState::Disconnected { .. }))
    })
    .await;
    assert_eq!(
        view.last_state(),
        Some(SessionState::Disconnected {
            reason: DisconnectReason::Ended {
                exit_status: Some(3)
            }
        })
    );
    core.close(shell);
    core.end_container_shells(LIMIT).await;
}

/// SSH-347: a pane fits its terminal a moment after it opens it, while `docker exec` starts on
/// the host, whose client missed that size for good. The host's connection is up, as when a
/// container is opened from its host's list: only then is the container's shell that quick.
#[tokio::test(flavor = "multi_thread")]
async fn a_container_resized_as_it_opens_takes_the_size() {
    resized_as_it_opens(host(), target("app", ContainerSession::Shell)).await;
}

/// The same with the real Podman, rootless. One that got a size too soon took no other (SSH-396).
#[tokio::test(flavor = "multi_thread")]
async fn a_podman_container_resized_as_it_opens_takes_the_size() {
    let web = ContainerTarget {
        engine: ContainerEngine::Podman,
        ..target("web", ContainerSession::Shell)
    };
    let rootless = ConnectionKey::personal(ConnectionId::new("rootless"));
    resized_as_it_opens(rootless, web).await;
}

/// SSH-400: where `docker` is Podman, as the `podman-docker` package leaves it, what is listed
/// opens as Podman's: its logs, and a shell that holds a size changed as it opens (SSH-396).
#[tokio::test(flavor = "multi_thread")]
async fn a_container_of_a_docker_that_is_podman_opens_as_podman_s() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    let host = ConnectionKey::personal(ConnectionId::new("podman-docker"));
    let listed = core.host_containers(&host, Arc::new(NonInteractive)).await;
    let Ok(HostContainers::Listed { engine, .. }) = listed else {
        panic!("{listed:?}");
    };
    let web = |session| ContainerTarget {
        engine,
        name: "web".into(),
        session,
    };
    let logs = core
        .open_container(
            &host,
            web(ContainerSession::Logs),
            SIZE,
            Arc::new(NonInteractive),
        )
        .expect("opens");
    let logs_view = View::attach(&core, logs);
    logs_view.until_text("line-").await;
    assert!(
        !logs_view.text().contains("Emulate Docker"),
        "{}",
        logs_view.text()
    );
    core.close(logs);
    resized_as_it_opens(host, web(ContainerSession::Shell)).await;
}

async fn resized_as_it_opens(host: ConnectionKey, container: ContainerTarget) {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    let on_the_host = core
        .open(&host, SIZE, Arc::new(NonInteractive))
        .await
        .expect("opens");
    View::attach(&core, on_the_host).until_connected().await;
    for after in [5, 20, 40, 60, 80, 100, 200] {
        let shell = core
            .open_container(&host, container.clone(), SIZE, Arc::new(NonInteractive))
            .expect("opens");
        let view = View::attach(&core, shell);
        tokio::time::sleep(Duration::from_millis(after)).await;
        core.resize(
            view.id,
            TerminalSize {
                cols: 100,
                rows: 30,
            },
        );
        view.until_connected().await;
        view.until_size(&core, shell, "30 100").await;
        core.close(shell);
    }
    core.end_container_shells(LIMIT).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_container_s_logs_follow_it_and_both_sessions_say_when_it_stops() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    // Running, whatever an earlier run left.
    let _ = core
        .container_action(
            &host(),
            ContainerEngine::Docker,
            "talker",
            ContainerAction::Start,
            Arc::new(NonInteractive),
        )
        .await;
    let logs = core
        .open_container(
            &host(),
            target("talker", ContainerSession::Logs),
            SIZE,
            Arc::new(NonInteractive),
        )
        .expect("opens");
    let logs_view = View::attach(&core, logs);
    logs_view.until_connected().await;
    logs_view.until_text("line-").await;
    // It follows: new lines keep coming.
    let seen = logs_view.text().matches("line-").count();
    logs_view
        .until("more lines", |view| {
            view.text().matches("line-").count() > seen + 1
        })
        .await;

    let shell = core
        .open_container(
            &host(),
            target("talker", ContainerSession::Shell),
            SIZE,
            Arc::new(NonInteractive),
        )
        .expect("opens");
    let shell_view = View::attach(&core, shell);
    shell_view.until_connected().await;
    type_line(&core, shell, &shell_view, "echo shell-$((7*6))");
    shell_view.until_text("shell-42").await;

    // Both are on the one connection to the host, through both bastions.
    let numbers: Vec<Option<u32>> = core
        .sessions()
        .into_iter()
        .filter(|summary| summary.session == logs || summary.session == shell)
        .map(|summary| summary.connection_number)
        .collect();
    assert_eq!(numbers, [Some(1), Some(1)]);

    core.container_action(
        &host(),
        ContainerEngine::Docker,
        "talker",
        ContainerAction::Stop,
        Arc::new(NonInteractive),
    )
    .await
    .expect("stopped");
    for view in [&logs_view, &shell_view] {
        view.until("the container ended", |view| {
            matches!(
                view.last_state(),
                Some(SessionState::Disconnected {
                    reason: DisconnectReason::ContainerEnded { .. }
                })
            )
        })
        .await;
    }
    core.close(logs);
    core.close(shell);
    core.end_container_shells(LIMIT).await;
    core.container_action(
        &host(),
        ContainerEngine::Docker,
        "talker",
        ContainerAction::Start,
        Arc::new(NonInteractive),
    )
    .await
    .expect("started again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_container_name_that_tries_to_inject_a_command_opens_no_session() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    for name in ["app; touch /tmp/pwned", "$(id)", "--privileged", "a b"] {
        for session in [ContainerSession::Shell, ContainerSession::Logs] {
            assert!(
                core.open_container(
                    &host(),
                    target(name, session),
                    SIZE,
                    Arc::new(NonInteractive)
                )
                .is_err(),
                "{name:?}"
            );
        }
    }
    assert!(core.sessions().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_held_to_its_cpu_limit_gets_each_line_typed_at_its_prompt_whole() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    // `limited` runs 2 ms of every 100 ms: its shell can read the answer to its cursor question
    // up to a period late, and the engine puts the keys typed after the answer beside it, where
    // BusyBox drops them. The wait after the answer covers the period (SSH-234: with 100 ms, 4
    // of 15 lines lost their first 10 bytes). Ten shells, one line each, typed the moment the
    // terminal has answered. A shell that runs later than the wait, its limit's slices delayed
    // by a busy machine, is what the guide says the wait cannot cover: `FirstKeys` judges.
    let mut keys = env::FirstKeys::default();
    for round in 0..10 {
        let shell = core
            .open_container(
                &host(),
                target("limited", ContainerSession::Shell),
                SIZE,
                Arc::new(NonInteractive),
            )
            .expect("opens");
        let view = View::attach_answering(&core, shell);
        let asked = tokio::time::timeout(LIMIT, async {
            while !view.text().contains("\x1b[6n") {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await;
        assert!(asked.is_ok(), "no prompt: {:?}", view.text());
        let question = view.find(b"\x1b[6n").expect("asked");
        let typed_at = view.len();
        core.write(
            shell,
            format!("echo limited-{round}-$((6*7))\r").into_bytes(),
            InputOrigin::View(view.id),
        );
        let whole = format!("limited-{round}-42\r\n");
        view.until("the shell's answer", |view| {
            view.text().contains(&whole) || view.text().contains("not found")
        })
        .await;
        let asked_at = view.arrived_at(question).expect("the question arrived");
        let reacted_at = view.arrived_at(typed_at).expect("the shell reacted");
        keys.round(
            round,
            !view.text().contains(&whole),
            reacted_at.saturating_duration_since(asked_at),
            &view.text(),
        );
        core.close(shell);
    }
    core.end_container_shells(LIMIT).await;
    keys.finish();
}
