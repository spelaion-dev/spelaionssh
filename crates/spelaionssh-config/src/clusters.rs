//! Clusters (ADR-015, ADR-017, CONT-11): one file per entry under `clusters/`, in the personal
//! folder and in a team folder, like a server. An entry names a kubeconfig context (usually
//! `${user.kube_context}`, so each person names their own), a namespace, and optionally the
//! pods it means (a label selector, or a workload), an environment type and the server whose
//! `kubectl` reaches the cluster.
//!
//! A file holds no credentials and never chooses a program: the `kubectl` program and the
//! kubeconfig are only the person's settings (`[kubernetes]` of `ssh/settings.toml`), and a
//! cluster file has no field for either (an unknown field is an error). A team folder's entry is
//! under the same trust and review as its servers (ADR-014): it is resolved only while its
//! folder is trusted and the entry, and the environment types, are as they were then.
//!
//! Every name an entry gives `kubectl` is checked here, after its variables are replaced, as the
//! core checks it again before anything runs (ADR-022): a context that could be read as an
//! option, a namespace that is not a DNS label, a label or a workload's name that is not one.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{Config, Replacer};
use crate::folder::{self, invalid_id_reason};
use crate::model::check_version;
use crate::problem::{FileProblem, ProblemKind};
use crate::trust::{Snapshot, TrustedFolder, changes, snapshot_of};
use crate::types::{TypeRefusal, TypesLayer, resolve_type, safeguards_snapshot};
use crate::{ConnectionId, ConnectionKey, Environment, FieldChange, FolderRoot};

/// The directory of a layer that holds its clusters.
pub const CLUSTERS_DIR: &str = "clusters";

/// The address of a cluster file's JSON Schema.
pub const CLUSTER_SCHEMA_URL: &str = "https://spelaion.dev/schema/ssh/cluster.schema.json";

/// A cluster entry: one file under `clusters/`, its id its path there.
///
/// It has no field for a program, a kubeconfig, a credential or agent access: those are the
/// person's alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "SpelaionSSH cluster")]
pub struct ClusterFile {
    /// The version of this file's format. A file of a newer version is refused, never
    /// rewritten.
    #[schemars(range(min = 1, max = 1))]
    pub schema_version: u32,
    /// The name shown to people. The file's name when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// For people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// An environment type of `connection-types.toml`: `dev`, `test`, `prod` or the team's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    /// The context of the person's kubeconfig, usually `${user.kube_context}`: each person names
    /// their own. Every call names it; the kubeconfig's current context is never used or
    /// changed.
    pub context: String,
    /// The namespace.
    pub namespace: String,
    /// A server of this same folder whose `kubectl` reaches the cluster, by id (CONT-10). When
    /// absent, the person's own `kubectl`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The pods that carry every one of these labels. At most one of `selector` and
    /// `workload`; with neither, every pod of the namespace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<BTreeMap<String, String>>,
    /// The pods of one workload. At most one of `selector` and `workload`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workload: Option<WorkloadSection>,
}

/// `[workload]`: a workload of the namespace, by kind and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkloadSection {
    pub kind: WorkloadKindName,
    /// Its name.
    pub name: String,
}

/// A kind of workload a cluster entry may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum WorkloadKindName {
    Deployment,
    StatefulSet,
    DaemonSet,
    Job,
}

impl fmt::Display for WorkloadKindName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WorkloadKindName::Deployment => "deployment",
            WorkloadKindName::StatefulSet => "statefulset",
            WorkloadKindName::DaemonSet => "daemonset",
            WorkloadKindName::Job => "job",
        })
    }
}

