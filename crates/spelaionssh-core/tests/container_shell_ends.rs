//! Closing a container's or a pod's session ends its shell and what runs in it (SSH-349),
//! against testing/docker's real engines: Docker and rootless Podman on a host, a host's
//! `kubectl`, and this machine's `docker` and `kubectl`. An engine leaves the shell running when
//! its client goes, so each test looks for the processes in the container itself, by another
//! way than the session. Without the variables a test says it was skipped, and skipped is not
//! tested. What is sent, and when nothing is, is in `container_shell_closed.rs`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use spelaion_transport::{AuthMethod, ChannelEvent, HopSpec, RouteSpec, connect};
use spelaionssh_config::ConnectionId;
use spelaionssh_core::containers::{
    ContainerEngine, ContainerSession, ContainerTarget, LocalEngines,
};
use spelaionssh_core::kube::{Kubectl, PodTarget};
use spelaionssh_core::{
    Config, ConnectionKey, Core, InputOrigin, KnownHosts, NonInteractive, OutputBatch, SessionId,
    SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(60);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
/// The namespace of the three-pod workload `trio`.
const PANES: &str = "spelaion-panes";

/// Where a session's shell runs, and the other way into it.
enum Place {
    /// A container of the host of containers, on the account whose engine this is.
    Host(ContainerEngine, &'static str),
    /// A pod, through the `kubectl` of a host.
    HostPod(String),
    /// A container of this machine's `docker`, which is testing/docker's daemon.
    Here(LocalEngines),
    /// A pod, through this machine's `kubectl`, with this kubeconfig.
    HerePod(Kubectl, PathBuf, String),
}

struct Fixture {
    core: Core,
    place: Place,
    /// The container of a Docker place.
    docker: &'static str,
    root: spelaionssh_testing::Folder,
}

fn known_hosts(keys: &Path, root: &Path) -> KnownHosts {
    let mut text = String::new();
    for (server, var) in [("dockerhost", env::SSH_DOCKER), ("kubehost", env::SSH_KUBE)] {
        let Ok(address) = std::env::var(var) else {
            continue;
        };
        let (host, port) = address.rsplit_once(':').expect("host:port");
        let file = keys.join("hostkeys").join(server);
        let key = std::fs::read_to_string(file.join("ssh_host_ed25519_key.pub"))
            .unwrap_or_else(|error| panic!("{server}'s host key: {error}"));
        let key: Vec<&str> = key.split_whitespace().take(2).collect();
        text.push_str(&format!("[{host}]:{port} {}\n", key.join(" ")));
    }
    let file = root.join("known_hosts");
    std::fs::write(&file, text).unwrap();
    KnownHosts {
        team_files: Vec::new(),
        user_file: None,
        app_file: file,
    }
}

/// A core whose servers are the host of containers' accounts and the host with `kubectl`.
fn core(keys: &Path, root: &Path) -> Core {
    std::fs::create_dir_all(root.join("servers")).unwrap();
    for (id, var, user) in [
        ("docker", env::SSH_DOCKER, "spelaion"),
        ("rootless", env::SSH_DOCKER, "spelaion-rootless"),
        ("kube", env::SSH_KUBE, "spelaion"),
    ] {
        let Ok(address) = std::env::var(var) else {
            continue;
        };
        let (host, port) = address.rsplit_once(':').expect("host:port");
        std::fs::write(
            root.join(format!("servers/{id}.toml")),
            format!(
                "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\n",
                keys.join("id_ed25519").display()
            ),
        )
        .unwrap();
    }
    Core::new(Config::load(root, &[]), known_hosts(keys, root))
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn on(place: Place, keys: &Path, root: spelaionssh_testing::Folder) -> Fixture {
    Fixture {
        core: core(keys, root.path()),
        place,
        docker: "app",
        root,
    }
}

fn host(engine: ContainerEngine, account: &'static str) -> Option<Fixture> {
    env::address(env::SSH_DOCKER)?;
    let root = spelaionssh_testing::folder();
    Some(on(Place::Host(engine, account), &env::keys()?, root))
}

fn here() -> Option<Fixture> {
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
    let engines = LocalEngines {
        path: None,
        env: vec![
            ("DOCKER_HOST".into(), format!("tcp://{address}")),
            ("DOCKER_TLS_VERIFY".into(), "1".into()),
            (
                "DOCKER_CERT_PATH".into(),
                keys.join("dockertls").display().to_string(),
            ),
        ],
    };
    Some(on(
        Place::Here(engines),
        &keys,
        spelaionssh_testing::folder(),
    ))
}

fn kubectl_program() -> String {
    std::env::var(env::KUBECTL)
        .ok()
        .filter(|program| !program.is_empty())
        .unwrap_or_else(|| "kubectl".into())
}

/// A pod of `trio`, by this machine's `kubectl` with a kubeconfig of the test's own.
async fn here_pod() -> Option<Fixture> {
    let address = env::address(env::KUBE)?;
    let keys = env::keys()?;
    let root = spelaionssh_testing::folder();
    let file = root.path().join("kubeconfig.yaml");
    std::fs::write(
        &file,
        format!(
            "apiVersion: v1\nkind: Config\nclusters:\n\
             - name: test\n  cluster:\n    server: https://{address}\n    insecure-skip-tls-verify: true\n\
             users:\n- name: admin\n  user:\n    token: {}\n\
             contexts:\n- name: admin\n  context:\n    cluster: test\n    user: admin\n\
             current-context: admin\n",
            env::KUBE_ADMIN_TOKEN
        ),
    )
    .unwrap();
    let kubectl = Kubectl::new(&kubectl_program(), Some(file.clone())).expect("kubectl here");
    let pod = a_pod(&kubectl, "admin").await;
    Some(on(Place::HerePod(kubectl, file, pod), &keys, root))
}

async fn host_pod() -> Option<Fixture> {
    env::address(env::SSH_KUBE)?;
    let keys = env::keys()?;
    let mut fixture = on(
        Place::HostPod(String::new()),
        &keys,
        spelaionssh_testing::folder(),
    );
    let kubectl = Kubectl::on_host(&fixture.core, key("kube"), Arc::new(NonInteractive));
    fixture.place = Place::HostPod(a_pod(&kubectl, "test").await);
    Some(fixture)
}

async fn a_pod(kubectl: &Kubectl, context: &str) -> String {
    let workloads = kubectl.workloads(context, PANES).await.unwrap();
    let trio = workloads.iter().find(|w| w.name == "trio").expect("trio");
    let pods = kubectl.pods_of(context, PANES, trio).await.unwrap();
    pods.first().expect("a pod").name.clone()
}

impl Fixture {
    fn open(&self) -> SessionId {
        let shell = ContainerSession::Shell;
        let pod = |context: &str, pod: &str| PodTarget {
            context: context.into(),
            namespace: PANES.into(),
            pod: pod.into(),
            container: None,
            session: shell,
        };
        let container = |engine: ContainerEngine| ContainerTarget {
            engine,
            name: self.container().into(),
            session: shell,
        };
        let asks = Arc::new(NonInteractive);
        match &self.place {
            Place::Host(engine, account) => self
                .core
                .open_container(&key(account), container(*engine), SIZE, asks)
                .expect("opens"),
            Place::HostPod(name) => self
                .core
                .open_pod_on_host(&key("kube"), pod("test", name), SIZE, asks)
                .expect("opens"),
            Place::Here(engines) => self
                .core
                .open_local_container(engines, container(ContainerEngine::Docker), SIZE)
                .expect("opens"),
            Place::HerePod(kubectl, _, name) => self
                .core
                .open_local_pod(kubectl, pod("admin", name), SIZE)
                .expect("opens"),
        }
    }

    fn container(&self) -> &str {
        match &self.place {
            Place::Host(ContainerEngine::Podman, _) => "web",
            Place::Host(ContainerEngine::Docker, _) | Place::Here(_) => self.docker,
            Place::HostPod(name) | Place::HerePod(_, _, name) => name,
        }
    }

    /// What `script` prints, run in the container by its engine without a terminal.
    async fn inside(&self, script: &str) -> String {
        assert!(!script.contains('\''), "{script}");
        let container = self.container();
        let host = |user: &'static str, address: &str, command: String| {
            let address = std::env::var(address).unwrap();
            let root = self.root.path().to_owned();
            async move { run_on(&address, user, &root, &command).await }
        };
        match &self.place {
            Place::Host(engine, account) => {
                let (program, user) = match engine {
                    ContainerEngine::Docker => ("docker", "spelaion"),
                    ContainerEngine::Podman => ("podman", "spelaion-rootless"),
                };
                assert_eq!(*account == "docker", program == "docker");
                let command = format!("{program} exec {container} sh -c '{script}'");
                host(user, env::SSH_DOCKER, command).await
            }
            Place::HostPod(_) => {
                let command = format!(
                    "kubectl exec --context=test --namespace={PANES} {container} -- sh -c '{script}'"
                );
                host("spelaion", env::SSH_KUBE, command).await
            }
            Place::Here(engines) => {
                let mut command = tokio::process::Command::new("docker");
                command.envs(engines.env.iter().map(|(name, value)| (name, value)));
                command.args(["exec", container, "sh", "-c", script]);
                run(command).await
            }
            Place::HerePod(_, file, _) => {
                let mut command = tokio::process::Command::new(kubectl_program());
                command
                    .arg(format!("--kubeconfig={}", file.display()))
                    .arg(format!("--namespace={PANES}"))
                    .args(["exec", container, "--", "sh", "-c", script]);
                run(command).await
            }
        }
    }

    /// Which of `processes` still run in the container. One that ended may stay in the list of
    /// a container whose first program does not collect it: a zombie runs nothing.
    async fn running(&self, processes: &[u32]) -> Vec<u32> {
        let ids: Vec<String> = processes.iter().map(u32::to_string).collect();
        let said = self
            .inside(&format!(
                "for n in {}; do read -r l </proc/$n/stat && case $l in *\") Z \"*) ;; \
                 *) echo $n;; esac; done 2>/dev/null; echo looked",
                ids.join(" ")
            ))
            .await;
        assert!(said.contains("looked"), "{said:?}");
        let said = said.lines().filter_map(|line| line.trim().parse().ok());
        said.collect()
    }

    /// Every process of the container that a session's shell is or started.
    async fn marked(&self) -> Vec<u32> {
        let said = self
            .inside(
                "for p in /proc/[0-9]*; do while IFS= read -r l || [ -n \"$l\" ]; do case $l in \
                 *SPELAION_SESSION=*) echo ${p#/proc/};; esac; done <$p/environ; done 2>/dev/null; \
                 echo looked",
            )
            .await;
        assert!(said.contains("looked"), "{said:?}");
        let said = said.lines().filter_map(|line| line.trim().parse().ok());
        said.collect()
    }

    async fn until_only(&self, processes: &[u32], left: &[u32]) {
        let since = Instant::now();
        loop {
            let running = self.running(processes).await;
            if running == left {
                return;
            }
            assert!(
                since.elapsed() < Duration::from_secs(15),
                "{running:?} of {processes:?} still run, not {left:?}"
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// A shell that answers, and its process id in the container.
    async fn shell(&self) -> Shell {
        let session = self.open();
        let view = View::attach(&self.core, session);
        // What is typed before the engine has attached its input is lost: asked until answered.
        let since = Instant::now();
        while !view.text().contains("rea1dy") {
            assert!(since.elapsed() < LIMIT, "no answer: {:?}", view.text());
            self.type_line(&view, "echo rea$((1))dy");
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let pid = self.pid_of(&view, "echo shell-$$-", "shell").await;
        Shell { session, view, pid }
    }

    fn type_line(&self, view: &View, line: &str) {
        let line = format!("{line}\r").into_bytes();
        self.core
            .write(view.session, line, InputOrigin::View(view.id));
    }

    /// Types `line`, which prints `<name>-<its process id>-`.
    async fn pid_of(&self, view: &View, line: &str, name: &str) -> u32 {
        self.type_line(view, line);
        let since = Instant::now();
        loop {
            let text = view.text();
            let found = text.split(&format!("{name}-")).skip(1).find_map(|said| {
                let (digits, _) = said.split_once('-')?;
                digits.parse().ok()
            });
            if let Some(pid) = found {
                return pid;
            }
            assert!(since.elapsed() < LIMIT, "no {name}: {text:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

struct Shell {
    session: SessionId,
    view: View,
    pid: u32,
}

/// What `command` prints on the server at `address`, over a connection of its own.
async fn run_on(address: &str, user: &str, root: &Path, command: &str) -> String {
    let keys = env::keys().expect("the keys");
    let (host, port) = address.rsplit_once(':').expect("host:port");
    let route = RouteSpec {
        hops: vec![HopSpec {
            host: host.into(),
            port: port.parse().unwrap(),
            user: user.into(),
            auth: vec![AuthMethod::Key],
            identity_file: Some(keys.join("id_ed25519")),
            password: None,
            command: None,
            certificate: None,
        }],
        ..Default::default()
    };
    let known = KnownHosts {
        team_files: Vec::new(),
        user_file: None,
        app_file: root.join("known_hosts"),
    };
    let connection = connect(&route, &known, Arc::new(NonInteractive), |_| {})
        .await
        .expect("the host");
    let mut channel = connection.open_session().await.expect("a channel");
    channel.exec(command).await.expect("the command");
    let mut out = Vec::new();
    while let Some(event) = tokio::time::timeout(LIMIT, channel.next())
        .await
        .expect("the command ends")
    {
        if let ChannelEvent::Data(bytes) = event {
            out.extend_from_slice(&bytes);
        }
    }
    connection.close().await;
    String::from_utf8_lossy(&out).into_owned()
}

async fn run(mut command: tokio::process::Command) -> String {
    // No console window on the computer the tests run on.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let ran = tokio::time::timeout(LIMIT, command.stdin(std::process::Stdio::null()).output());
    let ran = ran
        .await
        .expect("the engine ends")
        .expect("the engine runs");
    String::from_utf8_lossy(&ran.stdout).into_owned()
}

#[derive(Default)]
struct Seen {
    bytes: Mutex<Vec<u8>>,
    core: Mutex<Option<(Core, ViewId, SessionId)>>,
}

struct Sink(Arc<Seen>);

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        let asks = batch.bytes.windows(4).any(|window| window == b"\x1b[6n");
        self.0.bytes.lock().unwrap().extend(batch.bytes);
        if let Some((core, view, session)) = self.0.core.lock().unwrap().as_ref() {
            core.acknowledge(*view, end);
            // As the window's terminal does.
            if asks {
                core.write(*session, b"\x1b[1;1R".to_vec(), InputOrigin::View(*view));
            }
        }
        Ok(())
    }
    fn screen(&self, drawing: Vec<u8>) -> Result<(), ViewGone> {
        self.0.bytes.lock().unwrap().extend(drawing);
        Ok(())
    }
    fn state(&self, _state: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
}

struct View {
    seen: Arc<Seen>,
    id: ViewId,
    session: SessionId,
}

impl View {
    fn attach(core: &Core, session: SessionId) -> View {
        let seen = Arc::new(Seen::default());
        let id = core
            .attach(session, Arc::new(Sink(seen.clone())))
            .expect("the session is there");
        *seen.core.lock().unwrap() = Some((core.clone(), id, session));
        View { seen, id, session }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen.bytes.lock().unwrap()).into_owned()
    }
}

/// Closes one of two sessions of a container with a program running in it: its shell and the
/// program end; what it left running on purpose and the other session go on.
async fn closing_ends_its_shell_only(on: Fixture) {
    let closed = on.shell().await;
    let other = on.shell().await;
    let kept = on
        .pid_of(
            &closed.view,
            "$(command -v setsid || echo busybox setsid) sh -c 'echo kept-$$-; exec sleep 300' </dev/null &",
            "kept",
        )
        .await;
    let program = on
        .pid_of(
            &closed.view,
            "sh -c 'echo front-$$-; exec sleep 1000'",
            "front",
        )
        .await;
    let all = [closed.pid, program, kept, other.pid];
    assert_eq!(on.running(&all).await, all);

    on.core.close(closed.session);
    on.until_only(&all, &[kept, other.pid]).await;
    // The other one still answers.
    on.type_line(&other.view, "echo still-$((6*7))");
    let since = Instant::now();
    while !other.view.text().contains("still-42") {
        assert!(since.elapsed() < LIMIT, "{:?}", other.view.text());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    on.core.close(other.session);
    on.until_only(&all, &[kept]).await;
    on.inside(&format!("kill -9 {kept}")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_s_docker() {
    if let Some(on) = host(ContainerEngine::Docker, "docker") {
        closing_ends_its_shell_only(on).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_s_rootless_podman() {
    if let Some(on) = host(ContainerEngine::Podman, "rootless") {
        closing_ends_its_shell_only(on).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pod_through_a_host_s_kubectl() {
    if let Some(on) = host_pod().await {
        closing_ends_its_shell_only(on).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn this_machine_s_docker() {
    if let Some(on) = here() {
        closing_ends_its_shell_only(on).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pod_through_this_machine_s_kubectl() {
    if let Some(on) = here_pod().await {
        closing_ends_its_shell_only(on).await;
    }
}

/// Quitting the app ends them all at once.
#[tokio::test(flavor = "multi_thread")]
async fn quitting_ends_every_shell() {
    let Some(on) = host(ContainerEngine::Docker, "docker") else {
        return;
    };
    let mut pids = Vec::new();
    for _ in 0..5 {
        pids.push(on.shell().await.pid);
    }
    let since = Instant::now();
    on.core.end_container_shells(Duration::from_secs(10)).await;
    println!("ended in {:?}", since.elapsed());
    assert_eq!(on.running(&pids).await, Vec::<u32>::new());
}

/// Sessions closed at each moment of their opening: whether the engine had started the shell
/// yet or not, none stays. In a container where no other test of this file opens one; those that
/// another run of the tests has there meanwhile end too.
async fn closing_as_it_opens_leaves_none(mut on: Fixture) {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _alone = ONE_AT_A_TIME.lock().await;
    on.docker = "talker";
    let before = on.marked().await;
    // The first has to connect: closed before that, its command is never sent.
    let first = on.shell().await;
    assert!(on.marked().await.contains(&first.pid));
    // Five at a time: thirty at once are a load of the test's own, under which an engine held to
    // 0.2 of a CPU does not run one ending in the 5 s the core gives it.
    for step in 0..30 {
        let session = on.open();
        tokio::time::sleep(Duration::from_millis(step * 20)).await;
        on.core.close(session);
        if step % 5 == 4 {
            on.core.end_container_shells(LIMIT).await;
        }
    }
    // One that the engine starts late would show now.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let since = Instant::now();
    loop {
        let mut left = on.marked().await;
        left.retain(|pid| !before.contains(pid));
        if left.is_empty() {
            return;
        }
        assert!(since.elapsed() < Duration::from_secs(20), "{left:?} go on");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_s_docker_closed_as_it_opens() {
    if let Some(on) = host(ContainerEngine::Docker, "docker") {
        closing_as_it_opens_leaves_none(on).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn this_machine_s_docker_closed_as_it_opens() {
    if let Some(on) = here() {
        closing_as_it_opens_leaves_none(on).await;
    }
}
