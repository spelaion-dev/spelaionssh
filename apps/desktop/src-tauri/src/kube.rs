//! A host's Kubernetes in the window (SSH-100, CONT-8): its contexts, namespaces, workloads and
//! pods through the host's own `kubectl` (SSH-104), a pod's shell or followed logs as a session,
//! and a whole workload opened at once, each pod in a pane of one tab, in one input group
//! (ADR-009). The core checks every name and builds every command (ADR-022): these commands only
//! carry the person's choice, and the questions go to the window that asked.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::kube::{
    KubeError, Kubectl, OpenAllError, Pod, PodPhase, PodTarget, Workload, WorkloadKind,
};
use spelaionssh_core::{GroupError, Joining};
use spelaionssh_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::connections::ConnectionKeyItem;
use crate::containers::{ContainerSessionItem, asking};
use crate::error::{CmdResult, CommandError};
use crate::sessions::{SessionIdItem, Sessions, TerminalSizeItem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorkloadKindItem {
    Deployment,
    StatefulSet,
    DaemonSet,
    Job,
}

impl From<WorkloadKind> for WorkloadKindItem {
    fn from(kind: WorkloadKind) -> Self {
        match kind {
            WorkloadKind::Deployment => Self::Deployment,
            WorkloadKind::StatefulSet => Self::StatefulSet,
            WorkloadKind::DaemonSet => Self::DaemonSet,
            WorkloadKind::Job => Self::Job,
        }
    }
}

/// A workload: how many of its pods are ready of how many it wants, and the labels that select
/// its pods, which the page hands back to list or open them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkloadItem {
    pub kind: WorkloadKindItem,
    pub name: String,
    pub desired: u32,
    pub ready: u32,
    pub selector: BTreeMap<String, String>,
}

impl From<Workload> for WorkloadItem {
    fn from(workload: Workload) -> Self {
        Self {
            kind: workload.kind.into(),
            name: workload.name,
            desired: workload.desired,
            ready: workload.ready,
            selector: workload.selector,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PodPhaseItem {
    Pending,
    Running,
    Succeeded,
    Failed,
    Unknown,
}

impl From<PodPhase> for PodPhaseItem {
    fn from(phase: PodPhase) -> Self {
        match phase {
            PodPhase::Pending => Self::Pending,
            PodPhase::Running => Self::Running,
            PodPhase::Succeeded => Self::Succeeded,
            PodPhase::Failed => Self::Failed,
            PodPhase::Unknown => Self::Unknown,
        }
    }
}

/// A pod: its phase and its containers' names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PodItem {
    pub name: String,
    pub phase: PodPhaseItem,
    pub containers: Vec<String>,
}

impl From<Pod> for PodItem {
    fn from(pod: Pod) -> Self {
        Self {
            name: pod.name,
            phase: pod.phase.into(),
            containers: pod.containers.into_iter().map(|c| c.name).collect(),
        }
    }
}

/// A pod's container a session opens in, through its tab's host: kept with the tab, so a split,
/// a duplicate or a moved tab opens the same pod again. No container: the pod's default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PodTargetItem {
    pub context: String,
    pub namespace: String,
    pub pod: String,
    pub container: Option<String>,
    pub session: ContainerSessionItem,
}

impl From<PodTargetItem> for PodTarget {
    fn from(target: PodTargetItem) -> Self {
        Self {
            context: target.context,
            namespace: target.namespace,
            pod: target.pod,
            container: target.container,
            session: target.session.into(),
        }
    }
}

/// One pod of a workload opened at once, and its session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenedPodItem {
    pub target: PodTargetItem,
    pub session: SessionIdItem,
}

/// A workload opened at once: its input group and its pods' sessions, in the pods' order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenedWorkloadItem {
    pub group: u32,
    pub pods: Vec<OpenedPodItem>,
}

/// An input group as the core has it (ADR-009): its members, in the order they joined, and those
/// that are not connected now, which the group skips.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InputGroupItem {
    pub group: u32,
    pub members: Vec<SessionIdItem>,
    pub not_connected: Vec<SessionIdItem>,
}

fn failed(error: KubeError) -> CommandError {
    CommandError::NotOpened {
        detail: error.to_string(),
    }
}

/// The `kubectl` of `key`'s host, asking in the window that called.
fn kubectl(
    key: &ConnectionKeyItem,
    window: &WebviewWindow,
    state: &State<'_, Option<Sessions>>,
) -> CmdResult<Kubectl> {
    let key: spelaionssh_core::ConnectionKey = key.clone().into();
    let (core, interaction) = asking(&key, window, state)?;
    Ok(Kubectl::on_host(&core, key, interaction))
}