/// Reads a cluster file's text, as [`crate::parse_server`] reads a server's. A `kubectl` or a
/// `kubeconfig` in it is refused saying why: they are only the person's settings.
pub fn parse_cluster(file: &Path, text: &str) -> Result<ClusterFile, FileProblem> {
    #[derive(Deserialize)]
    struct Programs {
        kubectl: Option<toml::Spanned<toml::Value>>,
        kubeconfig: Option<toml::Spanned<toml::Value>>,
    }
    check_version(file, text)?;
    // Before the whole file, so the refusal says why rather than "unknown field".
    if let Ok(found) = toml::from_str::<Programs>(text)
        && let Some(said) = found.kubectl.or(found.kubeconfig)
    {
        return Err(FileProblem::at(
            file,
            text,
            Some(said.span()),
            ProblemKind::Invalid,
            "a cluster never names a `kubectl` or a kubeconfig: they are each person's own              settings (`[kubernetes]` of `ssh/settings.toml`)",
        ));
    }
    toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))
}

/// The JSON Schema of a cluster file, with its address as `$id`.
pub fn cluster_schema() -> schemars::Schema {
    let mut schema = schemars::schema_for!(ClusterFile);
    schema.insert("$id".into(), CLUSTER_SCHEMA_URL.into());
    schema
}

/// What identifies a cluster entry: its team folder (none for a personal one) and its id, its
/// path under `clusters/` without the extension.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ClusterKey {
    pub folder: Option<FolderRoot>,
    pub id: String,
}

impl ClusterKey {
    pub fn personal(id: impl Into<String>) -> Self {
        Self {
            folder: None,
            id: id.into(),
        }
    }

    pub fn in_folder(folder: FolderRoot, id: impl Into<String>) -> Self {
        Self {
            folder: Some(folder),
            id: id.into(),
        }
    }
}

impl fmt::Display for ClusterKey {
    /// `~/clusters/id` for a personal entry, `clusters/id (in <folder>)` for a team's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.folder {
            None => write!(f, "~/clusters/{}", self.id),
            Some(folder) => write!(f, "clusters/{} (in {folder})", self.id),
        }
    }
}

/// A cluster entry ready to use: every variable replaced and every name checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedCluster {
    pub key: ClusterKey,
    /// Its `name`, else its file's name.
    pub name: String,
    /// This person's context.
    pub context: String,
    pub namespace: String,
    pub pods: ClusterPods,
    pub environment: Option<Environment>,
    /// The server whose `kubectl` reaches the cluster; `None`: the person's own. That server
    /// is resolved, under its own trust, when it is used.
    pub server: Option<ConnectionKey>,
}

/// Which pods of the namespace an entry means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClusterPods {
    /// Every pod of the namespace.
    All,
    /// The pods that carry every one of these labels.
    Selector(BTreeMap<String, String>),
    /// The pods of one workload.
    Workload {
        kind: WorkloadKindName,
        name: String,
    },
}

/// Why a cluster entry was not resolved, in the order they are found. Nothing of an entry is
/// resolved before it is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClusterError {
    #[error("there is no cluster {key}")]
    NotFound { key: ClusterKey },

    /// Its team folder cannot be reached now (a share that is down): nothing of it is used.
    #[error("its team folder {folder} cannot be reached")]
    Unreachable { folder: FolderRoot },

    /// The folder has never been trusted: its entries are listed, and cannot be used.
    #[error("the folder {folder} is not trusted yet")]
    Untrusted { folder: FolderRoot },

    /// The entry changed, or is new, since the folder was trusted: nothing of it was resolved.
    #[error("{key} changed since its folder was trusted: review the change before using it")]
    NeedsReview {
        key: ClusterKey,
        changes: Vec<FieldChange>,
    },

    /// Per-person values this person has not given yet, all of them together: `${user.*}`
    /// variables by name.
    #[error("these values are missing: {}", names.join(", "))]
    MissingVariables { names: Vec<String> },

    /// The file does not make a usable entry; `message` names the file.
    #[error("{key}: {message}")]
    Invalid { key: ClusterKey, message: String },
}

/// One cluster entry as the tree shows it. Nothing in it is resolved: no variable replaced, and
/// a team folder's entry is listed whether it is trusted or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterSummary {
    pub key: ClusterKey,
    pub file: PathBuf,
    pub listing: ClusterListing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClusterListing {
    Cluster(ClusterOverview),
    /// Its file does not load: the tree shows it with its problem.
    Broken(FileProblem),
    /// Its team folder cannot be reached: listed from the last snapshot.
    Unreachable,
}

