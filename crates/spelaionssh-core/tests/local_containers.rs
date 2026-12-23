//! Docker on the person's own machine (SSH-98, CONT-13, ADR-015): this machine's `docker`,
//! run from a list of arguments, lists and changes containers, and a container's shell and
//! logs open as local sessions behind a pseudo-terminal (SSH-92).
//!
//! The tests point this machine's `docker` at testing/docker's `dockerhost` daemon, over TLS
//! with the client certificate of `keys/dockertls` (`SPELAION_TEST_DOCKER_TLS`): never at the
//! machine's own engine, whose containers they must not touch. Without the variable, or
//! without a `docker` on this machine, they say they were skipped. A machine with no engine at
//! all is tried everywhere, with a `PATH` that has none.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use spelaionssh_core::containers::{
    ContainerAction, ContainerEngine, ContainerError, ContainerSession, ContainerState,
    ContainerTarget, HostContainers, LocalEngines,
};
use spelaionssh_core::{
    Config, Core, InputOrigin, KnownHosts, OutputBatch, SessionId, SessionState, TerminalSize,
    ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

#[derive(Default)]
struct Seen {
    bytes: Mutex<Vec<u8>>,
    states: Mutex<Vec<SessionState>>,
    core: Mutex<Option<(Core, ViewId, SessionId)>>,
    /// When each batch arrived, with where it ends in `bytes`.
    arrivals: Mutex<Vec<(Instant, usize)>>,
}

struct Sink(Arc<Seen>);

/// A cursor position query, and a terminal's answer to it.
const CURSOR_QUERY: &[u8] = b"\x1b[6n";
const CURSOR_ANSWER: &[u8] = b"\x1b[1;1R";

/// A program asking for focus reports, and the report of a terminal that has the focus.
const FOCUS_REPORTS_ON: &[u8] = b"\x1b[?1004h";
const FOCUS_IN: &[u8] = b"\x1b[I";

/// Whether the output so far ends asking where the cursor is.
fn batch_asks_cursor(bytes: &[u8]) -> bool {
    bytes.ends_with(CURSOR_QUERY)
}

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        let focus_reports_on = batch
            .bytes
            .windows(FOCUS_REPORTS_ON.len())
            .any(|window| window == FOCUS_REPORTS_ON);
        {
            let mut bytes = self.0.bytes.lock().unwrap();
            bytes.extend(batch.bytes);
            let arrived = (Instant::now(), bytes.len());
            self.0.arrivals.lock().unwrap().push(arrived);
        }
        if let Some((core, view, session)) = self.0.core.lock().unwrap().as_ref() {
            // As xterm.js does: a terminal answers where its cursor is (ConPTY asks first).
            if batch_asks_cursor(&self.0.bytes.lock().unwrap()) {
                core.write(*session, CURSOR_ANSWER.to_vec(), InputOrigin::View(*view));
            }
            // And, focused, says so as soon as it is asked to (ConPTY asks as it starts):
            // before the prompt, which once used up the hold of the first key (SSH-227).
            if focus_reports_on {
                core.write(*session, FOCUS_IN.to_vec(), InputOrigin::View(*view));
            }
            core.acknowledge(*view, end);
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
        let seen = Arc::new(Seen::default());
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

    /// Where `needle` last is in the output.
    fn rfind(&self, needle: &[u8]) -> Option<usize> {
        self.seen
            .bytes
            .lock()
            .unwrap()
            .windows(needle.len())
            .rposition(|window| window == needle)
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
}

fn core() -> (Core, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("known_hosts"),
        },
    );
    (core, dir)
}

/// This machine's `docker`, pointed at the test daemon only; `None` (skipped) without it.
fn test_daemon() -> Option<LocalEngines> {
    let address = env::address(env::DOCKER_TLS)?;
    let keys = env::keys()?;
    if spelaionssh_core::tools::find_program("docker").is_err() {
        assert!(
            std::env::var_os("SPELAION_TEST_REQUIRE").is_none(),
            "SPELAION_TEST_REQUIRE is set, but this machine has no `docker` to run"
        );
        println!("skipped: this machine has no `docker`");
        return None;
    }
    Some(LocalEngines {
        path: None,
        env: vec![
            ("DOCKER_HOST".into(), format!("tcp://{address}")),
            ("DOCKER_TLS_VERIFY".into(), "1".into()),
            (
                "DOCKER_CERT_PATH".into(),
                keys.join("dockertls").display().to_string(),
            ),
        ],
    })
}

