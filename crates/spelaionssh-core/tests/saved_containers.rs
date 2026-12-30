//! A container saved as a connection (SSH-96, CONT-6) against testing/docker's `dockerhost`:
//! opening the server connects to its host and goes straight into the container, found by its
//! name or by a label when the session opens, again on every reconnect. None, or more than one,
//! fails the session with a message that names what there is. Its containers: `app` (labels
//! `tier=web`, `team=ops`), `idle` (`tier=batch`) and `talker` (`team=ops`). Without the
//! variables the tests say they were skipped.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::{
    Config, ConnectionKey, Core, FailureKind, InputOrigin, KnownHosts, NonInteractive, OutputBatch,
    SavedContainerBy, SavedContainerProblem, SessionId, SessionKind, SessionState, TerminalSize,
    ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

#[derive(Default)]
struct Seen {
    bytes: Mutex<Vec<u8>>,
    states: Mutex<Vec<SessionState>>,
    core: Mutex<Option<(Core, ViewId)>>,
}

struct Sink(Arc<Seen>);

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        self.0.bytes.lock().unwrap().extend(batch.bytes);
        if let Some((core, view)) = self.0.core.lock().unwrap().as_ref() {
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
        *seen.core.lock().unwrap() = Some((core.clone(), id));
        View { seen, id }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen.bytes.lock().unwrap()).into_owned()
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

    /// The message the session failed with.
    async fn failure(&self) -> String {
        self.failed().await.message.into()
    }

    /// The failure the session ended in.
    async fn failed(&self) -> spelaionssh_core::Failure {
        self.until("the session to fail", |view| {
            matches!(view.last_state(), Some(SessionState::Failed { .. }))
        })
        .await;
        match self.last_state() {
            Some(SessionState::Failed { failure }) => failure,
            other => panic!("not failed: {other:?}"),
        }
    }
}

/// A core whose personal folder has dockerhost itself (`host`) and one saved container per
/// `(id, [container] table)`.
fn fixture(containers: &[(&str, &str)]) -> Option<(Core, spelaionssh_testing::Folder)> {
    fixture_as(env::SSH_USER, containers)
}

