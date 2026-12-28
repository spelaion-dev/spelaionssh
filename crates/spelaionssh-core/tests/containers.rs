//! A host's containers (SSH-93, ADR-015, ADR-022) against testing/docker's `dockerhost`: a
//! real Docker daemon of its own (Docker in Docker) with the containers `app` (running), `idle`
//! (created) and `cycler` (running, stopped and started by this file alone), an account the engine refuses, one with no engine, one whose `podman` is a
//! stand-in that answers with Podman's JSON and records every call's arguments in
//! `/tmp/podman-calls`, and one with the real Podman, rootless, and no `docker`, whose
//! containers are `web` (running) and `batch` (created) (SSH-177), and one whose `docker` is that
//! Podman, with a `web` of its own (SSH-400). Without `SPELAION_TEST_SSH_DOCKER` the tests say
//! they were skipped.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use spelaionssh_config::ConnectionId;
use spelaionssh_core::agents::CommandLimits;
use spelaionssh_core::approval::Withdrawal;
use spelaionssh_core::containers::{
    ContainerAction, ContainerEngine, ContainerError, ContainerState, HostContainers,
};
use spelaionssh_core::files::RemotePath;
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;

/// Names that try to become a command, or an option.
const HOSTILE: [&str; 6] = [
    "app; touch /tmp/pwned-semicolon",
    "a'b; touch /tmp/pwned-quote #",
    "$(touch /tmp/pwned-dollar)",
    "`touch /tmp/pwned-backquote`",
    "app && touch /tmp/pwned-and",
    "--help",
];

struct Fixture {
    core: Core,
    dir: tempfile::TempDir,
}

/// A core whose personal folder holds a server per account of `dockerhost`.
fn fixture() -> Option<Fixture> {
    let address = env::address(env::SSH_DOCKER)?;
    let keys = env::keys()?;
    let (host, port) = address.rsplit_once(':').expect("host:port");
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    std::fs::create_dir_all(root.join("servers")).expect("servers/");
    for (id, user) in [
        ("docker", "spelaion"),
        ("denied", "spelaion-denied"),
        ("noengine", "spelaion-noengine"),
        ("podman", "spelaion-podman"),
        ("rootless", "spelaion-rootless"),
        ("podman-docker", "spelaion-podman-docker"),
    ] {
        std::fs::write(
            root.join("servers").join(format!("{id}.toml")),
            format!(
                "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\n",
                keys.join("id_ed25519").display()
            ),
        )
        .expect("a server file");
    }
    std::fs::create_dir_all(root.join("ssh")).expect("ssh/");
    std::fs::write(
        root.join("ssh").join("agents.toml"),
        "schema_version = 1\n\n[[access]]\nserver = \"podman-docker\"\nrun_commands = true\n\n\
         [[access]]\nserver = \"podman-docker\"\ncontainers = true\nrun_commands = true\n",
    )
    .expect("agents.toml");
    let hostkey = std::fs::read_to_string(
        keys.join("hostkeys")
            .join("dockerhost")
            .join("ssh_host_ed25519_key.pub"),
    )
    .expect("dockerhost's host key");
    let mut fields = hostkey.split_whitespace();
    let known_hosts = root.join("known_hosts");
    std::fs::write(
        &known_hosts,
        format!(
            "[{host}]:{port} {} {}\n",
            fields.next().expect("its type"),
            fields.next().expect("its key")
        ),
    )
    .expect("known_hosts");
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );
    Some(Fixture { core, dir })
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

