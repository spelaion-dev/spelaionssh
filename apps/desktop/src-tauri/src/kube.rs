//! Kubernetes in the window (SSH-100, SSH-101, CONT-7, CONT-8): contexts, namespaces, workloads
//! and pods through a host's own `kubectl` (SSH-104) or the person's own (the settings'
//! `[kubernetes]`, SSH-99), a pod's shell or followed logs as a session, a pod's port forwarded
//! here (the person's `kubectl` only), and a whole workload opened at once, each pod in a pane
//! of one tab, in one input group (ADR-009). It shows and opens: nothing edits, deletes or
//! deploys (ADR-015). The core checks every name and builds every command (ADR-022): these commands only
//! carry the person's choice, and the questions go to the window that asked.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::Joining;
use spelaionssh_core::forwards::KubeTarget;
use spelaionssh_core::kube::{
    KubeError, Kubectl, Pod, PodPhase, PodTarget, Workload, WorkloadKind,
};
use spelaionssh_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::connections::ConnectionKeyItem;
use crate::containers::{ContainerSessionItem, asking};
use crate::error::{CmdResult, CommandError};
use crate::forwards::ForwardIdItem;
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

/// A pod: its phase, its containers' names and the workload it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PodItem {
    pub name: String,
    pub phase: PodPhaseItem,
    pub containers: Vec<String>,
    /// The workload that controls it; `null` for none, or a kind not listed.
    pub owner: Option<PodOwnerItem>,
}

/// The workload a pod belongs to: its kind and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PodOwnerItem {
    pub kind: WorkloadKindItem,
    pub name: String,
}

impl From<Pod> for PodItem {
    fn from(pod: Pod) -> Self {
        Self {
            name: pod.name,
            phase: pod.phase.into(),
            containers: pod.containers.into_iter().map(|c| c.name).collect(),
            owner: pod.owner.map(|owner| PodOwnerItem {
                kind: owner.kind.into(),
                name: owner.name,
            }),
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
    crate::reasons::kube(error).into_error(crate::reasons::not_opened)
}

/// The `kubectl` of `key`'s host, asking in the window that called; with no key, the person's
/// own, from the settings as they are now.
fn kubectl(
    key: Option<&ConnectionKeyItem>,
    window: &WebviewWindow,
    state: &State<'_, Option<Sessions>>,
) -> CmdResult<Kubectl> {
    match key {
        Some(key) => {
            let key: spelaionssh_core::ConnectionKey = key.clone().into();
            let (core, interaction) = asking(&key, window, state)?;
            Ok(Kubectl::on_host(&core, key, interaction))
        }
        None => personal(),
    }
}

/// The person's own `kubectl` (SSH-99): the settings' program and kubeconfig.
fn personal() -> CmdResult<Kubectl> {
    Kubectl::from_settings(&crate::settings::current().kubernetes).map_err(failed)
}

fn core_of(state: &State<'_, Option<Sessions>>) -> CmdResult<spelaionssh_core::Core> {
    state
        .as_ref()
        .map(|sessions| sessions.core.clone())
        .ok_or(CommandError::NoPersonalFolder)
}

/// Whether the settings' `kubectl` is on this machine (SSH-101): found, not run. The window
/// offers the person's clusters only then.
#[command]
pub async fn local_kubectl() -> CmdResult<bool> {
    Ok(personal().is_ok())
}

/// The contexts of the host's kubeconfig, or of the person's.
#[command]
pub async fn host_kube_contexts(
    key: Option<ConnectionKeyItem>,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    kubectl(key.as_ref(), &window, &state)?
        .contexts()
        .await
        .map_err(failed)
}

/// The namespaces of `context`, by name.
#[command]
pub async fn host_kube_namespaces(
    key: Option<ConnectionKeyItem>,
    context: String,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    Ok(kubectl(key.as_ref(), &window, &state)?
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
    key: Option<ConnectionKeyItem>,
    context: String,
    namespace: String,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<WorkloadItem>> {
    Ok(kubectl(key.as_ref(), &window, &state)?
        .workloads(&context, &namespace)
        .await
        .map_err(failed)?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Every pod of `namespace` (SSH-262): the Kubernetes tree's pods, each with its workload.
#[command]
pub async fn host_kube_pods(
    key: Option<ConnectionKeyItem>,
    context: String,
    namespace: String,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<PodItem>> {
    Ok(kubectl(key.as_ref(), &window, &state)?
        .pods(&context, &namespace, None)
        .await
        .map_err(failed)?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Opens a pod's shell or its followed logs as a session, through the host's `kubectl` or, with
/// no key, the person's own (a session on this machine).
#[command]
pub async fn open_pod_session(
    key: Option<ConnectionKeyItem>,
    target: PodTargetItem,
    size: TerminalSizeItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SessionIdItem> {
    let core = core_of(&state)?;
    let session = match key {
        Some(key) => {
            let key: spelaionssh_core::ConnectionKey = key.into();
            let (core, interaction) = asking(&key, &window, &state)?;
            core.open_pod_on_host(&key, target.into(), size.into(), interaction)
        }
        None => core.open_local_pod(&personal()?, target.into(), size.into()),
    }
    .map_err(failed)?;
    Ok(crate::windows::opened(&window, &core, session))
}

/// Forwards `port` of this machine (0: a free one) to `to_port` of a pod, through the person's
/// own `kubectl` (CONT-9, SSH-101): listed with the other forwards, where it is stopped. A
/// host's `kubectl` would listen on the host, not here, so there is none for it.
#[command]
pub async fn forward_pod_port(
    context: String,
    namespace: String,
    pod: String,
    to_port: u16,
    port: u16,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ForwardIdItem> {
    let core = core_of(&state)?;
    let id = personal()?
        .port_forward(
            core.forwards(),
            &context,
            &namespace,
            KubeTarget::Pod(pod),
            port,
            to_port,
        )
        .map_err(failed)?;
    Ok(ForwardIdItem(id.0))
}

/// Opens a shell in every running pod `selector` selects, all in one new input group (SSH-100):
/// what is typed in one reaches every one. `agreed`: the page asked the person first, as a
/// production host needs; without it such a host opens nothing. With no key, through the
/// person's own `kubectl`, as sessions on this machine.
#[command]
#[allow(clippy::too_many_arguments)]
pub async fn open_workload(
    key: Option<ConnectionKeyItem>,
    context: String,
    namespace: String,
    selector: BTreeMap<String, String>,
    agreed: bool,
    size: TerminalSizeItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<OpenedWorkloadItem> {
    let kubectl = kubectl(key.as_ref(), &window, &state)?;
    let pods = if selector.is_empty() {
        Vec::new()
    } else {
        kubectl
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
    let opening = targets.iter().cloned().map(Into::into).collect();
    let opened = match key {
        Some(key) => {
            let key: spelaionssh_core::ConnectionKey = key.into();
            let (core, interaction) = asking(&key, &window, &state)?;
            core.open_pods_grouped(&key, opening, size.into(), joining, interaction)
        }
        None => core_of(&state)?.open_local_pods_grouped(&kubectl, opening, size.into()),
    };
    let (group, sessions) = opened
        .map_err(|error| crate::reasons::open_all(error).into_error(crate::reasons::not_opened))?;
    let core = core_of(&state)?;
    Ok(OpenedWorkloadItem {
        group: u32::try_from(group.0).unwrap_or(u32::MAX),
        pods: targets
            .into_iter()
            .zip(sessions)
            .map(|(target, session)| OpenedPodItem {
                target,
                session: crate::windows::opened(&window, &core, session),
            })
            .collect(),
    })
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