/// What the tree shows of a cluster entry, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterOverview {
    /// Its `name`, else its file's name.
    pub name: String,
    pub description: Option<String>,
    /// The id of its environment type, as written.
    pub env: Option<String>,
    /// As written: usually a variable.
    pub context: String,
    /// As written.
    pub namespace: String,
}

/// A cluster file of `clusters/`, read or not.
#[derive(Debug, Clone)]
pub(crate) struct ClusterEntry {
    pub key: ClusterKey,
    pub file: PathBuf,
    pub state: ClusterState,
}

#[derive(Debug, Clone)]
pub(crate) enum ClusterState {
    Loaded(Box<ClusterFile>),
    Broken(FileProblem),
    /// Its team folder cannot be reached: listed from the last snapshot.
    Unreachable,
}

/// Every cluster file under `clusters/` of a layer (a directory of `_`-names aside), and what
/// could not be read. A layer with no `clusters/` has none.
pub(crate) fn find_clusters(
    layer: Option<&FolderRoot>,
    clusters: &Path,
) -> (Vec<ClusterEntry>, Vec<FileProblem>) {
    // The same walk as `servers/`: ids are paths, checked by the same rules.
    let found = folder::find_servers(clusters);
    let mut problems = found.problems;
    for folder_file in found.folders {
        problems.push(FileProblem::new(
            &folder_file.file,
            ProblemKind::Invalid,
            "`clusters/` has no folder files: each cluster says all it means",
        ));
    }
    let entries = found
        .servers
        .into_iter()
        .map(|found| {
            let state = match found
                .text
                .and_then(|text| parse_cluster(&found.file, &text))
            {
                Ok(file) => ClusterState::Loaded(Box::new(file)),
                Err(problem) => ClusterState::Broken(problem),
            };
            ClusterEntry {
                key: ClusterKey {
                    folder: layer.cloned(),
                    id: found.id.to_string(),
                },
                file: found.file,
                state,
            }
        })
        .collect();
    (entries, problems)
}

/// The entry's snapshot: every field but its display name and description.
pub(crate) fn snapshot_of_cluster(cluster: &ClusterFile) -> Snapshot {
    snapshot_of(cluster, &["name", "description"])
}

/// Its file under `.spelaion/`, as a change names it.
pub(crate) fn cluster_label(id: &str) -> String {
    format!("{CLUSTERS_DIR}/{id}.toml")
}

/// The entry with `replace` applied to each text that may name a variable: the context, the
/// namespace, each label's value and the workload's name. Never the server, the type or a
/// label's key. Each with its field's name.
pub(crate) fn texts_mut(cluster: &mut ClusterFile) -> Vec<(String, &mut String)> {
    let mut texts: Vec<(String, &mut String)> = vec![
        ("context".into(), &mut cluster.context),
        ("namespace".into(), &mut cluster.namespace),
    ];
    if let Some(selector) = &mut cluster.selector {
        for (key, value) in selector.iter_mut() {
            texts.push((format!("selector.{key}"), value));
        }
    }
    if let Some(workload) = &mut cluster.workload {
        texts.push(("workload.name".into(), &mut workload.name));
    }
    texts
}

