//! A host's containers in the window (SSH-95, CONT-1 to CONT-4), and this machine's own
//! (SSH-183, CONT-13): the panel's commands over the core's (SSH-93, SSH-94, SSH-98). The core checks every name and runs the host's own engine; these
//! commands only carry the person's choice, and the questions go to the window that asked.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::containers::{
    Container, ContainerAction, ContainerEngine, ContainerError, ContainerSession, ContainerState,
    ContainerTarget, HostContainers, LocalEngines,
};
use spelaionssh_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::connections::ConnectionKeyItem;
use crate::error::{CmdResult, CommandError};
use crate::sessions::{SessionIdItem, Sessions, TerminalSizeItem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContainerEngineItem {
    Docker,
    Podman,
}

impl From<ContainerEngine> for ContainerEngineItem {
    fn from(engine: ContainerEngine) -> Self {
        match engine {
            ContainerEngine::Docker => Self::Docker,
            ContainerEngine::Podman => Self::Podman,
        }
    }
}

impl From<ContainerEngineItem> for ContainerEngine {
    fn from(engine: ContainerEngineItem) -> Self {
        match engine {
            ContainerEngineItem::Docker => Self::Docker,
            ContainerEngineItem::Podman => Self::Podman,
        }
    }
}

/// What a container is doing, as its engine says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ContainerStateItem {
    Created,
    Running,
    Paused,
    Restarting,
    Removing,
    Exited,
    Dead,
    /// A state this version does not know, as the engine wrote it.
    Other {
        text: String,
    },
}

