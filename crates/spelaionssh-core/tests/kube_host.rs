//! A cluster through an SSH connection that has `kubectl` (SSH-104, CONT-10, ADR-015), against
//! testing/docker's `kubehost` behind both bastions (`--profile kube`): the host's own
//! `kubectl` and kubeconfig browse the k3s, its account decides what is allowed, a host with no
//! `kubectl` says so, and a name that tries to become a command is refused before the host is
//! asked (ADR-022). A pod's shell and its logs open there as sessions, and its container's
//! files in the explorer and the transfer queue (SSH-105). Without testing/docker's
//! variables a test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::containers::ContainerSession;
use spelaionssh_core::files::RemotePath;
use spelaionssh_core::kube::{
    KubeError, Kubectl, NamespacePhase, OpenAllError, PodPhase, PodTarget, WorkloadKind,
};
use spelaionssh_core::{
    Config, Core, DisconnectReason, GroupError, InputOrigin, Joining, KnownHosts, NonInteractive,
    OutputBatch, SessionId, SessionKind, SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

const APPS: &str = "spelaion-apps";
/// The namespace of the three-pod workload `trio` (SSH-100).
const PANES: &str = "spelaion-panes";

/// The names an attacker would try, as contexts and namespaces: each would leave
/// `/tmp/pwned-<n>` if a shell read it.
const HOSTILE: [&str; 6] = [
    "test; touch /tmp/pwned-1",
    "a'b; touch /tmp/pwned-2 #",
    "$(touch /tmp/pwned-3)",
    "`touch /tmp/pwned-4`",
    "test && touch /tmp/pwned-5",
    "-o=yaml|touch /tmp/pwned-6",
];

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A core whose servers are `kubehost`'s three accounts, behind both bastions.
fn core(root: &Path, keys: &Path, bastion: &str) -> Core {
    let key = keys.join("id_ed25519");
    let (host, port) = bastion.rsplit_once(':').unwrap();
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    let (kubehost, kube_port) = env::inside::KUBEHOST.rsplit_once(':').unwrap();
    write(
        root,
        "tunnels/route.toml",
        &format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
             auth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\n\
             port = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
            user = env::SSH_USER,
            key = key.display(),
        ),
    );
    for (id, user, env) in [
        ("admin", "spelaion", ""),
        ("reader", "spelaion-reader", ""),
        ("nokubectl", "spelaion-nokubectl", ""),
        // The admin's account as a production server, which asks before joining a group.
        ("prodadmin", "spelaion", "env = \"prod\"\n"),
    ] {
        write(
            root,
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"{kubehost}\"\nport = {kube_port}\nuser = \"{user}\"\n\
                 tunnel = \"route\"\nauth = [\"key\"]\nidentity_file = '{}'\n{env}",
                key.display()
            ),
        );
    }
    Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(keys.join("known_hosts")),
            app_file: root.join("app_known_hosts"),
        },
    )
}

fn on(core: &Core, id: &str) -> Kubectl {
    Kubectl::on_host(
        core,
        ConnectionKey::personal(ConnectionId::new(id)),
        Arc::new(NonInteractive),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hosts_kubectl_browses_the_cluster_through_both_bastions() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(_) = env::address(env::SSH_KUBE) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path(), &keys, &bastion);
    let admin = on(&core, "admin");

    // The host's own kubeconfig: its one context.
    assert_eq!(admin.contexts().await.unwrap(), ["test"]);
    let namespaces = admin.namespaces("test").await.unwrap();
    assert!(
        namespaces
            .iter()
            .any(|n| n.name == APPS && n.phase == NamespacePhase::Active),
        "{namespaces:?}"
    );
    let workloads = admin.workloads("test", APPS).await.unwrap();
    let kinds: Vec<(WorkloadKind, &str)> = workloads
        .iter()
        .map(|w| (w.kind, w.name.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            (WorkloadKind::Deployment, "web"),
            (WorkloadKind::StatefulSet, "db"),
            (WorkloadKind::DaemonSet, "agent"),
            (WorkloadKind::Job, "once"),
        ]
    );
    let pods = admin.pods_of("test", APPS, &workloads[0]).await.unwrap();
    assert_eq!(pods.len(), 2);
    assert!(pods.iter().all(|pod| pod.phase == PodPhase::Running));

    // The host's account decides: the reader's kubeconfig reads one namespace.
    let reader = on(&core, "reader");
    assert_eq!(reader.workloads("test", APPS).await.unwrap().len(), 4);
    match reader.workloads("test", "spelaion-secret").await {
        Err(KubeError::Forbidden { message }) => {
            assert!(message.contains("forbidden"), "{message}")
        }
        other => panic!("{other:?}"),
    }

    // No kubectl on the host's PATH.
    assert!(matches!(
        on(&core, "nokubectl").namespaces("test").await,
        Err(KubeError::NotInstalled { .. })
    ));
}