/// The same, each server logging in as `user`.
fn fixture_as(
    user: &str,
    containers: &[(&str, &str)],
) -> Option<(Core, spelaionssh_testing::Folder)> {
    let address = env::address(env::SSH_DOCKER)?;
    let keys = env::keys()?;
    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let (host, port) = address.rsplit_once(':').expect("host:port");
    let server = format!(
        "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\nauth = [\"key\"]\n\
         identity_file = '{}'\n",
        keys.join("id_ed25519").display()
    );
    std::fs::create_dir_all(root.join("servers")).unwrap();
    std::fs::write(root.join("servers/host.toml"), &server).unwrap();
    for (id, table) in containers {
        std::fs::write(
            root.join(format!("servers/{id}.toml")),
            format!("{server}[container]\n{table}"),
        )
        .unwrap();
    }
    let key = std::fs::read_to_string(keys.join("hostkeys/dockerhost/ssh_host_ed25519_key.pub"))
        .expect("dockerhost's host key");
    let mut fields = key.split_whitespace();
    let known_hosts = root.join("known_hosts");
    std::fs::write(
        &known_hosts,
        format!(
            "[{host}]:{port} {} {}\n",
            fields.next().expect("type"),
            fields.next().expect("key")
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

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

async fn open(core: &Core, id: &str) -> (SessionId, View) {
    let session = core
        .open(&key(id), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the connection resolves");
    let view = View::attach(core, session);
    (session, view)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_container_opens_with_one_action_by_its_name() {
    let Some((core, _dir)) = fixture(&[(
        "talker-shell",
        "name = \"talker\"
",
    )]) else {
        return;
    };
    let (session, view) = open(&core, "talker-shell").await;
    view.until("the container's prompt", |view| view.text().contains("# "))
        .await;
    core.write(
        session,
        b"echo in-$((6*7))\r".to_vec(),
        InputOrigin::View(view.id),
    );
    view.until("the container's answer", |view| {
        view.text().contains("in-42")
    })
    .await;
    // The tab keeps the name the person gave the connection; it is a server's session that
    // went into its container.
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .expect("the session is listed");
    assert_eq!(summary.name, "talker-shell");
    assert_eq!(summary.kind, SessionKind::Ssh);
    core.close(session);
    core.end_container_shells(LIMIT).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renamed_container_is_still_found_by_its_label() {
    let Some((core, _dir)) = fixture(&[(
        "web",
        "label = \"tier=web\"
",
    )]) else {
        return;
    };
    // "app" carries `tier=web`. Renamed from a shell on the host, as someone would: no
    // container is called "app" any more.
    let (shell, host) = open(&core, "host").await;
    host.until("the host's prompt", |view| view.text().contains("$ "))
        .await;
    core.write(
        shell,
        b"docker rename app app-renamed && echo renamed-$((1+1))\r".to_vec(),
        InputOrigin::View(host.id),
    );
    host.until("the rename", |view| view.text().contains("renamed-2"))
        .await;

    let (session, view) = open(&core, "web").await;
    let opened = tokio::time::timeout(LIMIT, async {
        while !view.text().contains("# ") {
            if matches!(view.last_state(), Some(SessionState::Failed { .. })) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        core.write(
            session,
            b"echo found-$((3*3))\r".to_vec(),
            InputOrigin::View(view.id),
        );
        while !view.text().contains("found-9") {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    let answered = view.text().contains("found-9");
    let state = view.last_state();
    core.close(session);

    // Its name back, for every other test.
    core.write(
        shell,
        b"docker rename app-renamed app && echo back-$((2+2))\r".to_vec(),
        InputOrigin::View(host.id),
    );
    host.until("the name back", |view| view.text().contains("back-4"))
        .await;
    core.close(shell);
    core.end_container_shells(LIMIT).await;
    assert!(
        opened.is_ok() && answered,
        "the renamed container's shell did not answer: {state:?}, {:?}",
        view.text()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn more_than_one_match_or_none_fails_and_names_what_there_is() {
    let Some((core, _dir)) = fixture(&[
        ("ops", "label = \"team=ops\"\n"),
        ("nothing", "label = \"tier=nothing\"\n"),
        ("gone", "name = \"spelaion-no-such-container\"\n"),
    ]) else {
        return;
    };
    let (_, view) = open(&core, "ops").await;
    let several = view.failure().await;
    assert!(
        several.contains("2 containers have the label team=ops")
            && several.contains("app")
            && several.contains("talker"),
        "{several}"
    );
    let (_, view) = open(&core, "nothing").await;
    let none = view.failure().await;
    assert!(
        none.contains("has no container with the label tier=nothing"),
        "{none}"
    );
    assert!(
        none.contains("app"),
        "the containers there are named: {none}"
    );
    let (_, view) = open(&core, "gone").await;
    let gone = view.failed().await;
    assert!(
        gone.message.contains("spelaion-no-such-container"),
        "{}",
        gone.message
    );
    // The window words it from its kind and values, in the interface's language.
    match gone.kind {
        FailureKind::SavedContainer {
            problem:
                SavedContainerProblem::NotFound {
                    engine,
                    by: SavedContainerBy::Name { name },
                    containers,
                },
        } => {
            assert_eq!(engine, "docker");
            assert_eq!(name, "spelaion-no-such-container");
            // `idle`: the test beside this one renames `app` for a moment.
            assert!(containers.iter().any(|c| c == "idle"), "{containers:?}");
        }
        other => panic!("not a saved container's failure: {other:?}"),
    }
}

/// SSH-400: on an account whose `docker` is Podman, a container saved with `docker` as its
/// engine, or with none, is found in `podman`.
#[tokio::test(flavor = "multi_thread")]
async fn a_saved_container_is_found_where_docker_is_podman() {
    let Some((core, _dir)) = fixture_as(
        "spelaion-podman-docker",
        &[
            ("named", "engine = \"docker\"\nname = \"web\"\n"),
            ("labelled", "label = \"tier=web\"\n"),
            ("gone", "name = \"spelaion-no-such-container\"\n"),
        ],
    ) else {
        return;
    };
    for id in ["named", "labelled"] {
        let (session, view) = open(&core, id).await;
        view.until("the container's prompt", |view| view.text().contains("# "))
            .await;
        core.write(
            session,
            b"echo in-$((6*7))\r".to_vec(),
            InputOrigin::View(view.id),
        );
        view.until("the container's answer", |view| {
            view.text().contains("in-42")
        })
        .await;
        core.close(session);
    }
    let (_, view) = open(&core, "gone").await;
    match view.failed().await.kind {
        FailureKind::SavedContainer {
            problem: SavedContainerProblem::NotFound { engine, .. },
        } => assert_eq!(engine, "podman"),
        other => panic!("not a saved container's failure: {other:?}"),
    }
    core.end_container_shells(LIMIT).await;
}