impl From<ContainerState> for ContainerStateItem {
    fn from(state: ContainerState) -> Self {
        match state {
            ContainerState::Created => Self::Created,
            ContainerState::Running => Self::Running,
            ContainerState::Paused => Self::Paused,
            ContainerState::Restarting => Self::Restarting,
            ContainerState::Removing => Self::Removing,
            ContainerState::Exited => Self::Exited,
            ContainerState::Dead => Self::Dead,
            ContainerState::Other(text) => Self::Other { text },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ContainerItem {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: ContainerStateItem,
    /// The engine's own words (`Up 3 minutes`).
    pub status: String,
    pub labels: BTreeMap<String, String>,
}

impl From<Container> for ContainerItem {
    fn from(container: Container) -> Self {
        Self {
            id: container.id,
            name: container.name,
            image: container.image,
            state: container.state.into(),
            status: container.status,
            labels: container.labels,
        }
    }
}

/// A host's containers, or why there are none to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HostContainersItem {
    Listed {
        engine: ContainerEngineItem,
        containers: Vec<ContainerItem>,
    },
    /// Neither `docker` nor `podman` for this account.
    NoEngine,
    /// The engine refused this account, in its own words.
    NotAllowed {
        engine: ContainerEngineItem,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContainerActionItem {
    Start,
    Stop,
    Restart,
}

/// Where a container of a tab runs: on its tab's host, over its connection, or on this machine
/// (SSH-183). A split, a duplicate or a moved tab opens it again in the same place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContainerPlaceItem {
    Host,
    Local,
}

impl From<ContainerActionItem> for ContainerAction {
    fn from(action: ContainerActionItem) -> Self {
        match action {
            ContainerActionItem::Start => Self::Start,
            ContainerActionItem::Stop => Self::Stop,
            ContainerActionItem::Restart => Self::Restart,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContainerSessionItem {
    Shell,
    Logs,
}

impl From<ContainerSessionItem> for ContainerSession {
    fn from(session: ContainerSessionItem) -> Self {
        match session {
            ContainerSessionItem::Shell => Self::Shell,
            ContainerSessionItem::Logs => Self::Logs,
        }
    }
}

fn failed(error: ContainerError) -> CommandError {
    crate::reasons::container(error).into_error(crate::reasons::not_opened)
}

/// The core and the window's interaction, named after the host.
pub(crate) fn asking(
    key: &spelaionssh_core::ConnectionKey,
    window: &WebviewWindow,
    state: &State<'_, Option<Sessions>>,
) -> CmdResult<(
    spelaionssh_core::Core,
    std::sync::Arc<dyn spelaionssh_core::Interaction>,
)> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let core = sessions.core.clone();
    let name = sessions
        .core
        .sessions()
        .into_iter()
        .find(|summary| summary.connection.as_ref() == Some(key))
        .map_or_else(|| key.id.to_string(), |summary| summary.name);
    let interaction = crate::prompts::interaction(&sessions.prompts, window, name);
    Ok((core, interaction))
}

/// The containers of `key`'s host (CONT-1), asked on its connection.
#[command]
pub async fn host_containers(
    key: ConnectionKeyItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<HostContainersItem> {
    let key: spelaionssh_core::ConnectionKey = key.into();
    let (core, interaction) = asking(&key, &window, &state)?;
    Ok(listed(
        core.host_containers(&key, interaction)
            .await
            .map_err(failed)?,
    ))
}

/// Starts, stops or restarts a container (CONT-4); the page has asked the person first.
#[command]
pub async fn container_action(
    key: ConnectionKeyItem,
    engine: ContainerEngineItem,
    name: String,
    action: ContainerActionItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let key: spelaionssh_core::ConnectionKey = key.into();
    let (core, interaction) = asking(&key, &window, &state)?;
    core.container_action(&key, engine.into(), &name, action.into(), interaction)
        .await
        .map_err(failed)
}

/// Opens a container's shell or its followed logs as a session (CONT-2, CONT-3).
#[command]
pub async fn open_container_session(
    key: ConnectionKeyItem,
    engine: ContainerEngineItem,
    name: String,
    session: ContainerSessionItem,
    size: TerminalSizeItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SessionIdItem> {
    let key: spelaionssh_core::ConnectionKey = key.into();
    let (core, interaction) = asking(&key, &window, &state)?;
    let target = ContainerTarget {
        engine: engine.into(),
        name,
        session: session.into(),
    };
    let session = core
        .open_container(&key, target, size.into(), interaction)
        .map_err(failed)?;
    Ok(crate::windows::opened(&window, &core, session))
}

/// The listing's answer as the page reads it.
fn listed(containers: HostContainers) -> HostContainersItem {
    match containers {
        HostContainers::Listed { engine, containers } => HostContainersItem::Listed {
            engine: engine.into(),
            containers: containers.into_iter().map(Into::into).collect(),
        },
        HostContainers::NoEngine => HostContainersItem::NoEngine,
        HostContainers::NotAllowed { engine, message } => HostContainersItem::NotAllowed {
            engine: engine.into(),
            message,
        },
    }
}

fn core_of(state: &State<'_, Option<Sessions>>) -> CmdResult<spelaionssh_core::Core> {
    state
        .as_ref()
        .map(|sessions| sessions.core.clone())
        .ok_or(CommandError::NoPersonalFolder)
}

/// This machine's engine (SSH-183, CONT-13), found on the person's own `PATH` without running
/// it; `None` where neither `docker` nor `podman` is, and the window shows nothing of it then.
#[command]
pub async fn local_engine() -> CmdResult<Option<ContainerEngineItem>> {
    Ok(LocalEngines::default().installed().map(Into::into))
}

/// This machine's own containers (SSH-183, CONT-13): its Docker, else its Podman, with the
/// person's own context. The core runs the engine from a list of arguments, never a shell.
#[command]
pub async fn local_containers(state: State<'_, Option<Sessions>>) -> CmdResult<HostContainersItem> {
    let core = core_of(&state)?;
    Ok(listed(
        core.local_containers(&LocalEngines::default())
            .await
            .map_err(failed)?,
    ))
}

/// Starts, stops or restarts one of this machine's containers (SSH-183); the page has asked the
/// person first, and the core checks the name.
#[command]
pub async fn local_container_action(
    engine: ContainerEngineItem,
    name: String,
    action: ContainerActionItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let core = core_of(&state)?;
    core.local_container_action(
        &LocalEngines::default(),
        engine.into(),
        &name,
        action.into(),
    )
    .await
    .map_err(failed)
}

/// Opens a shell in one of this machine's containers, or its followed logs, as a session on
/// this machine (SSH-183).
#[command]
pub async fn open_local_container_session(
    engine: ContainerEngineItem,
    name: String,
    session: ContainerSessionItem,
    size: TerminalSizeItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SessionIdItem> {
    let core = core_of(&state)?;
    let target = ContainerTarget {
        engine: engine.into(),
        name,
        session: session.into(),
    };
    let session = core
        .open_local_container(&LocalEngines::default(), target, size.into())
        .map_err(failed)?;
    Ok(crate::windows::opened(&window, &core, session))
}
