//! Port forwards in the window (SSH-68, FWD-2): a connection's `[[forwards]]`, as its files
//! say them, started on its server's connection with no terminal (`Core::open_forward`), the
//! core's forwards listed with their state and errors, stopped, and told to every window as
//! they change. Listening is on `127.0.0.1` only (FWD-3); the core decides it.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{ForwardEntry, personal_folder};
use spelaionssh_core::Said;
use spelaionssh_core::forwards::{
    Forward, ForwardEvent, ForwardId, ForwardOwner, ForwardState, ForwardSummary, KubeTarget,
};
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, State, WebviewWindow};
use tauri_specta::Event;

use crate::connections::{ConnectionKeyItem, ForwardItem, ForwardKindItem};
use crate::error::{CmdResult, CommandError};
use crate::sessions::Sessions;

/// A forward's id on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct ForwardIdItem(#[specta(type = u32)] pub u64);

/// A forward's lifecycle, as the core has it (`ForwardState`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ForwardStateItem {
    Opening,
    /// Listening on this machine's `127.0.0.1:port`, or on the server's for a remote forward.
    Listening {
        port: u32,
    },
    Failed {
        #[specta(type = String)]
        message: Said,
    },
    Stopped,
}

impl From<ForwardState> for ForwardStateItem {
    fn from(state: ForwardState) -> Self {
        match state {
            ForwardState::Opening => Self::Opening,
            ForwardState::Listening { port } => Self::Listening { port },
            ForwardState::Failed { message } => Self::Failed { message },
            ForwardState::Stopped => Self::Stopped,
        }
    }
}

/// Whose forward it is: a server's, on its connection, or a cluster's, through `kubectl`
/// (`ForwardOwner`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ForwardOwnerItem {
    Connection {
        key: ConnectionKeyItem,
    },
    /// A cluster, by the kubeconfig context its forward names.
    Cluster {
        context: String,
    },
}

impl From<&ForwardOwner> for ForwardOwnerItem {
    fn from(owner: &ForwardOwner) -> Self {
        match owner {
            ForwardOwner::Connection(key) => Self::Connection {
                key: ConnectionKeyItem::from(key),
            },
            ForwardOwner::Cluster { context } => Self::Cluster {
                context: context.clone(),
            },
        }
    }
}

/// What a Kubernetes forward reaches, as `kubectl` names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", content = "name", rename_all = "camelCase")]
pub enum KubeTargetItem {
    Pod(String),
    Service(String),
}

/// What a running forward does: one of a server's (local, remote or dynamic, as its files say
/// them) or `kubectl port-forward` to a pod or a service (SSH-103).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "via", rename_all = "camelCase")]
pub enum RunningForwardItem {
    Server {
        forward: ForwardItem,
    },
    Kubernetes {
        port: u16,
        namespace: String,
        target: KubeTargetItem,
        #[serde(rename = "toPort")]
        to_port: u16,
    },
}

/// A running (or finished) forward, as the window lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ForwardRunItem {
    pub id: ForwardIdItem,
    pub owner: ForwardOwnerItem,
    pub forward: RunningForwardItem,
    pub state: ForwardStateItem,
}

/// What a running forward does. Its item does not say whether a session started it: the
/// Forwards view shows it as any other (SSH-174).
fn item(forward: &Forward) -> RunningForwardItem {
    let server = |forward| RunningForwardItem::Server { forward };
    match forward {
        Forward::Local {
            port,
            to_host,
            to_port,
        } => server(ForwardItem {
            kind: ForwardKindItem::Local,
            port: *port,
            to_host: Some(to_host.clone()),
            to_port: Some(*to_port),
            with_session: false,
        }),
        Forward::Remote {
            port,
            to_host,
            to_port,
        } => server(ForwardItem {
            kind: ForwardKindItem::Remote,
            port: u16::try_from(*port).unwrap_or(0),
            to_host: Some(to_host.clone()),
            to_port: Some(*to_port),
            with_session: false,
        }),
        Forward::Dynamic { port } => server(ForwardItem {
            kind: ForwardKindItem::Dynamic,
            port: *port,
            to_host: None,
            to_port: None,
            with_session: false,
        }),
        Forward::Kubernetes {
            port,
            context: _,
            namespace,
            target,
            to_port,
        } => RunningForwardItem::Kubernetes {
            port: *port,
            namespace: namespace.clone(),
            target: match target {
                KubeTarget::Pod(name) => KubeTargetItem::Pod(name.clone()),
                KubeTarget::Service(name) => KubeTargetItem::Service(name.clone()),
            },
            to_port: *to_port,
        },
    }
}