/// A cluster entry that names a server (SSH-102): its pods through that server's `kubectl`,
/// in the person's own context for it, never the person's own `kubectl`.
#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_entry_that_names_a_server_uses_that_servers_kubectl() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(_) = env::address(env::SSH_KUBE) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "user.toml",
        "[vars]
kube_context = \"test\"
",
    );
    write(
        dir.path(),
        "clusters/apps.toml",
        "schema_version = 1
context = \"${user.kube_context}\"
namespace = \"spelaion-apps\"
         server = \"admin\"
[selector]
app = \"web\"
",
    );
    let core = core(dir.path(), &keys, &bastion);
    let cluster = core
        .resolve_cluster(&spelaionssh_config::ClusterKey::personal("apps"))
        .unwrap();
    // A program this machine does not have: the entry never runs it.
    let settings = spelaionssh_config::KubernetesSettings {
        kubectl: "no-such-kubectl-here".into(),
        kubeconfig: String::new(),
    };
    let kubectl = Kubectl::for_cluster(&core, &cluster, &settings, Arc::new(NonInteractive))
        .expect("the server's kubectl");
    let pods = kubectl.cluster_pods(&cluster).await.unwrap();
    assert_eq!(pods.len(), 2, "{pods:?}");
    assert!(pods.iter().all(|pod| pod.name.starts_with("web-")));
}

/// ADR-022's hostile names, as contexts, namespaces and selector values: refused before the
/// host is asked, and nothing they say ran there.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_tries_to_become_a_command_never_reaches_the_host() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(_) = env::address(env::SSH_KUBE) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path(), &keys, &bastion);
    let admin = on(&core, "admin");
    for name in HOSTILE {
        assert!(
            matches!(admin.namespaces(name).await, Err(KubeError::BadName { .. })),
            "context {name:?}"
        );
        assert!(
            matches!(
                admin.workloads("test", name).await,
                Err(KubeError::BadName { .. })
            ),
            "namespace {name:?}"
        );
        let selector = std::collections::BTreeMap::from([("app".to_owned(), name.to_owned())]);
        assert!(
            matches!(
                admin.pods("test", APPS, Some(&selector)).await,
                Err(KubeError::BadName { .. })
            ),
            "selector {name:?}"
        );
    }
    // The channel works, and nothing the names say ran on the host.
    assert!(admin.workloads("test", APPS).await.is_ok());
    let files = core
        .open_files(
            &ConnectionKey::personal(ConnectionId::new("admin")),
            Arc::new(NonInteractive),
        )
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    for n in 1..=HOSTILE.len() {
        let path = format!("/tmp/pwned-{n}");
        assert!(
            files.stat(&RemotePath::from(path.as_str())).await.is_err(),
            "{path} exists"
        );
    }
}

const LIMIT: Duration = Duration::from_secs(60);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// A view that keeps what it got, acknowledging it.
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

    async fn until_text(&self, needle: &str) {
        self.until(needle, |view| view.text().contains(needle))
            .await;
    }

    async fn until_disconnected(&self) -> SessionState {
        self.until("the end", |view| {
            matches!(view.last_state(), Some(SessionState::Disconnected { .. }))
        })
        .await;
        self.last_state().unwrap()
    }
}

fn pod(
    namespace: &str,
    pod: &str,
    container: Option<&str>,
    session: ContainerSession,
) -> PodTarget {
    PodTarget {
        context: "test".into(),
        namespace: namespace.into(),
        pod: pod.into(),
        container: container.map(Into::into),
        session,
    }
}

