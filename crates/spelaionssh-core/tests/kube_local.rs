//! A pod's session through this machine's own `kubectl` (SSH-101, CONT-8), against
//! testing/docker's k3s (`--profile kube`): a workload's three pods opened together in one input
//! group, where one typed line reaches the three, and a pod's followed logs. Names that could
//! become arguments open nothing. The person's kubeconfig is never read: the test writes its
//! own. Without testing/docker's variables a test says it was skipped, and skipped is not
//! tested.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use spelaionssh_core::containers::ContainerSession;
use spelaionssh_core::kube::{KubeError, Kubectl, OpenAllError, PodTarget};
use spelaionssh_core::{
    Config, Core, InputOrigin, KnownHosts, OutputBatch, SessionId, SessionState, TerminalSize,
    ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(60);
/// How long the output stays quiet before the test types, as a person would wait.
const QUIET: Duration = Duration::from_millis(500);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// The namespace of the three-pod workload `trio` (SSH-100).
const PANES: &str = "spelaion-panes";

/// A kubeconfig of the test's own: the context `admin` on the cluster at `address`.
fn kubeconfig(dir: &Path, address: &str) -> PathBuf {
    let text = format!(
        "apiVersion: v1\nkind: Config\nclusters:\n\
         - name: test\n  cluster:\n    server: https://{address}\n    insecure-skip-tls-verify: true\n\
         users:\n- name: admin\n  user:\n    token: {admin}\n\
         contexts:\n- name: admin\n  context:\n    cluster: test\n    user: admin\n\
         current-context: admin\n",
        admin = env::KUBE_ADMIN_TOKEN,
    );
    let file = dir.join("kubeconfig.yaml");
    std::fs::write(&file, text).unwrap();
    file
}

fn kubectl_program() -> String {
    std::env::var(env::KUBECTL)
        .ok()
        .filter(|program| !program.is_empty())
        .unwrap_or_else(|| "kubectl".into())
}

fn core(root: &Path) -> Core {
    Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: root.join("app_known_hosts"),
        },
    )
}

fn target(pod: &str, session: ContainerSession) -> PodTarget {
    PodTarget {
        context: "admin".into(),
        namespace: PANES.into(),
        pod: pod.into(),
        container: None,
        session,
    }
}

/// A view that keeps what it got, acknowledging it.
#[derive(Default)]
struct Seen {
    bytes: Mutex<Vec<u8>>,
    /// When the last output came.
    last: Mutex<Option<Instant>>,
    states: Mutex<Vec<SessionState>>,
    core: Mutex<Option<(Core, ViewId, SessionId)>>,
}

struct Sink(Arc<Seen>);

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        self.0.bytes.lock().unwrap().extend(batch.bytes);
        *self.0.last.lock().unwrap() = Some(Instant::now());
        if let Some((core, view, session)) = self.0.core.lock().unwrap().as_ref() {
            // As xterm.js does: a terminal answers where its cursor is (ConPTY asks first).
            if self.0.bytes.lock().unwrap().ends_with(b"\x1b[6n") {
                core.write(*session, b"\x1b[1;1R".to_vec(), InputOrigin::View(*view));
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

    /// Whether nothing has come for `quiet`.
    fn quiet_for(&self, quiet: Duration) -> bool {
        self.seen
            .last
            .lock()
            .unwrap()
            .is_some_and(|last| last.elapsed() >= quiet)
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
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workloads_pods_open_through_this_machines_kubectl_in_one_group() {
    let Some(address) = env::address(env::KUBE) else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let file = kubeconfig(dir.path(), &address);
    let kubectl = Kubectl::new(&kubectl_program(), Some(file)).expect("kubectl here");
    let core = core(dir.path());
    let workloads = kubectl.workloads("admin", PANES).await.unwrap();
    let trio = workloads.iter().find(|w| w.name == "trio").expect("trio");
    let pods = kubectl.pods_of("admin", PANES, trio).await.unwrap();
    assert_eq!(pods.len(), 3, "{pods:?}");

    // A hostile name, or none at all, opens nothing.
    let mut hostile: Vec<PodTarget> = pods
        .iter()
        .map(|p| target(&p.name, ContainerSession::Shell))
        .collect();
    hostile.push(target("web; touch /tmp/pwned", ContainerSession::Shell));
    assert!(matches!(
        core.open_local_pods_grouped(&kubectl, hostile, SIZE),
        Err(OpenAllError::Kube(KubeError::BadName { .. }))
    ));
    assert!(matches!(
        core.open_local_pods_grouped(&kubectl, Vec::new(), SIZE),
        Err(OpenAllError::NoPods)
    ));
    assert!(core.sessions().is_empty(), "nothing was opened");

    let targets = pods
        .iter()
        .map(|p| target(&p.name, ContainerSession::Shell))
        .collect();
    let (group, sessions) = core
        .open_local_pods_grouped(&kubectl, targets, SIZE)
        .expect("opens");
    let groups = core.groups();
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!((groups[0].group, &groups[0].members), (group, &sessions));
    let views: Vec<View> = sessions
        .iter()
        .map(|session| View::attach(&core, *session))
        .collect();
    // Typed as a person would: once every prompt shows and the output has been quiet a
    // moment. Typed the moment the prompts showed, one run in four of the whole workspace lost
    // a pod's first 10 bytes even with the core's hold (SSH-214): a shell that does not run
    // for longer than the hold after its question was answered loses them, and nothing marks
    // when it reads the answer (SSH-234, `tests/local_containers.rs`'s `limited`).
    for view in &views {
        view.until("a prompt", |view| view.text().contains('#'))
            .await;
    }
    for view in &views {
        view.until("quiet output", |view| view.quiet_for(QUIET))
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
    core.end_container_shells(LIMIT).await;

    // A pod's followed logs: trio's pods print nothing, so its session simply opens and stays.
    let logs = core
        .open_local_pod(
            &kubectl,
            target(&pods[0].name, ContainerSession::Logs),
            SIZE,
        )
        .expect("opens");
    let view = View::attach(&core, logs);
    view.until("connected", |view| {
        view.last_state() == Some(SessionState::Connected)
    })
    .await;
    core.close(logs);
}