/// The contexts of the host's kubeconfig.
#[command]
pub async fn host_kube_contexts(
    key: ConnectionKeyItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    kubectl(&key, &window, &state)?
        .contexts()
        .await
        .map_err(failed)
}

/// The namespaces of `context`, by name.
#[command]
pub async fn host_kube_namespaces(
    key: ConnectionKeyItem,
    context: String,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    Ok(kubectl(&key, &window, &state)?
        .namespaces(&context)
        .await
        .map_err(failed)?
        .into_iter()
        .map(|namespace| namespace.name)
        .collect())
}

/// The workloads of `namespace`.
#[command]
pub async fn host_kube_workloads(
    key: ConnectionKeyItem,
    context: String,
    namespace: String,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<WorkloadItem>> {
    Ok(kubectl(&key, &window, &state)?
        .workloads(&context, &namespace)
        .await
        .map_err(failed)?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// The pods `selector` selects in `namespace`: a workload's. An empty selector selects none.
#[command]
pub async fn host_kube_pods(
    key: ConnectionKeyItem,
    context: String,
    namespace: String,
    selector: BTreeMap<String, String>,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<PodItem>> {
    if selector.is_empty() {
        return Ok(Vec::new());
    }
    Ok(kubectl(&key, &window, &state)?
        .pods(&context, &namespace, Some(&selector))
        .await
        .map_err(failed)?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Opens a pod's shell or its followed logs as a session, through the host's `kubectl`.
#[command]
pub async fn open_pod_session(
    key: ConnectionKeyItem,
    target: PodTargetItem,
    size: TerminalSizeItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SessionIdItem> {
    let key: spelaionssh_core::ConnectionKey = key.into();
    let (core, interaction) = asking(&key, &window, &state)?;
    let session = core
        .open_pod_on_host(&key, target.into(), size.into(), interaction)
        .map_err(failed)?;
    Ok(SessionIdItem(session.0))
}

/// Opens a shell in every running pod `selector` selects, all in one new input group (SSH-100):
/// what is typed in one reaches every one. `agreed`: the page asked the person first, as a
/// production host needs; without it such a host opens nothing.
#[command]
#[allow(clippy::too_many_arguments)]
pub async fn open_workload(
    key: ConnectionKeyItem,
    context: String,
    namespace: String,
    selector: BTreeMap<String, String>,
    agreed: bool,
    size: TerminalSizeItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<OpenedWorkloadItem> {
    let core_key: spelaionssh_core::ConnectionKey = key.clone().into();
    let (core, interaction) = asking(&core_key, &window, &state)?;
    let pods = if selector.is_empty() {
        Vec::new()
    } else {
        Kubectl::on_host(&core, core_key.clone(), interaction.clone())
            .pods(&context, &namespace, Some(&selector))
            .await
            .map_err(failed)?
    };
    let targets: Vec<PodTargetItem> = pods
        .into_iter()
        .filter(|pod| pod.phase == PodPhase::Running)
        .map(|pod| PodTargetItem {
            context: context.clone(),
            namespace: namespace.clone(),
            pod: pod.name,
            container: None,
            session: ContainerSessionItem::Shell,
        })
        .collect();
    let joining = if agreed {
        Joining::PersonAgreed
    } else {
        Joining::NotAsked
    };
    let (group, sessions) = core
        .open_pods_grouped(
            &core_key,
            targets.iter().cloned().map(Into::into).collect(),
            size.into(),
            joining,
            interaction,
        )
        .map_err(|error| match error {
            OpenAllError::NoPods => CommandError::NotOpened {
                detail: error.to_string(),
            },
            OpenAllError::Kube(error) => failed(error),
            OpenAllError::Group(error) => grouped(error),
        })?;
    Ok(OpenedWorkloadItem {
        group: u32::try_from(group.0).unwrap_or(u32::MAX),
        pods: targets
            .into_iter()
            .zip(sessions)
            .map(|(target, session)| OpenedPodItem {
                target,
                session: SessionIdItem(session.0),
            })
            .collect(),
    })
}

fn grouped(error: GroupError) -> CommandError {
    CommandError::NotOpened {
        detail: error.to_string(),
    }
}

/// The input groups the core has now (ADR-009): the page reads them again at each change, and
/// marks every member's pane.
#[command]
pub async fn input_groups(state: State<'_, Option<Sessions>>) -> CmdResult<Vec<InputGroupItem>> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    Ok(sessions
        .core
        .groups()
        .into_iter()
        .map(|group| InputGroupItem {
            group: u32::try_from(group.group.0).unwrap_or(u32::MAX),
            members: group
                .members
                .into_iter()
                .map(|m| SessionIdItem(m.0))
                .collect(),
            not_connected: group
                .not_connected
                .into_iter()
                .map(|m| SessionIdItem(m.0))
                .collect(),
        })
        .collect())
}