async fn listed(core: &Core, id: &str) -> HostContainers {
    core.host_containers(&key(id), Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{id}: {error}"))
}

/// The state of container `name`, as account `id`'s engine lists it.
async fn state_on(core: &Core, id: &str, name: &str) -> ContainerState {
    match listed(core, id).await {
        HostContainers::Listed { containers, .. } => containers
            .into_iter()
            .find(|container| container.name == name)
            .map(|container| container.state)
            .unwrap_or_else(|| panic!("no container {name}")),
        other => panic!("not listed: {other:?}"),
    }
}

/// How long an engine may take to show an action's end in its listing.
const SETTLE: Duration = Duration::from_secs(20);

/// The state of container `name` on the Docker host once it lists it as `want` (`settled_on`).
async fn settled(core: &Core, name: &str, want: ContainerState) -> ContainerState {
    settled_on(core, "docker", name, want).await
}

/// The state of container `name` once account `id`'s engine lists it as `want`, or the last
/// state it listed when `SETTLE` has passed: a listing read once, right after an action, may
/// not show it yet.
async fn settled_on(core: &Core, id: &str, name: &str, want: ContainerState) -> ContainerState {
    let deadline = Instant::now() + SETTLE;
    loop {
        let state = state_on(core, id, name).await;
        if state == want || Instant::now() >= deadline {
            return state;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The container the start, stop and restart test acts on: no other test uses it (SSH-251).
const CYCLED: &str = "cycler";

/// Starts `CYCLED` again when dropped, so a check that fails never leaves it stopped for the
/// next run, and never a container another test needs.
struct RunningAgain<'a>(&'a Core);

impl Drop for RunningAgain<'_> {
    fn drop(&mut self) {
        let core = self.0;
        tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                let _ = core
                    .container_action(
                        &key("docker"),
                        ContainerEngine::Docker,
                        CYCLED,
                        ContainerAction::Start,
                        Arc::new(NonInteractive),
                    )
                    .await;
            });
        });
    }
}

