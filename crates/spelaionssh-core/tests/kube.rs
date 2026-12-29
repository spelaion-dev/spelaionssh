//! Kubernetes through `kubectl` (SSH-99, CONT-7, ADR-015) against testing/docker's k3s
//! (`--profile kube`): each listing, a namespace the account may not read, credentials the
//! cluster refuses, a cluster that does not answer, and names that try to become arguments.
//! The person's kubeconfig is never read: every test writes its own, and one checks that a
//! `KUBECONFIG` of the app's own environment is not read instead of the one named, and that no
//! call changes the named one's current context. A port-forward (SSH-103) reaches a service,
//! and is down when its pod goes. Every pod says its workload (SSH-262). Without
//! testing/docker's variables a test says it was skipped, and skipped is not tested.

use std::path::{Path, PathBuf};
use std::time::Duration;

use spelaionssh_core::forwards::{ForwardOwner, ForwardState, Forwards, KubeTarget};
use spelaionssh_core::kube::{
    ContainerState, KubeError, Kubectl, NamespacePhase, PodPhase, WorkloadKind,
};
use spelaionssh_testing as env;

const APPS: &str = "spelaion-apps";

/// A kubeconfig of the test's own: contexts `admin`, `reader` and `expired` on the cluster at
/// `address`, and `nowhere` on an address nothing answers. Its current context is `admin`.
fn kubeconfig(dir: &Path, address: &str) -> PathBuf {
    let text = format!(
        "apiVersion: v1\nkind: Config\nclusters:\n\
         - name: test\n  cluster:\n    server: https://{address}\n    insecure-skip-tls-verify: true\n\
         - name: nowhere\n  cluster:\n    server: https://127.0.0.1:1\n    insecure-skip-tls-verify: true\n\
         users:\n\
         - name: admin\n  user:\n    token: {admin}\n\
         - name: reader\n  user:\n    token: {reader}\n\
         - name: expired\n  user:\n    token: not-a-token-the-cluster-knows\n\
         contexts:\n\
         - name: admin\n  context:\n    cluster: test\n    user: admin\n\
         - name: reader\n  context:\n    cluster: test\n    user: reader\n\
         - name: expired\n  context:\n    cluster: test\n    user: expired\n\
         - name: nowhere\n  context:\n    cluster: nowhere\n    user: admin\n\
         current-context: admin\n",
        admin = env::KUBE_ADMIN_TOKEN,
        reader = env::KUBE_READER_TOKEN,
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

/// Every listing, as the administrator, then as an account that may read one namespace; and
/// the states for refused credentials, a cluster that does not answer and names that could be
/// read as arguments. The kubeconfig is the same file, byte for byte, at the end.
#[tokio::test(flavor = "multi_thread")]
async fn each_listing_and_each_state() {
    let Some(address) = env::address(env::KUBE) else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let file = kubeconfig(dir.path(), &address);
    let before = std::fs::read(&file).unwrap();
    let kubectl = Kubectl::new(&kubectl_program(), Some(file.clone())).expect("kubectl here");

    let contexts = kubectl.contexts().await.unwrap();
    assert_eq!(contexts, ["admin", "expired", "nowhere", "reader"]);

    let namespaces = kubectl.namespaces("admin").await.unwrap();
    for name in [APPS, "spelaion-secret", "default"] {
        let namespace = namespaces
            .iter()
            .find(|namespace| namespace.name == name)
            .unwrap_or_else(|| panic!("{name} in {namespaces:?}"));
        assert_eq!(namespace.phase, NamespacePhase::Active);
    }

    // The fixtures are applied when k3s starts; their pods may still be coming up.
    let workloads = tokio::time::timeout(Duration::from_secs(180), async {
        loop {
            let workloads = kubectl.workloads("admin", APPS).await.unwrap();
            if workloads.len() == 4 && workloads.iter().all(|w| w.ready == w.desired) {
                return workloads;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    })
    .await
    .expect("the fixtures' workloads, ready");
    let kinds: Vec<(WorkloadKind, &str, u32)> = workloads
        .iter()
        .map(|w| (w.kind, w.name.as_str(), w.desired))
        .collect();
    assert_eq!(
        kinds,
        [
            (WorkloadKind::Deployment, "web", 2),
            (WorkloadKind::StatefulSet, "db", 1),
            (WorkloadKind::DaemonSet, "agent", 1),
            (WorkloadKind::Job, "once", 1),
        ]
    );

    let web = &workloads[0];
    let pods = kubectl.pods_of("admin", APPS, web).await.unwrap();
    assert_eq!(pods.len(), 2, "{pods:?}");
    for pod in &pods {
        assert!(pod.name.starts_with("web-"), "{}", pod.name);
        assert_eq!(pod.phase, PodPhase::Running);
        let names: Vec<&str> = pod.containers.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["main", "sidecar"]);
        for container in &pod.containers {
            assert_eq!(container.state, ContainerState::Running);
            assert!(container.ready);
            assert_eq!(container.image, "alpine:3.20");
        }
    }
    let once = kubectl.pods_of("admin", APPS, &workloads[3]).await.unwrap();
    assert_eq!(once[0].phase, PodPhase::Succeeded);
    assert!(matches!(
        once[0].containers[0].state,
        ContainerState::Terminated { exit_code: 0, .. }
    ));
    let every = kubectl.pods("admin", APPS, None).await.unwrap();
    assert_eq!(every.len(), 5, "web ×2, db, agent, once: {every:?}");
    // Each pod's workload, from its controller reference (SSH-262): a deployment's through its
    // replica set.
    let mut owners: Vec<(WorkloadKind, &str)> = every
        .iter()
        .map(|pod| {
            let owner = pod.owner.as_ref().expect("every pod here has a workload");
            (owner.kind, owner.name.as_str())
        })
        .collect();
    owners.sort();
    assert_eq!(
        owners,
        [
            (WorkloadKind::Deployment, "web"),
            (WorkloadKind::Deployment, "web"),
            (WorkloadKind::StatefulSet, "db"),
            (WorkloadKind::DaemonSet, "agent"),
            (WorkloadKind::Job, "once"),
        ]
    );

    // The reader: its namespace, and not another, nor the cluster's list of namespaces.
    let theirs = kubectl.workloads("reader", APPS).await.unwrap();
    assert_eq!(theirs.len(), 4);
    match kubectl.workloads("reader", "spelaion-secret").await {
        Err(KubeError::Forbidden { message }) => {
            assert!(message.contains("spelaion-secret"), "{message}");
            assert!(
                message.contains("forbidden"),
                "kubectl's own words: {message}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        kubectl.namespaces("reader").await,
        Err(KubeError::Forbidden { .. })
    ));

    match kubectl.namespaces("expired").await {
        Err(KubeError::Unauthorized { message }) => assert!(!message.is_empty()),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        kubectl.namespaces("nowhere").await,
        Err(KubeError::Unreachable { .. })
    ));
    assert!(matches!(
        kubectl.namespaces("no-such-context").await,
        Err(KubeError::Failed { .. })
    ));

    // Names that would be arguments: refused before kubectl runs.
    for (context, namespace) in [
        ("admin", "--all-namespaces"),
        ("admin", "-A"),
        ("admin", "spelaion-apps --output=yaml"),
        ("--kubeconfig=/etc/passwd", APPS),
        ("-o=yaml", APPS),
    ] {
        assert!(
            matches!(
                kubectl.workloads(context, namespace).await,
                Err(KubeError::BadName { .. })
            ),
            "{context} {namespace}"
        );
    }
    let mut selector = web.selector.clone();
    selector.insert("app".into(), "web,tier=db".into());
    assert!(matches!(
        kubectl.pods("admin", APPS, Some(&selector)).await,
        Err(KubeError::BadName { .. })
    ));

    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "the kubeconfig, its current context included, is as it was"
    );
}

/// With a kubeconfig named, a `KUBECONFIG` of the app's own environment is not read. Run in a
/// child process of its own, started with a `KUBECONFIG` that names a poisoned file.
#[tokio::test(flavor = "multi_thread")]
async fn the_apps_own_kubeconfig_variable_is_not_read() {
    let Some(address) = env::address(env::KUBE) else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let named = kubeconfig(dir.path(), &address);
    // Its `admin` context goes nowhere, and it has a context of its own.
    let poisoned = dir.path().join("poisoned.yaml");
    std::fs::write(
        &poisoned,
        "apiVersion: v1\nkind: Config\nclusters:\n- name: x\n  cluster:\n    server: \
         https://127.0.0.1:1\nusers:\n- name: x\n  user:\n    token: x\ncontexts:\n\
         - name: admin\n  context:\n    cluster: x\n    user: x\n\
         - name: poisoned\n  context:\n    cluster: x\n    user: x\n\
         current-context: poisoned\n",
    )
    .unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "with_a_kubeconfig_variable",
            "--exact",
            "--include-ignored",
            "--quiet",
        ])
        .env("KUBECONFIG", &poisoned)
        .env("SPELAION_TEST_NAMED_KUBECONFIG", &named)
        .status()
        .unwrap();
    assert!(status.success(), "the child's listing used the named file");
}

