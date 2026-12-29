//! A cluster entry of a team folder (SSH-102, CONT-11, ADR-015, ADR-014), against
//! testing/docker's k3s (`--profile kube`): two people whose kubeconfigs name the same cluster
//! with different context names open the same shared entry, each with their own context, and
//! get the same pods; a pulled change to its namespace runs nothing until it is reviewed. The
//! people's kubeconfigs are the test's own, never the person's. Without testing/docker's
//! variables a test says it was skipped, and skipped is not tested.

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ClusterError, ClusterKey, FolderRoot, KubernetesSettings};
use spelaionssh_core::kube::{KubeError, Kubectl, PodPhase};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;

use passwords::Saved;

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// A kubeconfig whose one context, `context`, is the test cluster's administrator.
fn kubeconfig(dir: &Path, address: &str, context: &str) -> PathBuf {
    write(
        dir,
        "kubeconfig.yaml",
        &format!(
            "apiVersion: v1\nkind: Config\nclusters:\n\
             - name: test\n  cluster:\n    server: https://{address}\n    insecure-skip-tls-verify: true\n\
             users:\n- name: admin\n  user:\n    token: {token}\n\
             contexts:\n- name: \"{context}\"\n  context:\n    cluster: test\n    user: admin\n\
             current-context: \"{context}\"\n",
            token = env::KUBE_ADMIN_TOKEN,
        ),
    )
}

fn kubectl_program() -> String {
    std::env::var(env::KUBECTL)
        .ok()
        .filter(|program| !program.is_empty())
        .unwrap_or_else(|| "kubectl".into())
}

/// One person: their personal folder, with their own context's name in `user.toml`, and their
/// own kubeconfig, which names it.
struct Person {
    dir: spelaionssh_testing::Folder,
    settings: KubernetesSettings,
}

impl Person {
    fn new(address: &str, context: &str) -> Self {
        let dir = spelaionssh_testing::folder();
        write(
            dir.path(),
            "user.toml",
            &format!("[vars]\nkube_context = \"{context}\"\n"),
        );
        let file = kubeconfig(dir.path(), address, context);
        Self {
            settings: KubernetesSettings {
                kubectl: kubectl_program(),
                kubeconfig: file.display().to_string(),
            },
            dir,
        }
    }

    fn core(&self, team: &FolderRoot) -> Core {
        Core::new(
            Config::load(self.dir.path(), std::slice::from_ref(team)),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: self.dir.path().join("app_known_hosts"),
            },
        )
    }

    fn trust(&self, team: &FolderRoot) {
        Config::load(self.dir.path(), std::slice::from_ref(team))
            .trust_folder(team, &mut Saved::default())
            .unwrap();
    }

    /// The pod names of the shared entry, as this person opens it.
    async fn pods(&self, team: &FolderRoot, key: &ClusterKey) -> Result<Vec<String>, KubeError> {
        let core = self.core(team);
        let cluster = core.resolve_cluster(key).expect("the entry resolves");
        let kubectl =
            Kubectl::for_cluster(&core, &cluster, &self.settings, Arc::new(NonInteractive))?;
        let pods = kubectl.cluster_pods(&cluster).await?;
        assert!(pods.iter().all(|pod| pod.phase == PodPhase::Running));
        Ok(pods.into_iter().map(|pod| pod.name).collect())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_people_with_different_context_names_open_the_same_shared_entry() {
    let Some(address) = env::address(env::KUBE) else {
        return;
    };
    let team_dir = spelaionssh_testing::folder();
    let team = FolderRoot::new(team_dir.path());
    let entry = write(
        team_dir.path(),
        ".spelaion/clusters/web.toml",
        "schema_version = 1\nname = \"Web\"\ncontext = \"${user.kube_context}\"\n\
         namespace = \"spelaion-apps\"\n[workload]\nkind = \"deployment\"\nname = \"web\"\n",
    );
    let key = ClusterKey::in_folder(team.clone(), "web");
    let ana = Person::new(&address, "ana@test-cluster");
    let ben = Person::new(&address, "prod");
    for person in [&ana, &ben] {
        person.trust(&team);
    }

    // The fixtures are applied when k3s starts; its pods may still be coming up.
    let ana_pods = tokio::time::timeout(Duration::from_secs(180), async {
        loop {
            match ana.pods(&team, &key).await {
                Ok(pods) if pods.len() == 2 => return pods,
                _ => tokio::time::sleep(Duration::from_secs(2)).await,
            }
        }
    })
    .await
    .expect("the deployment's two pods, running");
    let ben_pods = ben.pods(&team, &key).await.unwrap();
    assert_eq!(ana_pods, ben_pods);
    assert!(ana_pods.iter().all(|pod| pod.starts_with("web-")));
    // Each with their own context: neither can use the other's name.
    let mut swapped = ana.settings.clone();
    swapped.kubeconfig.clone_from(&ben.settings.kubeconfig);
    let core = ana.core(&team);
    let cluster = core.resolve_cluster(&key).unwrap();
    let kubectl =
        Kubectl::for_cluster(&core, &cluster, &swapped, Arc::new(NonInteractive)).unwrap();
    assert!(kubectl.cluster_pods(&cluster).await.is_err());

    // A pull moves the entry to another namespace: nothing runs until it is reviewed.
    std::fs::write(
        &entry,
        "schema_version = 1\nname = \"Web\"\ncontext = \"${user.kube_context}\"\n\
         namespace = \"spelaion-secret\"\n[workload]\nkind = \"deployment\"\nname = \"web\"\n",
    )
    .unwrap();
    match ana.core(&team).resolve_cluster(&key) {
        Err(ClusterError::NeedsReview { changes, .. }) => {
            assert_eq!(changes.len(), 1, "{changes:?}");
            assert_eq!(changes[0].field, "clusters/web.toml: namespace");
        }
        other => panic!("expected a review, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workload_the_namespace_does_not_have_is_said_so() {
    let Some(address) = env::address(env::KUBE) else {
        return;
    };
    let person = Person::new(&address, "mine");
    write(
        person.dir.path(),
        "clusters/gone.toml",
        "schema_version = 1\ncontext = \"${user.kube_context}\"\nnamespace = \"spelaion-apps\"\n\
         [workload]\nkind = \"daemonset\"\nname = \"not-there\"\n",
    );
    let empty = spelaionssh_testing::folder();
    std::fs::create_dir_all(empty.path().join(".spelaion")).unwrap();
    let team = FolderRoot::new(empty.path());
    let result = person.pods(&team, &ClusterKey::personal("gone")).await;
    match result {
        Err(KubeError::NoWorkload {
            name, namespace, ..
        }) => {
            assert_eq!(name, "not-there");
            assert_eq!(namespace, "spelaion-apps");
        }
        other => panic!("expected NoWorkload, got {other:?}"),
    }
}