/// The SSH-104's "done when": through both bastions, a shell in a pod's container, run by the
/// host's `kubectl`, takes what is typed and ends as its program says while the pod runs on;
/// a finished pod's logs are shown and the session says the pod no longer runs; and the
/// host's account decides: the reader may list the pods but not get a shell in one.
#[tokio::test(flavor = "multi_thread")]
async fn a_pods_shell_and_logs_open_through_the_hosts_kubectl() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(_) = env::address(env::SSH_KUBE) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path(), &keys, &bastion);
    let admin = ConnectionKey::personal(ConnectionId::new("admin"));
    let workloads = on(&core, "admin").workloads("test", APPS).await.unwrap();
    let pods_of = |name: &str| {
        let workload = workloads.iter().find(|w| w.name == name).unwrap().clone();
        let kubectl = on(&core, "admin");
        async move { kubectl.pods_of("test", APPS, &workload).await.unwrap() }
    };
    let web = pods_of("web").await[0].name.clone();

    // A shell in the web pod's sidecar: its own container, and what is typed reaches it.
    let shell = core
        .open_pod_on_host(
            &admin,
            pod(APPS, &web, Some("sidecar"), ContainerSession::Shell),
            SIZE,
            Arc::new(NonInteractive),
        )
        .expect("opens");
    let view = View::attach(&core, shell);
    view.until("connected", |view| {
        view.last_state() == Some(SessionState::Connected)
    })
    .await;
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == shell)
        .expect("listed");
    assert_eq!(summary.kind, SessionKind::ContainerShell);
    assert_eq!(summary.name, format!("{web}/sidecar"));
    // The prompt first: what is typed before the shell reads it may be lost (SSH-184).
    view.until("a prompt", |view| view.text().contains('#'))
        .await;
    core.write(
        shell,
        b"echo inside-$((6*7)) $(stty size) $HOSTNAME\n".to_vec(),
        InputOrigin::View(view.id),
    );
    view.until_text(&format!("inside-42 24 80 {web}")).await;
    // The shell exits; the pod runs on: the session ended, with the shell's status.
    core.write(shell, b"exit 3\n".to_vec(), InputOrigin::View(view.id));
    assert_eq!(
        view.until_disconnected().await,
        SessionState::Disconnected {
            reason: DisconnectReason::Ended {
                exit_status: Some(3)
            }
        }
    );
    core.close(shell);

    // The finished job's logs: what it said, then the pod does not run.
    let once = pods_of("once").await[0].name.clone();
    let logs = core
        .open_pod_on_host(
            &admin,
            pod(APPS, &once, None, ContainerSession::Logs),
            SIZE,
            Arc::new(NonInteractive),
        )
        .expect("opens");
    let view = View::attach(&core, logs);
    view.until_text("done").await;
    assert!(
        matches!(
            view.until_disconnected().await,
            SessionState::Disconnected {
                reason: DisconnectReason::ContainerEnded { .. }
            }
        ),
        "{:?}",
        view.last_state()
    );
    assert_eq!(
        core.sessions()
            .into_iter()
            .find(|summary| summary.session == logs)
            .map(|summary| summary.kind),
        Some(SessionKind::ContainerLogs)
    );
    core.close(logs);

    // The reader may list the pods, not exec in one: kubectl says so, and the session ends.
    let reader = ConnectionKey::personal(ConnectionId::new("reader"));
    let refused = core
        .open_pod_on_host(
            &reader,
            pod(APPS, &web, Some("main"), ContainerSession::Shell),
            SIZE,
            Arc::new(NonInteractive),
        )
        .expect("opens");
    let view = View::attach(&core, refused);
    match view.until_disconnected().await {
        SessionState::Disconnected {
            reason: DisconnectReason::Ended { exit_status },
        } => assert_ne!(exit_status, Some(0)),
        other => panic!("{other:?}"),
    }
    assert!(view.text().contains("forbidden"), "{}", view.text());
    core.close(refused);
}