/// The child of [`the_apps_own_kubeconfig_variable_is_not_read`]: never on its own.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "run by the_apps_own_kubeconfig_variable_is_not_read, with a KUBECONFIG of its own"]
async fn with_a_kubeconfig_variable() {
    let Ok(named) = std::env::var("SPELAION_TEST_NAMED_KUBECONFIG") else {
        return;
    };
    assert!(std::env::var_os("KUBECONFIG").is_some());
    let kubectl = Kubectl::new(&kubectl_program(), Some(PathBuf::from(named))).unwrap();
    let contexts = kubectl.contexts().await.unwrap();
    assert!(!contexts.contains(&"poisoned".to_owned()), "{contexts:?}");
    let namespaces = kubectl.namespaces("admin").await.unwrap();
    assert!(namespaces.iter().any(|n| n.name == APPS));
}

/// Waits for `id` to reach a state `wanted` accepts, for at most `limit`.
async fn forward_state(
    forwards: &Forwards,
    id: spelaionssh_core::forwards::ForwardId,
    limit: Duration,
    wanted: impl Fn(&ForwardState) -> bool,
) -> ForwardState {
    tokio::time::timeout(limit, async {
        loop {
            if let Some(state) = forwards.state(id)
                && wanted(&state)
            {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the forward's state in time: {:?}", forwards.state(id)))
}

/// What the web server behind the forward answers, if it does.
async fn fetch(port: u32) -> Option<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let port = u16::try_from(port).ok()?;
    let mut stream = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .ok()?
    .ok()?;
    stream.write_all(b"GET / HTTP/1.0\r\n\r\n").await.ok()?;
    let mut answer = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut answer))
        .await
        .ok()?
        .ok()?;
    Some(String::from_utf8_lossy(&answer).into_owned())
}

/// A forward to a service reaches its pod on `127.0.0.1`; when the pod is deleted, kubectl
/// ends and the forward is `Failed` with its message, and nothing starts it again. Stopping a
/// forward ends its kubectl.
#[tokio::test(flavor = "multi_thread")]
async fn a_forward_reaches_a_service_and_is_down_when_its_pod_goes() {
    let Some(address) = env::address(env::KUBE) else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let file = kubeconfig(dir.path(), &address);
    let kubectl = Kubectl::new(&kubectl_program(), Some(file.clone())).unwrap();
    let namespace = "spelaion-forward";
    // The pod behind the service, ready.
    let pod = tokio::time::timeout(Duration::from_secs(180), async {
        loop {
            let pods = kubectl.pods("admin", namespace, None).await.unwrap();
            if let Some(pod) = pods.iter().find(|pod| {
                pod.phase == PodPhase::Running && pod.containers.iter().all(|c| c.ready)
            }) {
                return pod.name.clone();
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .expect("the echo pod, ready");

    let forwards = Forwards::new();
    let id = kubectl
        .port_forward(
            &forwards,
            "admin",
            namespace,
            KubeTarget::Service("echo".into()),
            0,
            80,
        )
        .unwrap();
    let listed = forwards.list();
    assert_eq!(
        listed[0].owner,
        ForwardOwner::Cluster {
            context: "admin".into()
        }
    );
    let ForwardState::Listening { port } =
        forward_state(&forwards, id, Duration::from_secs(30), |state| {
            !matches!(state, ForwardState::Opening)
        })
        .await
    else {
        panic!("{:?}", forwards.state(id));
    };
    let answer = fetch(port).await.expect("the service answers");
    assert!(answer.contains("spelaion-echo"), "{answer}");
    let deleted = std::process::Command::new(kubectl.program())
        .arg(format!("--kubeconfig={}", file.display()))
        .args([
            "--context=admin",
            "--namespace=spelaion-forward",
            "delete",
            "pod",
            &pod,
            "--wait=false",
        ])
        .output()
        .unwrap();
    assert!(deleted.status.success(), "{deleted:?}");
    // kubectl notices on the next connection, if not before.
    let failed = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            if let Some(ForwardState::Failed { message }) = forwards.state(id) {
                return message;
            }
            let _ = fetch(port).await;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .expect("the forward is down when its pod goes");
    assert!(!failed.is_empty());
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        matches!(forwards.state(id), Some(ForwardState::Failed { .. })),
        "nothing started it again"
    );

    // Stopping one ends its kubectl: its port no longer answers.
    let pod_ready = tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            let pods = kubectl.pods("admin", namespace, None).await.unwrap();
            if pods.iter().any(|p| {
                p.name != pod
                    && p.phase == PodPhase::Running
                    && p.containers.iter().all(|c| c.ready)
            }) {
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await;
    assert!(pod_ready.is_ok(), "the deployment's new pod");
    let id = kubectl
        .port_forward(
            &forwards,
            "admin",
            namespace,
            KubeTarget::Service("echo".into()),
            0,
            80,
        )
        .unwrap();
    let ForwardState::Listening { port } =
        forward_state(&forwards, id, Duration::from_secs(30), |state| {
            !matches!(state, ForwardState::Opening)
        })
        .await
    else {
        panic!("{:?}", forwards.state(id));
    };
    assert!(fetch(port).await.is_some());
    forwards.stop(id);
    assert_eq!(forwards.state(id), Some(ForwardState::Stopped));
    let gone = tokio::time::timeout(Duration::from_secs(10), async {
        while tokio::net::TcpStream::connect(("127.0.0.1", u16::try_from(port).unwrap()))
            .await
            .is_ok()
        {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await;
    assert!(gone.is_ok(), "its kubectl ended");
}
