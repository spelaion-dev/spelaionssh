//! Cluster entries in the window (SSH-199, CONT-11, ADR-015): each layer's `clusters/` listed in
//! the tree with where it stands, opened in the Kubernetes browser at its context, namespace
//! and pods once it resolves, and saved from an editor in the personal folder or a team folder.
//!
//! An entry's state is the configuration's own answer, read as it is: the tree never rebuilds
//! it from flags. Nothing of a team folder's entry is used before it resolves (trusted,
//! reviewed, every variable given). The editor has no field for a `kubectl`, a kubeconfig or a
//! credential: a cluster file has none.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    ClusterError, ClusterFile, ClusterKey, ClusterListing, ClusterPods, Config, FolderRoot,
    WorkloadKindName, WorkloadSection,
};
use spelaionssh_desktop_macros::command;
use tauri::State;

use crate::connections::{
    ConnectionKeyItem, EnvironmentItem, EnvironmentNameItem, load, root_text, said,
};
use crate::error::{CmdResult, CommandError};
use crate::folders::sessions;
use crate::invalid::InvalidClusterItem;
use crate::kube::WorkloadKindItem;
use crate::left::{ClearedItem, cleared_for};
use crate::onboarding::reloaded;
use crate::refusals::layer_error;
use crate::sessions::Sessions;

/// What identifies a cluster entry: its team folder (`null` for a personal one) and its id, the
/// path of its file under `clusters/` without the extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ClusterKeyItem {
    pub folder: Option<String>,
    pub id: String,
}

impl From<&ClusterKey> for ClusterKeyItem {
    fn from(key: &ClusterKey) -> Self {
        Self {
            folder: key.folder.as_ref().map(root_text),
            id: key.id.clone(),
        }
    }
}

impl From<ClusterKeyItem> for ClusterKey {
    fn from(key: ClusterKeyItem) -> Self {
        ClusterKey {
            folder: key
                .folder
                .map(|folder| FolderRoot::new(PathBuf::from(folder))),
            id: key.id,
        }
    }
}

/// One cluster entry of the tree. Nothing in it is resolved: its namespace may name a
/// variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ClusterItem {
    pub key: ClusterKeyItem,
    pub listing: ClusterListingItem,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClusterListingItem {
    /// Its name (its file's when it has none), as written.
    Cluster {
        name: String,
        description: Option<String>,
        /// As written: it may name a variable.
        namespace: String,
        environment: Option<EnvironmentItem>,
        state: ClusterStateItem,
    },
    /// Its file does not load: why, with its file and line.
    Broken {
        problem: crate::problems::FileProblemItem,
    },
    /// Its team folder cannot be reached: listed from its last snapshot.
    Unreachable,
}

/// Where an entry stands now, as resolving it answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClusterStateItem {
    /// It opens.
    Ready,
    /// Its team folder is not trusted yet: nothing of it is used.
    Untrusted,
    /// It changed in its team folder since it was trusted: it opens once the change is
    /// reviewed.
    ToReview,
    /// This person has not given these `${user.*}` values yet, by name.
    MissingValues { names: Vec<String> },
    /// Its file does not make a usable entry: why, with its values (SSH-250).
    Invalid { problem: InvalidClusterItem },
    /// Its file was there when the tree was listed, and is not now.
    Gone,
    /// Its team folder cannot be reached now.
    Unreachable,
}

impl ClusterStateItem {
    fn of(resolved: Result<(), ClusterError>) -> Self {
        match resolved {
            Ok(()) => Self::Ready,
            Err(ClusterError::Untrusted { .. }) => Self::Untrusted,
            Err(ClusterError::NeedsReview { .. }) => Self::ToReview,
            Err(ClusterError::MissingVariables { names }) => Self::MissingValues { names },
            Err(ClusterError::Invalid { problem, .. }) => Self::Invalid {
                problem: problem.into(),
            },
            Err(ClusterError::Unreachable { .. }) => Self::Unreachable,
            // Listed and resolved from the same configuration: not there is not reached here.
            Err(ClusterError::NotFound { .. }) => Self::Gone,
        }
    }
}