/// Whether `path` exists on the host, as `id`'s account sees it.
async fn exists(core: &Core, id: &str, path: &str) -> bool {
    let files = core
        .open_files(&key(id), Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    files.stat(&RemotePath::from(path)).await.is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_docker_lists_its_containers_and_starts_stops_and_restarts_them() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    let HostContainers::Listed { engine, containers } = listed(core, "docker").await else {
        panic!("Docker did not list");
    };
    assert_eq!(engine, ContainerEngine::Docker);
    let app = containers
        .iter()
        .find(|container| container.name == "app")
        .expect("app");
    assert_eq!(app.image, "spelaion/app:test");
    assert_eq!(app.labels.get("tier").map(String::as_str), Some("web"));
    assert_eq!(app.labels.get("team").map(String::as_str), Some("ops"));
    assert!(app.id.len() >= 12, "{}", app.id);
    let idle = containers
        .iter()
        .find(|container| container.name == "idle")
        .expect("idle");
    assert!(
        matches!(idle.state, ContainerState::Created | ContainerState::Exited),
        "{:?}",
        idle.state
    );

    // The actions act on a container of this test's own, running again whatever happens below.
    let docker = key("docker");
    let act = |action| {
        core.container_action(
            &docker,
            ContainerEngine::Docker,
            CYCLED,
            action,
            Arc::new(NonInteractive),
        )
    };
    let _running_again = RunningAgain(core);
    act(ContainerAction::Start)
        .await
        .expect("running to begin with");
    assert_eq!(
        settled(core, CYCLED, ContainerState::Running).await,
        ContainerState::Running
    );
    act(ContainerAction::Stop).await.expect("stopped");
    assert_eq!(
        settled(core, CYCLED, ContainerState::Exited).await,
        ContainerState::Exited
    );
    act(ContainerAction::Start).await.expect("started");
    assert_eq!(
        settled(core, CYCLED, ContainerState::Running).await,
        ContainerState::Running
    );
    act(ContainerAction::Restart).await.expect("restarted");
    assert_eq!(
        settled(core, CYCLED, ContainerState::Running).await,
        ContainerState::Running
    );

    // A container that is not there: Docker's own words, not a panic.
    let missing = core
        .container_action(
            &key("docker"),
            ContainerEngine::Docker,
            "no-such-container",
            ContainerAction::Start,
            Arc::new(NonInteractive),
        )
        .await;
    match missing {
        Err(ContainerError::Failed { engine, message }) => {
            assert_eq!(engine, ContainerEngine::Docker);
            assert!(message.contains("no-such-container"), "{message}");
        }
        other => panic!("expected Docker's refusal, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_the_engine_refuses_and_one_with_none_are_answers_not_errors() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    match listed(core, "denied").await {
        HostContainers::NotAllowed { engine, message } => {
            assert_eq!(engine, ContainerEngine::Docker);
            assert!(
                message.to_lowercase().contains("permission denied"),
                "{message}"
            );
        }
        other => panic!("expected the engine's refusal, got {other:?}"),
    }
    assert_eq!(listed(core, "noengine").await, HostContainers::NoEngine);
}

#[tokio::test(flavor = "multi_thread")]
async fn podman_is_read_from_its_json_and_given_exactly_the_arguments_built() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    let calls = "/tmp/podman-calls";
    let files = core
        .open_files(&key("podman"), Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    let _ = files.remove_file(&RemotePath::from(calls)).await;

    let HostContainers::Listed { engine, containers } = listed(core, "podman").await else {
        panic!("Podman did not list");
    };
    assert_eq!(engine, ContainerEngine::Podman);
    assert_eq!(
        containers
            .iter()
            .map(|container| (container.name.as_str(), container.state.clone()))
            .collect::<Vec<_>>(),
        [
            ("db", ContainerState::Running),
            ("job", ContainerState::Exited)
        ]
    );
    assert_eq!(
        containers[0].labels.get("app").map(String::as_str),
        Some("db")
    );
    for action in [
        ContainerAction::Start,
        ContainerAction::Stop,
        ContainerAction::Restart,
    ] {
        core.container_action(
            &key("podman"),
            engine,
            "db",
            action,
            Arc::new(NonInteractive),
        )
        .await
        .expect("done");
    }
    let refused = core
        .container_action(
            &key("podman"),
            engine,
            "gone",
            ContainerAction::Stop,
            Arc::new(NonInteractive),
        )
        .await;
    assert!(
        matches!(&refused, Err(ContainerError::Failed { message, .. }) if message.contains("no container")),
        "{refused:?}"
    );

    let local = tempfile::tempdir().expect("a temporary folder");
    let copy = local.path().join("calls");
    files
        .download(&RemotePath::from(calls), &copy)
        .await
        .expect("the stand-in's record");
    let recorded = std::fs::read_to_string(&copy).expect("read");
    assert_eq!(
        recorded.lines().collect::<Vec<_>>(),
        [
            "ps --all --format json",
            "start db",
            "stop db",
            "restart db",
            "stop gone"
        ],
        "every call, with exactly its arguments"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_tries_to_inject_a_command_is_refused_before_anything_is_sent() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    let calls = "/tmp/podman-calls";
    let local = tempfile::tempdir().expect("a temporary folder");
    let copy = local.path().join("calls");
    let recorded = |copy: &Path| std::fs::read_to_string(copy).unwrap_or_default();
    let files = core
        .open_files(&key("podman"), Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    for name in HOSTILE {
        for (id, engine) in [
            ("docker", ContainerEngine::Docker),
            ("podman", ContainerEngine::Podman),
            ("rootless", ContainerEngine::Podman),
        ] {
            for action in [
                ContainerAction::Start,
                ContainerAction::Stop,
                ContainerAction::Restart,
            ] {
                let result = core
                    .container_action(&key(id), engine, name, action, Arc::new(NonInteractive))
                    .await;
                assert!(
                    matches!(result, Err(ContainerError::InvalidName { .. })),
                    "{id} {name:?}: {result:?}"
                );
            }
        }
    }
    // No hostile name reached the stand-in (the Podman test may record its own calls meanwhile),
    // and nothing the names say ran on the host.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let after = match files.download(&RemotePath::from(calls), &copy).await {
        Ok(_) => recorded(&copy),
        Err(_) => String::new(),
    };
    for name in HOSTILE {
        assert!(!after.contains(name), "{name:?} reached podman: {after}");
    }
    for payload in ["semicolon", "quote", "dollar", "backquote", "and"] {
        let path = format!("/tmp/pwned-{payload}");
        assert!(!exists(core, "docker", &path).await, "{path} exists");
    }
}

/// `action` on the rootless Podman's container `web`.
async fn rootless_web(core: &Core, action: ContainerAction) -> Result<(), ContainerError> {
    core.container_action(
        &key("rootless"),
        ContainerEngine::Podman,
        "web",
        action,
        Arc::new(NonInteractive),
    )
    .await
}

/// SSH-177: the real Podman, rootless, on an account with no `docker`: it lists its containers
/// from its own JSON, starts, stops and restarts one, and its own error for a container that is
/// not there is passed on.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_rootless_podman_lists_starts_stops_and_restarts_its_containers() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    let HostContainers::Listed { engine, containers } = listed(core, "rootless").await else {
        panic!("rootless Podman did not list");
    };
    assert_eq!(engine, ContainerEngine::Podman, "the account has no docker");
    let web = containers
        .iter()
        .find(|container| container.name == "web")
        .expect("web");
    assert!(web.image.ends_with("spelaion/app:test"), "{}", web.image);
    assert_eq!(web.labels.get("tier").map(String::as_str), Some("web"));
    assert_eq!(web.labels.get("team").map(String::as_str), Some("ops"));
    assert!(web.id.len() >= 12, "{}", web.id);
    let batch = containers
        .iter()
        .find(|container| container.name == "batch")
        .expect("batch");
    assert!(
        matches!(
            batch.state,
            ContainerState::Created | ContainerState::Exited
        ),
        "{:?}",
        batch.state
    );

    rootless_web(core, ContainerAction::Start)
        .await
        .expect("started");
    assert_eq!(
        settled_on(core, "rootless", "web", ContainerState::Running).await,
        ContainerState::Running
    );
    rootless_web(core, ContainerAction::Stop)
        .await
        .expect("stopped");
    assert_eq!(
        settled_on(core, "rootless", "web", ContainerState::Exited).await,
        ContainerState::Exited
    );
    rootless_web(core, ContainerAction::Start)
        .await
        .expect("started again");
    assert_eq!(
        settled_on(core, "rootless", "web", ContainerState::Running).await,
        ContainerState::Running
    );
    rootless_web(core, ContainerAction::Restart)
        .await
        .expect("restarted");
    assert_eq!(
        settled_on(core, "rootless", "web", ContainerState::Running).await,
        ContainerState::Running
    );

    let refused = core
        .container_action(
            &key("rootless"),
            engine,
            "gone",
            ContainerAction::Stop,
            Arc::new(NonInteractive),
        )
        .await;
    assert!(
        matches!(&refused, Err(ContainerError::Failed { message, .. }) if message.contains("no container")),
        "{refused:?}"
    );
}

/// SSH-400: an account whose `docker` is Podman, as the `podman-docker` package leaves it. Its
/// containers are listed as `podman`'s, to the person and to an agent, and an action is Podman's.
#[tokio::test(flavor = "multi_thread")]
async fn a_docker_that_is_podman_is_listed_as_podman() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    let store = spelaionssh_store::Store::open(fixture.dir.path().join("audit.db"))
        .await
        .expect("the audit opens");
    // The account has a `docker`, and it is Podman: with none, this would test nothing. Asked as
    // the listing is, on a channel of its own: a login shell has another `PATH`.
    let version = core
        .agent_run_command(
            &store,
            "test",
            key("podman-docker"),
            "docker --version",
            CommandLimits::default(),
            Withdrawal::never(),
        )
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    let (said, noted) = (
        String::from_utf8_lossy(&version.stdout),
        String::from_utf8_lossy(&version.stderr),
    );
    assert!(said.starts_with("podman version"), "{said:?}, {noted:?}");
    assert!(noted.contains("Emulate Docker CLI"), "{noted:?}");

    let to_an_agent = core
        .agent_containers(&store, "test", key("podman-docker"))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    for (who, listed) in [
        ("the person", listed(core, "podman-docker").await),
        ("an agent", to_an_agent),
    ] {
        let HostContainers::Listed { engine, containers } = listed else {
            panic!("to {who}: {listed:?}");
        };
        assert_eq!(engine, ContainerEngine::Podman, "to {who}");
        assert_eq!(containers.len(), 1, "to {who}: {containers:?}");
        assert_eq!(containers[0].name, "web");
        assert_eq!(
            containers[0].labels.get("tier").map(String::as_str),
            Some("web")
        );
    }
    core.container_action(
        &key("podman-docker"),
        ContainerEngine::Podman,
        "web",
        ContainerAction::Start,
        Arc::new(NonInteractive),
    )
    .await
    .expect("it runs already, which Podman takes as started");
    assert_eq!(
        state_on(core, "podman-docker", "web").await,
        ContainerState::Running
    );
}
