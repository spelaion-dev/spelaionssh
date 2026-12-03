//! A host's containers in the window (SSH-95, CONT-1 to CONT-4): the panel's commands over the
//! core's (SSH-93, SSH-94). The core checks every name and runs the host's own engine; these
//! commands only carry the person's choice, and the questions go to the window that asked.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::containers::{
    Container, ContainerAction, ContainerEngine, ContainerError, ContainerSession, ContainerState,
    ContainerTarget, HostContainers,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContainerSessionItem {
    Shell,
    Logs,
}

fn failed(error: ContainerError) -> CommandError {
    CommandError::NotOpened {
        detail: error.to_string(),
    }
}

/// The core and the window's interaction, named after the host.
fn asking(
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
    Ok(
        match core
            .host_containers(&key, interaction)
            .await
            .map_err(failed)?
        {
            HostContainers::Listed { engine, containers } => HostContainersItem::Listed {
                engine: engine.into(),
                containers: containers.into_iter().map(Into::into).collect(),
            },
            HostContainers::NoEngine => HostContainersItem::NoEngine,
            HostContainers::NotAllowed { engine, message } => HostContainersItem::NotAllowed {
                engine: engine.into(),
                message,
            },
        },
    )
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
    let action = match action {
        ContainerActionItem::Start => ContainerAction::Start,
        ContainerActionItem::Stop => ContainerAction::Stop,
        ContainerActionItem::Restart => ContainerAction::Restart,
    };
    core.container_action(&key, engine.into(), &name, action, interaction)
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
        session: match session {
            ContainerSessionItem::Shell => ContainerSession::Shell,
            ContainerSessionItem::Logs => ContainerSession::Logs,
        },
    };
    let session = core
        .open_container(&key, target, size.into(), interaction)
        .map_err(failed)?;
    Ok(SessionIdItem(session.0))
}