impl From<ForwardSummary> for ForwardRunItem {
    fn from(summary: ForwardSummary) -> Self {
        Self {
            id: ForwardIdItem(summary.id.0),
            owner: ForwardOwnerItem::from(&summary.owner),
            forward: item(&summary.forward),
            state: summary.state.into(),
        }
    }
}

/// A forward the core can run, from a checked entry of a server's files.
pub(crate) fn forward_of(entry: &ForwardEntry) -> Option<Forward> {
    Forward::of_entry(entry)
}

/// A forward changed, told to every window.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ForwardChanged {
    pub id: ForwardIdItem,
    pub state: ForwardStateItem,
}

/// The finished forwards were cleared, told to every window: each lists them again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ForwardsCleared;

/// Tells every window of every change of the forwards, in order.
pub fn announce_to(sessions: &Sessions, app: AppHandle) {
    let mut events = sessions.core().forwards().subscribe();
    tauri::async_runtime::spawn(async move {
        while let Some(ForwardEvent { id, state }) = events.recv().await {
            let _ = ForwardChanged {
                id: ForwardIdItem(id.0),
                state: state.into(),
            }
            .emit(&app);
        }
    });
}

fn sessions<'a>(state: &'a State<'_, Option<Sessions>>) -> CmdResult<&'a Sessions> {
    state.as_ref().ok_or(CommandError::NoPersonalFolder)
}

/// Every forward the core has, oldest first.
#[command]
pub async fn forwards_list(state: State<'_, Option<Sessions>>) -> CmdResult<Vec<ForwardRunItem>> {
    let mut list: Vec<ForwardRunItem> = sessions(&state)?
        .core()
        .forwards()
        .list()
        .into_iter()
        .map(ForwardRunItem::from)
        .collect();
    list.sort_by_key(|item| item.id.0);
    Ok(list)
}

/// The forwards a connection's files give, checked, with the files read again first: what
/// "Start forwards" starts. Refused, with why, when the connection does not resolve.
#[command]
pub async fn connection_forwards(key: ConnectionKeyItem) -> CmdResult<Vec<ForwardItem>> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let config = crate::sessions::load_config(&personal);
    let key: spelaionssh_core::ConnectionKey = key.into();
    let resolved = config
        .resolve(&key)
        .map_err(|error| crate::reasons::resolve(error).into_error(crate::reasons::not_opened))?;
    Ok(resolved.forwards.iter().map(ForwardItem::from).collect())
}