fn target(name: &str, session: ContainerSession) -> ContainerTarget {
    ContainerTarget {
        engine: ContainerEngine::Docker,
        name: name.into(),
        session,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn this_machine_s_docker_lists_the_test_daemon_s_containers() {
    let Some(engines) = test_daemon() else {
        return;
    };
    let (core, _dir) = core();
    let listed = core.local_containers(&engines).await.expect("a listing");
    let HostContainers::Listed { engine, containers } = listed else {
        panic!("not listed: {listed:?}");
    };
    assert_eq!(engine, ContainerEngine::Docker);
    let app = containers
        .iter()
        .find(|container| container.name == "app")
        .unwrap_or_else(|| panic!("no app in {containers:?}"));
    assert_eq!(app.state, ContainerState::Running);
    assert_eq!(app.labels.get("tier").map(String::as_str), Some("web"));
    assert!(
        containers
            .iter()
            .any(|container| container.name == "talker")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_action_runs_on_this_machine_s_engine_and_a_hostile_name_runs_nothing() {
    let Some(engines) = test_daemon() else {
        return;
    };
    let (core, _dir) = core();
    // "idle" only sleeps a second: restarting it disturbs no other test.
    core.local_container_action(
        &engines,
        ContainerEngine::Docker,
        "idle",
        ContainerAction::Restart,
    )
    .await
    .expect("idle restarted");
    let missing = core
        .local_container_action(
            &engines,
            ContainerEngine::Docker,
            "spelaion-no-such-container",
            ContainerAction::Start,
        )
        .await;
    assert!(
        matches!(&missing, Err(ContainerError::Failed { engine: ContainerEngine::Docker, message }) if !message.is_empty()),
        "{missing:?}"
    );
    for hostile in ["--privileged", "app;id", "$(id)", "a b"] {
        let refused = core
            .local_container_action(
                &engines,
                ContainerEngine::Docker,
                hostile,
                ContainerAction::Stop,
            )
            .await;
        assert!(
            matches!(refused, Err(ContainerError::InvalidName { .. })),
            "{hostile}: {refused:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_container_s_shell_opens_behind_a_pseudo_terminal_and_answers() {
    let Some(engines) = test_daemon() else {
        return;
    };
    let (core, _dir) = core();
    let session = core
        .open_local_container(&engines, target("app", ContainerSession::Shell), SIZE)
        .expect("the shell opens");
    let view = View::attach(&core, session);
    // Looked at every few milliseconds: a key typed within 60 ms of the prompt was the one lost.
    let prompt = tokio::time::timeout(LIMIT, async {
        while !(view.text().contains("# ") || view.text().contains("$ ")) {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await;
    assert!(prompt.is_ok(), "no prompt: {:?}", view.text());
    // Typed the moment the prompt shows, at once: BusyBox drops keys that reach it with its
    // cursor answer, which ConPTY gives it on Windows; the core holds the first key a moment
    // after the prompt (SSH-214), so none is lost and nothing is typed again.
    core.write(
        session,
        b"echo in-container-$((6*7))\r".to_vec(),
        InputOrigin::View(view.id),
    );
    view.until("the container's answer", |view| {
        view.text().contains("in-container-42")
    })
    .await;
    core.close(session);
    core.end_container_shells(LIMIT).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_shell_held_to_its_cpu_limit_gets_each_line_typed_at_its_prompt_whole() {
    let Some(engines) = test_daemon() else {
        return;
    };
    let (core, _dir) = core();
    // `limited` runs 2 ms of every 100 ms: its shell can read the answer to its cursor question
    // up to a period late, and the engine puts the keys typed after the answer beside it, where
    // BusyBox drops them. The core's wait covers the period: behind ConPTY the hold after the
    // prompt, elsewhere the wait after the view's answer (SSH-234). Ten shells, one line each,
    // typed the moment the prompt shows. A shell that runs later than the wait, its limit's
    // slices delayed by a busy machine, is what the guide says the wait cannot cover:
    // `FirstKeys` judges.
    let mut keys = env::FirstKeys::default();
    for round in 0..10 {
        let session = core
            .open_local_container(&engines, target("limited", ContainerSession::Shell), SIZE)
            .expect("the shell opens");
        let view = View::attach(&core, session);
        let prompt = tokio::time::timeout(LIMIT, async {
            while !(view.text().contains("# ") || view.text().contains("$ ")) {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await;
        assert!(prompt.is_ok(), "no prompt: {:?}", view.text());
        // The prompt arrives with the shell's question, or right after ConPTY answered it.
        let question = view
            .rfind(b"# ")
            .or_else(|| view.rfind(b"$ "))
            .expect("a prompt");
        let typed_at = view.len();
        core.write(
            session,
            format!("echo limited-{round}-$((6*7))\r").into_bytes(),
            InputOrigin::View(view.id),
        );
        let whole = format!("limited-{round}-42");
        view.until("the shell's answer", |view| {
            view.text().contains(&whole) || view.text().contains("not found")
        })
        .await;
        let asked_at = view.arrived_at(question).expect("the prompt arrived");
        let reacted_at = view.arrived_at(typed_at).expect("the shell reacted");
        keys.round(
            round,
            !view.text().contains(&whole),
            reacted_at.saturating_duration_since(asked_at),
            &view.text(),
        );
        core.close(session);
    }
    core.end_container_shells(LIMIT).await;
    keys.finish();
}

/// SSH-347: this machine's `docker` missed a size that changed while it started, too: on Windows
/// it looks at its console's size now and then, and took the new one for the one it had sent.
#[tokio::test(flavor = "multi_thread")]
async fn a_local_container_resized_as_it_opens_takes_the_size() {
    let Some(engines) = test_daemon() else {
        return;
    };
    let (core, _dir) = core();
    for after in [40, 80, 100, 120, 160] {
        let session = core
            .open_local_container(&engines, target("app", ContainerSession::Shell), SIZE)
            .expect("the shell opens");
        let view = View::attach(&core, session);
        tokio::time::sleep(Duration::from_millis(after)).await;
        core.resize(
            view.id,
            TerminalSize {
                cols: 100,
                rows: 30,
            },
        );
        // Typed before the prompt, its first characters are lost (SSH-214). ConPTY draws it again
        // for the new size, without the space it ends in.
        view.until("a prompt", |view| view.text().contains("~ #"))
            .await;
        let since = Instant::now();
        for asked in 0.. {
            let answer = format!("size-{asked}-42 ");
            let line = format!("echo size-{asked}-$((6*7)) $(busybox stty size).\r");
            core.write(session, line.into_bytes(), InputOrigin::View(view.id));
            let said = || {
                let text = view.text();
                let (_, said) = text.split_once(&answer)?;
                Some(said.split_once('.')?.0.to_owned())
            };
            view.until(&answer, |_| said().is_some()).await;
            if said().expect("it answered") == "30 100" {
                break;
            }
            assert!(since.elapsed() < LIMIT, "{after} ms: still {:?}", said());
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        core.close(session);
    }
    core.end_container_shells(LIMIT).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_container_s_logs_follow_it() {
    let Some(engines) = test_daemon() else {
        return;
    };
    let (core, _dir) = core();
    let session = core
        .open_local_container(&engines, target("talker", ContainerSession::Logs), SIZE)
        .expect("the logs open");
    let view = View::attach(&core, session);
    view.until("two of talker's lines", |view| {
        view.text().matches("line-").count() >= 2
    })
    .await;
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_with_no_engine_shows_nothing_and_opens_nothing() {
    let (core, dir) = core();
    // A PATH with nothing on it: neither engine is found, and none is run.
    let engines = LocalEngines {
        path: Some(dir.path().join("empty").into_os_string()),
        env: Vec::new(),
    };
    assert_eq!(
        core.local_containers(&engines).await.expect("an answer"),
        HostContainers::NoEngine
    );
    let opened = core.open_local_container(&engines, target("app", ContainerSession::Shell), SIZE);
    assert!(
        matches!(&opened, Err(error @ ContainerError::NotHere { engine: ContainerEngine::Docker }) if error.to_string().contains("docker is not on this machine")),
        "{opened:?}"
    );
    assert!(core.sessions().is_empty());
}