/// ADR-022's hostile names as a pod session's context, namespace, pod and container: refused
/// before anything is sent, no session opened, and nothing they say ran on the host.
#[tokio::test(flavor = "multi_thread")]
async fn a_pod_name_that_tries_to_become_a_command_opens_no_session() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(_) = env::address(env::SSH_KUBE) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path(), &keys, &bastion);
    let admin = ConnectionKey::personal(ConnectionId::new("admin"));
    for name in HOSTILE {
        for session in [ContainerSession::Shell, ContainerSession::Logs] {
            for target in [
                PodTarget {
                    context: name.into(),
                    ..pod(APPS, "web", None, session)
                },
                pod(name, "web", None, session),
                pod(APPS, name, None, session),
                pod(APPS, "web", Some(name), session),
            ] {
                assert!(
                    matches!(
                        core.open_pod_on_host(
                            &admin,
                            target.clone(),
                            SIZE,
                            Arc::new(NonInteractive)
                        ),
                        Err(KubeError::BadName { .. })
                    ),
                    "{target:?}"
                );
            }
        }
    }
    assert!(core.sessions().is_empty(), "no session was opened");
    let files = core
        .open_files(&admin, Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    for n in 1..=HOSTILE.len() {
        let path = format!("/tmp/pwned-{n}");
        assert!(
            files.stat(&RemotePath::from(path.as_str())).await.is_err(),
            "{path} exists"
        );
    }
}

/// SSH-100's "done when", in the core: the three pods of a workload open together, each a
/// session of the host's `kubectl`, all in one new input group, and one line typed in one of
/// them reaches the three. A production host joins only once the person agreed: asked for
/// nothing, none of its sessions is left open.
#[tokio::test(flavor = "multi_thread")]
async fn a_workloads_pods_open_together_in_one_input_group() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(_) = env::address(env::SSH_KUBE) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path(), &keys, &bastion);
    let admin = ConnectionKey::personal(ConnectionId::new("admin"));
    let kubectl = on(&core, "admin");
    let workloads = kubectl.workloads("test", PANES).await.unwrap();
    let trio = workloads.iter().find(|w| w.name == "trio").expect("trio");
    let pods = kubectl.pods_of("test", PANES, trio).await.unwrap();
    assert_eq!(pods.len(), 3, "{pods:?}");
    let targets: Vec<PodTarget> = pods
        .iter()
        .map(|p| pod(PANES, &p.name, None, ContainerSession::Shell))
        .collect();

    // A production host, nobody asked: refused, and nothing is left open.
    let prod = ConnectionKey::personal(ConnectionId::new("prodadmin"));
    assert!(
        matches!(
            core.open_pods_grouped(
                &prod,
                targets.clone(),
                SIZE,
                Joining::NotAsked,
                Arc::new(NonInteractive)
            ),
            Err(OpenAllError::Group(GroupError::MustAsk { .. }))
        ),
        "a production host asks first"
    );
    assert!(core.sessions().is_empty(), "no session was left open");
    assert!(core.groups().is_empty(), "no group was left");
    assert!(matches!(
        core.open_pods_grouped(
            &admin,
            Vec::new(),
            SIZE,
            Joining::NotAsked,
            Arc::new(NonInteractive)
        ),
        Err(OpenAllError::NoPods)
    ));

    let (group, sessions) = core
        .open_pods_grouped(
            &admin,
            targets,
            SIZE,
            Joining::NotAsked,
            Arc::new(NonInteractive),
        )
        .expect("opens");
    assert_eq!(sessions.len(), 3);
    let groups = core.groups();
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!(groups[0].group, group);
    assert_eq!(groups[0].members, sessions, "in the order of the pods");
    let views: Vec<View> = sessions
        .iter()
        .map(|session| View::attach(&core, *session))
        .collect();
    for view in &views {
        view.until("connected", |view| {
            view.last_state() == Some(SessionState::Connected)
        })
        .await;
        // What is typed before a shell prints its prompt may be lost (SSH-184).
        view.until("a prompt", |view| view.text().contains('#'))
            .await;
    }
    core.write(
        sessions[0],
        b"echo together-$((6*7)) $HOSTNAME\n".to_vec(),
        InputOrigin::View(views[0].id),
    );
    for (view, pod) in views.iter().zip(&pods) {
        view.until_text(&format!("together-42 {}", pod.name)).await;
    }
    for session in sessions {
        core.close(session);
    }
}