/// Every cluster entry of every layer, trusted or not, sorted by key, each with where it
/// stands.
pub(crate) fn tree_items(config: &Config) -> Vec<ClusterItem> {
    config
        .clusters()
        .iter()
        .map(|summary| ClusterItem {
            key: ClusterKeyItem::from(&summary.key),
            listing: match &summary.listing {
                ClusterListing::Cluster(overview) => ClusterListingItem::Cluster {
                    name: overview.name.clone(),
                    description: overview.description.clone(),
                    namespace: overview.namespace.clone(),
                    environment: overview.env.as_deref().and_then(|label| {
                        config
                            .environment_badge(label)
                            .map(|badge| EnvironmentItem::of(label, badge))
                    }),
                    state: ClusterStateItem::of(config.resolve_cluster(&summary.key).map(|_| ())),
                },
                ClusterListing::Broken(problem) => ClusterListingItem::Broken {
                    problem: problem.into(),
                },
                ClusterListing::Unreachable => ClusterListingItem::Unreachable,
            },
        })
        .collect()
}

/// Which pods of the namespace an entry means.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClusterPodsItem {
    /// Every pod of the namespace.
    All,
    /// The pods that carry every one of these labels.
    Selector { labels: BTreeMap<String, String> },
    /// The pods of one workload.
    #[serde(rename_all = "camelCase")]
    Workload {
        workload_kind: WorkloadKindItem,
        name: String,
    },
}

fn kind_item(kind: WorkloadKindName) -> WorkloadKindItem {
    match kind {
        WorkloadKindName::Deployment => WorkloadKindItem::Deployment,
        WorkloadKindName::StatefulSet => WorkloadKindItem::StatefulSet,
        WorkloadKindName::DaemonSet => WorkloadKindItem::DaemonSet,
        WorkloadKindName::Job => WorkloadKindItem::Job,
    }
}

fn kind_name(kind: WorkloadKindItem) -> WorkloadKindName {
    match kind {
        WorkloadKindItem::Deployment => WorkloadKindName::Deployment,
        WorkloadKindItem::StatefulSet => WorkloadKindName::StatefulSet,
        WorkloadKindItem::DaemonSet => WorkloadKindName::DaemonSet,
        WorkloadKindItem::Job => WorkloadKindName::Job,
    }
}

impl From<&ClusterPods> for ClusterPodsItem {
    fn from(pods: &ClusterPods) -> Self {
        match pods {
            ClusterPods::All => Self::All,
            ClusterPods::Selector(labels) => Self::Selector {
                labels: labels.clone(),
            },
            ClusterPods::Workload { kind, name } => Self::Workload {
                workload_kind: kind_item(*kind),
                name: name.clone(),
            },
        }
    }
}

/// What the editor shows and saves of a cluster entry: every field of its file but its
/// version. Empty texts are fields left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ClusterFields {
    pub name: String,
    pub description: String,
    /// An environment type's id; empty: none.
    pub env: String,
    /// As written: usually `${user.kube_context}`.
    pub context: String,
    pub namespace: String,
    /// A server of the same folder whose `kubectl` reaches the cluster, by id; empty: the
    /// person's own `kubectl`.
    pub server: String,
    pub pods: ClusterPodsItem,
}

impl From<&ClusterFile> for ClusterFields {
    fn from(cluster: &ClusterFile) -> Self {
        Self {
            name: cluster.name.clone().unwrap_or_default(),
            description: cluster.description.clone().unwrap_or_default(),
            env: cluster.env.clone().unwrap_or_default(),
            context: cluster.context.clone(),
            namespace: cluster.namespace.clone(),
            server: cluster.server.clone().unwrap_or_default(),
            pods: match (&cluster.selector, &cluster.workload) {
                (_, Some(workload)) => ClusterPodsItem::Workload {
                    workload_kind: kind_item(workload.kind),
                    name: workload.name.clone(),
                },
                (Some(labels), None) => ClusterPodsItem::Selector {
                    labels: labels.clone(),
                },
                (None, None) => ClusterPodsItem::All,
            },
        }
    }
}