/// Checks an entry whose variables are replaced (or stood in for, in `check`): every reason it
/// is not usable, each with the field it is about. `servers` says whether its layer has a
/// server of an id.
pub(crate) fn check_cluster(
    key: &ClusterKey,
    cluster: &ClusterFile,
    team_types: &[&TypesLayer],
    types: &TypesLayer,
    has_server: &dyn Fn(&str) -> bool,
) -> Result<ResolvedCluster, Vec<(Option<String>, String)>> {
    let mut problems: Vec<(Option<String>, String)> = Vec::new();
    let mut refuse = |field: &str, message: String| problems.push((Some(field.into()), message));
    if !context_ok(&cluster.context) {
        refuse(
            "context",
            format!(
                "`context = \"{}\"` cannot be a kubeconfig context: it is empty, starts with \
                 `-`, holds a control character or is longer than 253",
                printable(&cluster.context)
            ),
        );
    }
    if !dns_label(&cluster.namespace) {
        refuse(
            "namespace",
            format!(
                "`namespace = \"{}\"` is not a namespace: lowercase letters, digits and `-`, \
                 starting and ending with a letter or a digit, at most 63",
                printable(&cluster.namespace)
            ),
        );
    }
    let pods = match (&cluster.selector, &cluster.workload) {
        (Some(_), Some(_)) => {
            refuse(
                "workload",
                "both `selector` and `workload`: give at most one".into(),
            );
            ClusterPods::All
        }
        (Some(selector), None) => {
            if selector.is_empty() {
                refuse(
                    "selector",
                    "`[selector]` is empty: give a label, or leave it out for every pod".into(),
                );
            }
            for (label, value) in selector {
                if !label_key(label) {
                    refuse(
                        &format!("selector.{label}"),
                        format!(
                            "`selector` label `{}` is not a label's key: an optional DNS \
                             prefix and `/`, then letters, digits, `-`, `_` and `.`, at most 63",
                            printable(label)
                        ),
                    );
                } else if !(value.is_empty() || label_name(value)) {
                    refuse(
                        &format!("selector.{label}"),
                        format!(
                            "`selector` label `{label}` = `{}` is not a label's value: \
                             letters, digits, `-`, `_` and `.`, at most 63",
                            printable(value)
                        ),
                    );
                }
            }
            ClusterPods::Selector(selector.clone())
        }
        (None, Some(workload)) => {
            if !dns_subdomain(&workload.name) {
                refuse(
                    "workload.name",
                    format!(
                        "`workload.name = \"{}\"` is not a workload's name: lowercase \
                         letters, digits, `-` and `.`, at most 253",
                        printable(&workload.name)
                    ),
                );
            }
            ClusterPods::Workload {
                kind: workload.kind,
                name: workload.name.clone(),
            }
        }
        (None, None) => ClusterPods::All,
    };
    let server = match cluster.server.as_deref() {
        None => None,
        Some(id) => {
            if let Some(reason) = invalid_id_reason(id) {
                refuse(
                    "server",
                    format!(
                        "`server = \"{}\"` is not a server's id: {reason}",
                        printable(id)
                    ),
                );
                None
            } else if !has_server(id) {
                let place = match &key.folder {
                    Some(_) => "its team folder",
                    None => "the personal folder",
                };
                refuse(
                    "server",
                    format!(
                        "`server = \"{id}\"`: there is no server of that id in {place}; a \
                         cluster names a server of its own folder"
                    ),
                );
                None
            } else {
                Some(ConnectionKey {
                    folder: key.folder.clone(),
                    id: ConnectionId::new(id),
                })
            }
        }
    };
    let environment = match cluster.env.as_deref() {
        None => None,
        Some(label) => match resolve_type(label, team_types, types) {
            Ok(environment) => environment,
            Err(TypeRefusal::Unknown { id, known }) => {
                refuse(
                    "env",
                    format!(
                        "`env = \"{label}\"` names no environment type: `{id}` is not one of {}",
                        known.join(", ")
                    ),
                );
                None
            }
            Err(TypeRefusal::Broken(problem)) => {
                refuse(
                    "env",
                    format!(
                        "`env = \"{label}\"` needs the environment types, and {problem}; a \
                         cluster with a type waits until the file loads"
                    ),
                );
                None
            }
        },
    };
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(ResolvedCluster {
        key: key.clone(),
        name: cluster.name.clone().unwrap_or_else(|| file_name(&key.id)),
        context: cluster.context.clone(),
        namespace: cluster.namespace.clone(),
        pods,
        environment,
        server,
    })
}

/// The last part of an id: what an entry without a `name` is called.
fn file_name(id: &str) -> String {
    id.rsplit('/').next().unwrap_or(id).to_owned()
}