/// "Start forwards": every forward of a connection's files, on its server's connection,
/// connecting as a session would (its questions in this window) when there is none. Returns
/// them at once, `Opening`; each goes `Listening` or `Failed`.
#[command]
pub async fn forwards_start(
    key: ConnectionKeyItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<ForwardIdItem>> {
    let sessions = sessions(&state)?;
    let core = sessions.reloaded_core()?;
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let key: spelaionssh_core::ConnectionKey = key.into();
    let resolved = crate::sessions::load_config(&personal)
        .resolve(&key)
        .map_err(|error| crate::reasons::resolve(error).into_error(crate::reasons::not_opened))?;
    let mut started = Vec::new();
    for forward in resolved.forwards.iter().filter_map(forward_of) {
        let interaction =
            crate::prompts::interaction(&sessions.prompts, &window, key.id.to_string());
        let id = core
            .open_forward(&key, forward, interaction)
            .await
            .map_err(|error| {
                crate::reasons::open_forward(error).into_error(crate::reasons::not_opened)
            })?;
        started.push(ForwardIdItem(id.0));
    }
    Ok(started)
}

/// Stops a forward: its listener closes and its connections end.
#[command]
pub async fn forward_stop(id: ForwardIdItem, state: State<'_, Option<Sessions>>) -> CmdResult<()> {
    sessions(&state)?.core().forwards().stop(ForwardId(id.0));
    Ok(())
}

/// Forgets the stopped and failed forwards, in every window. Returns how many.
#[command]
pub async fn forwards_clear_finished(
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<u32> {
    let cleared = sessions(&state)?.core().forwards().clear_finished();
    let _ = ForwardsCleared.emit(&app);
    Ok(u32::try_from(cleared).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use spelaionssh_config::ForwardKind;

    fn entry(kind: ForwardKind, to: Option<(&str, u16)>) -> ForwardEntry {
        ForwardEntry {
            kind,
            port: 8080,
            to_host: to.map(|(host, _)| host.to_owned()),
            to_port: to.map(|(_, port)| port),
            with_session: None,
        }
    }

    #[test]
    fn a_checked_entry_becomes_the_core_s_forward_and_back() {
        let local = forward_of(&entry(ForwardKind::Local, Some(("db", 5432)))).unwrap();
        assert_eq!(
            local,
            Forward::Local {
                port: 8080,
                to_host: "db".into(),
                to_port: 5432
            }
        );
        assert!(matches!(
            item(&local),
            RunningForwardItem::Server {
                forward: ForwardItem {
                    kind: ForwardKindItem::Local,
                    ..
                }
            }
        ));
        assert!(matches!(
            forward_of(&entry(ForwardKind::Remote, Some(("web", 80)))),
            Some(Forward::Remote { port: 8080, .. })
        ));
        assert_eq!(
            forward_of(&entry(ForwardKind::Dynamic, None)),
            Some(Forward::Dynamic { port: 8080 })
        );
        assert_eq!(forward_of(&entry(ForwardKind::Local, None)), None);
    }

    #[test]
    fn a_cluster_s_forward_reaches_the_page_with_its_context_and_target() {
        let forward = Forward::Kubernetes {
            port: 0,
            context: "prod".into(),
            namespace: "web".into(),
            target: KubeTarget::Service("api".into()),
            to_port: 80,
        };
        assert_eq!(
            serde_json::to_value(item(&forward)).unwrap(),
            serde_json::json!({
                "via": "kubernetes",
                "port": 0,
                "namespace": "web",
                "target": {"kind": "service", "name": "api"},
                "toPort": 80
            })
        );
        assert_eq!(
            serde_json::to_value(ForwardOwnerItem::from(&ForwardOwner::Cluster {
                context: "prod".into()
            }))
            .unwrap(),
            serde_json::json!({"kind": "cluster", "context": "prod"})
        );
    }

    #[test]
    fn every_state_reaches_the_page_as_the_core_has_it() {
        assert_eq!(
            serde_json::to_value(ForwardStateItem::from(ForwardState::Failed {
                message: "port 8080 is in use".into()
            }))
            .unwrap(),
            serde_json::json!({"kind": "failed", "message": "port 8080 is in use"})
        );
        // What a program wrote is for the page alone.
        let failed = ForwardStateItem::from(ForwardState::Failed {
            message: Said::by_a_program("7391"),
        });
        assert_eq!(
            serde_json::to_value(&failed).unwrap(),
            serde_json::json!({"kind": "failed", "message": "7391"})
        );
        assert!(!format!("{failed:?}").contains("7391"), "{failed:?}");
        assert_eq!(
            serde_json::to_value(ForwardStateItem::from(ForwardState::Listening {
                port: 1080
            }))
            .unwrap(),
            serde_json::json!({"kind": "listening", "port": 1080})
        );
    }
}