impl ClusterFields {
    /// Writes these fields into `cluster`, keeping its version.
    fn apply_to(self, cluster: &mut ClusterFile) {
        cluster.name = said(Some(self.name));
        cluster.description = said(Some(self.description));
        cluster.env = said(Some(self.env));
        cluster.context = self.context.trim().to_owned();
        cluster.namespace = self.namespace.trim().to_owned();
        cluster.server = said(Some(self.server));
        (cluster.selector, cluster.workload) = match self.pods {
            ClusterPodsItem::All => (None, None),
            ClusterPodsItem::Selector { labels } => (
                Some(
                    labels
                        .into_iter()
                        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
                        .collect(),
                ),
                None,
            ),
            ClusterPodsItem::Workload {
                workload_kind,
                name,
            } => (
                None,
                Some(WorkloadSection {
                    kind: kind_name(workload_kind),
                    name: name.trim().to_owned(),
                }),
            ),
        };
    }
}

/// A cluster entry's file, for the editor.
#[command]
pub async fn cluster_fields(key: ClusterKeyItem) -> CmdResult<ClusterFields> {
    let config = load()?;
    config
        .cluster(&key.into())
        .map(ClusterFields::from)
        .ok_or(CommandError::NotFound)
}

/// A cluster entry that was added, and what was removed from its path first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct AddedClusterItem {
    pub key: ClusterKeyItem,
    pub cleared: Vec<ClearedItem>,
}

/// Saves the editor's values as a new cluster entry in `team` (`null`: the personal folder),
/// with a free id made from its name (its namespace when it has none).
#[command]
pub async fn add_cluster(
    fields: ClusterFields,
    team: Option<String>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<AddedClusterItem> {
    let sessions = sessions(&state)?;
    let config = load()?;
    let folder = team.map(|root| FolderRoot::new(PathBuf::from(root)));
    let name =
        said(Some(fields.name.clone())).unwrap_or_else(|| fields.namespace.trim().to_owned());
    let key = ClusterKey {
        id: config.new_cluster_id_in(folder.as_ref(), &name),
        folder,
    };
    let mut cluster = ClusterFile {
        schema_version: spelaionssh_config::SCHEMA_VERSION,
        name: None,
        description: None,
        env: None,
        context: String::new(),
        namespace: String::new(),
        server: None,
        selector: None,
        workload: None,
    };
    fields.apply_to(&mut cluster);
    let created = sessions.reloaded_core()?.create_cluster(&key, &cluster);
    sessions.reloaded_core()?;
    Ok(AddedClusterItem {
        key: ClusterKeyItem::from(&key),
        cleared: cleared_for(&key.id, created.map_err(layer_error)?.cleared),
    })
}

/// Saves the editor's values into a cluster entry's file, in its layer, keeping its comments.
#[command]
pub async fn edit_cluster(key: ClusterKeyItem, fields: ClusterFields) -> CmdResult<()> {
    let config = load()?;
    let key = ClusterKey::from(key);
    let mut cluster = config
        .cluster(&key)
        .cloned()
        .ok_or(CommandError::NotFound)?;
    fields.apply_to(&mut cluster);
    config.save_cluster(&key, &cluster).map_err(layer_error)?;
    Ok(())
}

/// A cluster entry resolved, as the Kubernetes browser opens it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenedClusterItem {
    pub key: ClusterKeyItem,
    pub name: String,
    /// This person's context.
    pub context: String,
    pub namespace: String,
    pub pods: ClusterPodsItem,
    /// The server whose `kubectl` reaches it; `null`: the person's own.
    pub server: Option<ConnectionKeyItem>,
    /// Its environment type's name when that type asks before an action on many sessions
    /// (ADR-009); `null` when it does not, or it has none.
    pub guarded_type: Option<EnvironmentNameItem>,
}