/// `text` with its control characters shown escaped, so a message cannot break a line or
/// draw on a terminal.
fn printable(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            if c.is_control() {
                c.escape_default().collect::<Vec<_>>()
            } else {
                vec![c]
            }
        })
        .collect()
}

/// A context as `kubectl` takes it in one `--context=` argument: not empty, not an option, no
/// control character (the core's rule).
fn context_ok(context: &str) -> bool {
    !context.is_empty()
        && context.len() <= 253
        && !context.starts_with('-')
        && !context.chars().any(char::is_control)
}

/// A DNS-1123 label: what a namespace is.
fn dns_label(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// A DNS-1123 subdomain: a workload's name, a label key's prefix.
fn dns_subdomain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 253 && name.split('.').all(dns_label)
}

/// A label's name, or a label's value when not empty.
fn label_name(name: &str) -> bool {
    let first_last = |c: char| c.is_ascii_alphanumeric();
    name.len() <= 63
        && name.chars().next().is_some_and(first_last)
        && name.chars().last().is_some_and(first_last)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

fn label_key(key: &str) -> bool {
    match key.split_once('/') {
        Some((prefix, name)) => dns_subdomain(prefix) && label_name(name),
        None => label_name(key),
    }
}

impl Config {
    /// Every cluster entry of every layer, trusted or not, sorted by key. No variable replaced.
    pub fn clusters(&self) -> Vec<ClusterSummary> {
        self.cluster_entries()
            .iter()
            .map(|entry| ClusterSummary {
                key: entry.key.clone(),
                file: entry.file.clone(),
                listing: match &entry.state {
                    ClusterState::Loaded(cluster) => ClusterListing::Cluster(ClusterOverview {
                        name: cluster
                            .name
                            .clone()
                            .unwrap_or_else(|| file_name(&entry.key.id)),
                        description: cluster.description.clone(),
                        env: cluster.env.clone(),
                        context: cluster.context.clone(),
                        namespace: cluster.namespace.clone(),
                    }),
                    ClusterState::Broken(problem) => ClusterListing::Broken(problem.clone()),
                    ClusterState::Unreachable => ClusterListing::Unreachable,
                },
            })
            .collect()
    }

    /// A cluster's file as it was read, for an editor: `None` if there is no such entry or its
    /// file does not load.
    pub fn cluster(&self, key: &ClusterKey) -> Option<&ClusterFile> {
        match &self.cluster_entry(key)?.state {
            ClusterState::Loaded(cluster) => Some(cluster),
            ClusterState::Broken(_) | ClusterState::Unreachable => None,
        }
    }

    pub(crate) fn cluster_entry(&self, key: &ClusterKey) -> Option<&ClusterEntry> {
        let entries = self.cluster_entries();
        entries
            .binary_search_by(|entry| entry.key.cmp(key))
            .ok()
            .map(|index| &entries[index])
    }

    /// The cluster entry ready to use. It refuses in this order, resolving nothing of the entry
    /// before refusing it: it exists; its team folder is reachable and trusted; it and the
    /// environment types are as they were when trusted; every per-person variable has a value;
    /// it is valid. `${env:…}` is read from the app's own environment.
    pub fn resolve_cluster(&self, key: &ClusterKey) -> Result<ResolvedCluster, ClusterError> {
        self.resolve_cluster_with(key, &|name| std::env::var(name).ok())
    }

    /// [`resolve_cluster`](Self::resolve_cluster), with `${env:<NAME>}` read from
    /// `environment`.
    pub fn resolve_cluster_with(
        &self,
        key: &ClusterKey,
        environment: &dyn Fn(&str) -> Option<String>,
    ) -> Result<ResolvedCluster, ClusterError> {
        let entry = self
            .cluster_entry(key)
            .ok_or_else(|| ClusterError::NotFound { key: key.clone() })?;
        if let Some(folder) = &key.folder {
            if self.is_unreachable(folder) {
                return Err(ClusterError::Unreachable {
                    folder: folder.clone(),
                });
            }
            let Some(trusted) = self.trust_state().folder(folder) else {
                return Err(ClusterError::Untrusted {
                    folder: folder.clone(),
                });
            };
            let changes = self.cluster_review(entry, folder, trusted);
            if !changes.is_empty() {
                return Err(ClusterError::NeedsReview {
                    key: key.clone(),
                    changes,
                });
            }
        }
        let invalid = |message: String| ClusterError::Invalid {
            key: key.clone(),
            message: format!("{}: {message}", entry.file.display()),
        };
        let cluster = match &entry.state {
            ClusterState::Loaded(cluster) => cluster,
            ClusterState::Broken(problem) => {
                return Err(ClusterError::Invalid {
                    key: key.clone(),
                    message: problem.to_string(),
                });
            }
            ClusterState::Unreachable => {
                return Err(ClusterError::Unreachable {
                    folder: key.folder.clone().unwrap_or_else(|| FolderRoot::new("")),
                });
            }
        };
        let mut replaced = (**cluster).clone();
        let mut replacer = Replacer::new(self.user_state(), environment);
        for (field, text) in texts_mut(&mut replaced) {
            if let Some(value) = replacer.replace(crate::VariableLabel::Cluster(field), None, text)
            {
                *text = value;
            }
        }
        if !replacer.missing.is_empty() {
            return Err(ClusterError::MissingVariables {
                names: replacer.missing,
            });
        }
        if !replacer.problems.is_empty() {
            return Err(invalid(
                replacer
                    .problems
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
        let teams: Vec<&TypesLayer> = key
            .folder
            .as_ref()
            .and_then(|folder| self.team_types(folder))
            .into_iter()
            .collect();
        let has_server = |id: &str| {
            self.has_server(&ConnectionKey {
                folder: key.folder.clone(),
                id: ConnectionId::new(id),
            })
        };
        check_cluster(key, &replaced, &teams, self.personal_types(), &has_server).map_err(
            |problems| {
                invalid(
                    problems
                        .into_iter()
                        .map(|(_, message)| message)
                        .collect::<Vec<_>>()
                        .join("; "),
                )
            },
        )
    }

    /// What of a team cluster differs from the folder's snapshots: the entry, and the
    /// environment types (its type's safeguards are part of what it means).
    fn cluster_review(
        &self,
        entry: &ClusterEntry,
        folder: &FolderRoot,
        trusted: &TrustedFolder,
    ) -> Vec<FieldChange> {
        let mut found = Vec::new();
        if let ClusterState::Loaded(cluster) = &entry.state {
            found.extend(changes(
                &cluster_label(&entry.key.id),
                trusted.clusters.get(&entry.key.id),
                Some(&snapshot_of_cluster(cluster)),
            ));
        }
        let types_now = self.team_types(folder).and_then(safeguards_snapshot);
        found.extend(changes(
            "connection-types.toml",
            trusted.connection_types.as_ref(),
            types_now.as_ref(),
        ));
        found
    }

    /// The snapshots of every cluster of `root` that loads, by id: what trusting records.
    pub(crate) fn cluster_snapshots(&self, root: &FolderRoot) -> BTreeMap<String, Snapshot> {
        self.cluster_entries()
            .iter()
            .filter(|entry| entry.key.folder.as_ref() == Some(root))
            .filter_map(|entry| match &entry.state {
                ClusterState::Loaded(cluster) => {
                    Some((entry.key.id.clone(), snapshot_of_cluster(cluster)))
                }
                ClusterState::Broken(_) | ClusterState::Unreachable => None,
            })
            .collect()
    }

    /// The ids of every cluster file of `root` that does not load: shown with its problem,
    /// not reviewed, until it loads.
    pub(crate) fn broken_cluster_ids(&self, root: &FolderRoot) -> Vec<String> {
        self.cluster_entries()
            .iter()
            .filter(|entry| entry.key.folder.as_ref() == Some(root))
            .filter(|entry| matches!(entry.state, ClusterState::Broken(_)))
            .map(|entry| entry.key.id.clone())
            .collect()
    }
}
