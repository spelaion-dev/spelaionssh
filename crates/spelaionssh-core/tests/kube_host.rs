//! A cluster through an SSH connection that has `kubectl` (SSH-104, CONT-10, ADR-015), against
//! testing/docker's `kubehost` behind both bastions (`--profile kube`): the host's own
//! `kubectl` and kubeconfig browse the k3s, its account decides what is allowed, a host with no
//! `kubectl` says so, and a name that tries to become a command is refused before the host is
//! asked (ADR-022). Without testing/docker's variables a test says it was skipped, and skipped
//! is not tested.

use std::path::Path;
use std::sync::Arc;

use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::files::RemotePath;
use spelaionssh_core::kube::{KubeError, Kubectl, NamespacePhase, PodPhase, WorkloadKind};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;

const APPS: &str = "spelaion-apps";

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
    for (id, user) in [
        ("admin", "spelaion"),
        ("reader", "spelaion-reader"),
        ("nokubectl", "spelaion-nokubectl"),
    ] {
        write(
            root,
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"{kubehost}\"\nport = {kube_port}\nuser = \"{user}\"\n\
                 tunnel = \"route\"\nauth = [\"key\"]\nidentity_file = '{}'\n",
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