/// Resolves a cluster entry to open it: refused, saying where to act, while its team folder is
/// untrusted or changed, a value is missing or the file is not valid.
#[command]
pub async fn open_cluster(
    key: ClusterKeyItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<OpenedClusterItem> {
    let core = reloaded(&state)?;
    let resolved = core
        .resolve_cluster(&key.into())
        .map_err(|error| crate::reasons::cluster(error).into_error(crate::reasons::not_opened))?;
    Ok(OpenedClusterItem {
        key: ClusterKeyItem::from(&resolved.key),
        name: resolved.name,
        context: resolved.context,
        namespace: resolved.namespace,
        pods: ClusterPodsItem::from(&resolved.pods),
        server: resolved.server.as_ref().map(ConnectionKeyItem::from),
        guarded_type: resolved
            .environment
            .filter(|environment| environment.guarded)
            .map(|environment| environment.name.into()),
    })
}

/// The `${user.*}` values a cluster entry misses, by name: asked together, once (TEAM-8).
#[command]
pub async fn cluster_missing_values(
    key: ClusterKeyItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    reloaded(&state)?
        .cluster_missing_values(&key.into())
        .map_err(|error| crate::reasons::cluster(error).into_error(crate::reasons::not_opened))
}

/// Saves what the person typed for a cluster entry's missing values to `user.toml`. A value
/// it does not ask for now saves nothing.
#[command]
pub async fn give_cluster_values(
    key: ClusterKeyItem,
    variables: BTreeMap<String, String>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    reloaded(&state)?
        .give_cluster_values(&key.into(), &variables)
        .map_err(|error| crate::reasons::onboarding(error).into_error(crate::reasons::not_saved))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> ClusterFile {
        ClusterFile {
            schema_version: 1,
            name: Some("Panes".into()),
            description: None,
            env: Some("prod".into()),
            context: "${user.kube_context}".into(),
            namespace: "spelaion-panes".into(),
            server: None,
            selector: None,
            workload: Some(WorkloadSection {
                kind: WorkloadKindName::StatefulSet,
                name: "trio".into(),
            }),
        }
    }

    #[test]
    fn the_editor_s_fields_read_a_file_and_write_it_back_unchanged() {
        let cluster = file();
        let mut written = cluster.clone();
        ClusterFields::from(&cluster).apply_to(&mut written);
        assert_eq!(written, cluster);
    }

    #[test]
    fn empty_texts_are_fields_left_out_and_one_choice_of_pods_is_kept() {
        let mut cluster = file();
        ClusterFields {
            name: "  ".into(),
            description: String::new(),
            env: String::new(),
            context: " admin ".into(),
            namespace: "web".into(),
            server: " kubehost ".into(),
            pods: ClusterPodsItem::Selector {
                labels: BTreeMap::from([(" app ".into(), " web ".into())]),
            },
        }
        .apply_to(&mut cluster);
        assert_eq!(cluster.name, None);
        assert_eq!(cluster.env, None);
        assert_eq!(cluster.context, "admin");
        assert_eq!(cluster.server.as_deref(), Some("kubehost"));
        assert_eq!(
            cluster.selector,
            Some(BTreeMap::from([("app".into(), "web".into())]))
        );
        assert_eq!(cluster.workload, None);
    }

    #[test]
    fn an_entry_s_state_is_the_configuration_s_refusal_as_it_is() {
        let root = FolderRoot::new("/team");
        assert_eq!(ClusterStateItem::of(Ok(())), ClusterStateItem::Ready);
        assert_eq!(
            ClusterStateItem::of(Err(ClusterError::Untrusted {
                folder: root.clone()
            })),
            ClusterStateItem::Untrusted
        );
        assert_eq!(
            ClusterStateItem::of(Err(ClusterError::NeedsReview {
                key: ClusterKey::in_folder(root, "panes"),
                changes: Vec::new(),
            })),
            ClusterStateItem::ToReview
        );
        assert_eq!(
            ClusterStateItem::of(Err(ClusterError::MissingVariables {
                names: vec!["kube_context".into()],
            })),
            ClusterStateItem::MissingValues {
                names: vec!["kube_context".into()]
            }
        );
    }
}