/// Waits until transfer `id` is done, failed or cancelled.
async fn transfer_ended(
    transfers: &spelaionssh_core::transfers::Transfers,
    id: spelaionssh_core::transfers::TransferId,
) -> spelaionssh_core::transfers::TransferState {
    use spelaionssh_core::transfers::TransferState;
    let mut events = transfers.subscribe();
    tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            if let Some(
                state @ (TransferState::Done { .. }
                | TransferState::Failed { .. }
                | TransferState::Cancelled),
            ) = transfers.state(id)
            {
                return state;
            }
            let _ = tokio::time::timeout(Duration::from_secs(1), events.recv()).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "transfer {id:?} did not end in 120 s: {:?}",
            transfers.state(id)
        )
    })
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// SSH-105's "done when" (CONT-5 for pods): through both bastions, the files of the web pod's
/// sidecar, run by the host's `kubectl`, are listed, and a 3 MiB file and a folder go up and
/// come back through the transfer queue; the container's own `sha256sum` agrees with this
/// machine's. They are that container's, not the pod's other one. An upload the pod cannot
/// write fails in time (SSH-228). The host's account decides
/// (the reader gets no files), and a hostile name opens nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_pods_files_are_listed_and_transferred_through_the_hosts_kubectl() {
    use spelaionssh_core::files::FilesError;
    use spelaionssh_core::transfers::{Job, TransferState, WhenExists};
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(_) = env::address(env::SSH_KUBE) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path(), &keys, &bastion);
    let admin = ConnectionKey::personal(ConnectionId::new("admin"));
    let workloads = on(&core, "admin").workloads("test", APPS).await.unwrap();
    let web = workloads.iter().find(|w| w.name == "web").unwrap().clone();
    let web = on(&core, "admin")
        .pods_of("test", APPS, &web)
        .await
        .unwrap()[0]
        .name
        .clone();
    let sidecar = pod(APPS, &web, Some("sidecar"), ContainerSession::Shell);

    let files = Arc::new(
        core.open_pod_files(&admin, &sidecar, Arc::new(NonInteractive))
            .await
            .unwrap_or_else(|error| panic!("{error}")),
    );
    assert_eq!(files.container(), Some(format!("{web}/sidecar").as_str()));
    assert!(files.unavailable().is_empty(), "alpine has every program");
    let base = format!("/tmp/spelaion-pod-{}", std::process::id());
    let at = |name: &str| RemotePath::from(format!("{base}/{name}").as_str());
    let _ = files.remove_tree(&RemotePath::from(base.as_str())).await;
    files
        .make_folder(&RemotePath::from(base.as_str()))
        .await
        .unwrap();

    let here = tempfile::tempdir().unwrap();
    let blob: Vec<u8> = (0..3 * 1024 * 1024u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    std::fs::write(here.path().join("blob.bin"), &blob).unwrap();
    let tree = here.path().join("tree");
    std::fs::create_dir_all(tree.join("inner")).unwrap();
    std::fs::write(tree.join("one.txt"), "one\n").unwrap();
    std::fs::write(tree.join("inner").join("two.txt"), "two\n").unwrap();
    let transfers = core.transfers();
    for (local, remote) in [
        (here.path().join("blob.bin"), at("blob.bin")),
        (tree.clone(), at("tree")),
    ] {
        let id = transfers.add(
            admin.clone(),
            files.clone(),
            Job::Upload { local, remote },
            WhenExists::Replace,
        );
        assert!(
            matches!(
                transfer_ended(transfers, id).await,
                TransferState::Done { .. }
            ),
            "{:?}",
            transfers.state(id)
        );
    }
    let mut names: Vec<String> = files
        .list_all(&RemotePath::from(base.as_str()))
        .await
        .unwrap()
        .iter()
        .map(|entry| String::from_utf8_lossy(&entry.name).into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["blob.bin", "tree"]);
    assert_eq!(
        files.stat(&at("blob.bin")).await.unwrap().size,
        Some(blob.len() as u64)
    );

    // The container's own sha256sum, in a shell of the same container.
    let shell = core
        .open_pod_on_host(&admin, sidecar.clone(), SIZE, Arc::new(NonInteractive))
        .expect("opens");
    let view = View::attach(&core, shell);
    view.until("a prompt", |view| view.text().contains('#'))
        .await;
    core.write(
        shell,
        format!("echo sum-$(sha256sum {base}/blob.bin | cut -c1-64)-end\n").into_bytes(),
        InputOrigin::View(view.id),
    );
    view.until_text(&format!("sum-{}-end", sha256(&blob))).await;
    core.close(shell);

    // Back down, compared byte for byte.
    let back = here.path().join("back");
    std::fs::create_dir_all(&back).unwrap();
    for name in ["blob.bin", "tree"] {
        let id = transfers.add(
            admin.clone(),
            files.clone(),
            Job::Download {
                remote: at(name),
                local: back.join(name),
            },
            WhenExists::Replace,
        );
        assert!(
            matches!(
                transfer_ended(transfers, id).await,
                TransferState::Done { .. }
            ),
            "{:?}",
            transfers.state(id)
        );
    }
    assert_eq!(
        sha256(&std::fs::read(back.join("blob.bin")).unwrap()),
        sha256(&blob)
    );
    assert_eq!(
        std::fs::read_to_string(back.join("tree").join("inner").join("two.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(
        std::fs::read_to_string(back.join("tree").join("one.txt")).unwrap(),
        "one\n"
    );

    // SSH-228: an upload whose command ends before reading it all (the pod cannot create a
    // file in /proc) fails in time with the reason, larger than a channel's window, and the
    // files still work afterwards.
    std::fs::write(
        here.path().join("big.bin"),
        blob.iter()
            .cycle()
            .take(8 * 1024 * 1024)
            .copied()
            .collect::<Vec<u8>>(),
    )
    .unwrap();
    let started = std::time::Instant::now();
    let id = transfers.add(
        admin.clone(),
        files.clone(),
        Job::Upload {
            local: here.path().join("big.bin"),
            remote: RemotePath::from("/proc/spelaion-cannot-write-228"),
        },
        WhenExists::Replace,
    );
    match transfer_ended(transfers, id).await {
        TransferState::Failed { failure } => {
            let said = format!("{failure:?}");
            assert!(
                said.contains("spelaion-cannot-write-228")
                    || said.contains("can't create")
                    || said.contains("No such file")
                    || said.contains("Permission denied"),
                "{said}"
            );
        }
        other => panic!("an upload into /proc: {other:?}"),
    }
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "it failed in {:?}",
        started.elapsed()
    );
    assert_eq!(
        files
            .upload(&here.path().join("blob.bin"), &at("after.bin"))
            .await
            .unwrap(),
        blob.len() as u64
    );

    // The pod's other container has a file system of its own: none of it is there.
    let main = core
        .open_pod_files(
            &admin,
            &pod(APPS, &web, Some("main"), ContainerSession::Shell),
            Arc::new(NonInteractive),
        )
        .await
        .unwrap();
    assert!(main.stat(&at("blob.bin")).await.is_err(), "not in main");

    // The host's account decides: the reader may not exec in a pod.
    match core
        .open_pod_files(
            &ConnectionKey::personal(ConnectionId::new("reader")),
            &sidecar,
            Arc::new(NonInteractive),
        )
        .await
    {
        Err(FilesError::Failed { message, .. }) => {
            assert!(message.contains("forbidden"), "{message}")
        }
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("the reader got a pod's files"),
    }

    // A name that tries to become a command is refused before anything is sent.
    for name in HOSTILE {
        for target in [
            PodTarget {
                context: name.into(),
                ..sidecar.clone()
            },
            PodTarget {
                namespace: name.into(),
                ..sidecar.clone()
            },
            PodTarget {
                pod: name.into(),
                ..sidecar.clone()
            },
            PodTarget {
                container: Some(name.into()),
                ..sidecar.clone()
            },
        ] {
            assert!(
                core.open_pod_files(&admin, &target, Arc::new(NonInteractive))
                    .await
                    .is_err(),
                "{target:?}"
            );
        }
    }
    assert_eq!(
        files
            .list_all(&RemotePath::from("/tmp"))
            .await
            .unwrap()
            .iter()
            .filter(|entry| entry.name.starts_with(b"pwned-"))
            .count(),
        0,
        "no hostile name ran in the container"
    );

    files
        .remove_tree(&RemotePath::from(base.as_str()))
        .await
        .unwrap();
}
