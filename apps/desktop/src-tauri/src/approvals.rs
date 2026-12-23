//! The person's approval of an agent's calls in the app (ADR-034, SSH-217): the app opens the
//! core's local endpoint at start, shows every window the calls waiting on it, and gives the
//! core the person's answer to one. Every rule is the core's (`spelaionssh_core::approval`):
//! who may ask, what is shown, one question per server or cluster entry, how long it waits, what
//! is audited. These commands only translate, and tell every window when the questions changed;
//! with no window in front, one notification for each question says who asks and where (ADR-039).

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::personal_folder;
use spelaionssh_core::approval::{
    ApprovalAnswer, ApprovalCall, ApprovalEndpoint, ApprovalId, ApprovalNotice, ApprovalNotices,
    ApprovalRequest, ApprovalTarget, EndpointError,
};
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::agents::AgentRulesChanged;
use crate::connections::ConnectionKeyItem;
use crate::error::{CmdResult, CommandError};
use crate::notifications::{Asks, Notice, raise};
use crate::sessions::Sessions;

/// The app's hold on the endpoint; none without a personal folder, or when it did not open
/// (another SpelaionSSH of the same personal folder holds it, and that one asks the person).
pub struct ApprovalsState {
    endpoint: Mutex<Option<ApprovalEndpoint>>,
    status: ApprovalEndpointItem,
}

/// Whether this app answers agents' calls waiting for approval, as the agents page says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ApprovalEndpointItem {
    /// It answers them.
    Open,
    /// Another program holds the endpoint's name (another SpelaionSSH of the same personal
    /// folder, or someone else), so this app does not answer there.
    Taken { address: String },
    /// It could not be opened: what the system said.
    Failed { detail: String },
    /// There is no personal folder to keep the key in.
    NoPersonalFolder,
}

impl ApprovalsState {
    /// Opens the endpoint inside the app's runtime, which keeps its tasks; the notices go to
    /// `forward`.
    pub(crate) fn start(app: &AppHandle) -> Self {
        let Some(personal) = personal_folder() else {
            return Self {
                endpoint: Mutex::new(None),
                status: ApprovalEndpointItem::NoPersonalFolder,
            };
        };
        let opened =
            tauri::async_runtime::block_on(async move { ApprovalEndpoint::open(&personal) });
        let (endpoint, status) = match opened {
            Ok((endpoint, notices)) => {
                forward(app.clone(), notices);
                (Some(endpoint), ApprovalEndpointItem::Open)
            }
            Err(error) => {
                eprintln!("agents' calls cannot be approved in this app: {error}");
                (None, status_of(&error))
            }
        };
        Self {
            endpoint: Mutex::new(endpoint),
            status,
        }
    }

    /// Closes the endpoint when the app ends: a call waiting is answered with nothing, and the
    /// key leaves the personal folder.
    pub(crate) fn close(&self) {
        if let Ok(mut endpoint) = self.endpoint.lock() {
            endpoint.take();
        }
    }
}

/// The calls waiting for the person's answer changed (one was asked, answered, withdrawn or
/// ended): every window reads them again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ApprovalsChanged;

/// An agent's call waiting for the person's answer, as the core shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequestItem {
    pub id: String,
    pub target: ApprovalTargetItem,
    /// The agent's client, as it named itself: its own word, not proof of who it is.
    pub client: String,
    pub call: ApprovalCallItem,
    /// How long the person has left to answer, in milliseconds from now.
    pub left_ms: u32,
}

/// Where it would run. The names of a container and of a pod are the agent's own words.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ApprovalTargetItem {
    Server {
        connection: ConnectionKeyItem,
        /// The server's name, as the tree shows it.
        name: String,
    },
    Container {
        connection: ConnectionKeyItem,
        name: String,
        /// The engine the agent named, `docker` or `podman`; `null` when it named none.
        engine: Option<String>,
        container: String,
    },
    Pod {
        /// The cluster entry's team folder; `null` for a personal one.
        folder: Option<String>,
        /// The cluster entry's name.
        name: String,
        pod: String,
        container: Option<String>,
    },
}

impl From<ApprovalTarget> for ApprovalTargetItem {
    fn from(target: ApprovalTarget) -> Self {
        match target {
            ApprovalTarget::Server { connection, name } => Self::Server {
                connection: ConnectionKeyItem::from(&connection),
                name,
            },
            ApprovalTarget::Container {
                connection,
                name,
                engine,
                container,
            } => Self::Container {
                connection: ConnectionKeyItem::from(&connection),
                name,
                engine: engine.map(|engine| engine.program().to_owned()),
                container,
            },
            ApprovalTarget::Pod {
                cluster,
                name,
                pod,
                container,
            } => Self::Pod {
                folder: cluster
                    .folder
                    .map(|folder| folder.as_path().display().to_string()),
                name,
                pod,
                container,
            },
        }
    }
}

/// Exactly what would run or be sent.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ApprovalCallItem {
    /// `run_command`: the command line as the agent sent it.
    RunCommand { command: String },
    /// `write_file`: the path and the size of the content.
    WriteFile { path: String, bytes: f64 },
    /// `send_input`: the text and the keys, and the shell's screen as the agent last read it,
    /// which is the server's output.
    SendInput {
        shell: String,
        text: String,
        keys: Vec<String>,
        screen: Vec<String>,
    },
}

impl From<ApprovalRequest> for ApprovalRequestItem {
    fn from(request: ApprovalRequest) -> Self {
        Self {
            id: request.id.to_string(),
            left_ms: u32::try_from(request.time_left().as_millis()).unwrap_or(u32::MAX),
            target: request.target.into(),
            client: request.client,
            call: request.call.into(),
        }
    }
}

impl From<ApprovalCall> for ApprovalCallItem {
    fn from(call: ApprovalCall) -> Self {
        match call {
            ApprovalCall::RunCommand { command } => Self::RunCommand { command },
            ApprovalCall::WriteFile { path, bytes } => Self::WriteFile {
                path,
                // A size fits an f64 exactly up to 2^53 bytes, far beyond what an agent writes.
                bytes: bytes as f64,
            },
            ApprovalCall::SendInput {
                shell,
                text,
                keys,
                screen,
            } => Self::SendInput {
                shell,
                text,
                keys,
                screen,
            },
        }
    }
}

/// The person's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalAnswerItem {
    Approve,
    Refuse,
}

impl From<ApprovalAnswerItem> for ApprovalAnswer {
    fn from(answer: ApprovalAnswerItem) -> Self {
        match answer {
            ApprovalAnswerItem::Approve => Self::Approve,
            ApprovalAnswerItem::Refuse => Self::Refuse,
        }
    }
}

fn status_of(error: &EndpointError) -> ApprovalEndpointItem {
    match error {
        EndpointError::Taken { address } => ApprovalEndpointItem::Taken {
            address: address.clone(),
        },
        // The core's sentence names what failed (the pipe, the key's file) and what the system
        // said, never a secret.
        EndpointError::Io { .. } | EndpointError::Key { .. } => ApprovalEndpointItem::Failed {
            detail: error.to_string(),
        },
    }
}

/// Whether this app answers agents' calls waiting for approval (ADR-034).
#[command]
pub fn approval_endpoint(approvals: State<'_, ApprovalsState>) -> ApprovalEndpointItem {
    approvals.status.clone()
}

/// The calls waiting for the person's answer, oldest first; none when the endpoint is not open.
#[command]
pub fn waiting_approvals(approvals: State<'_, ApprovalsState>) -> Vec<ApprovalRequestItem> {
    let Ok(endpoint) = approvals.endpoint.lock() else {
        return Vec::new();
    };
    endpoint
        .as_ref()
        .map(|endpoint| endpoint.waiting().into_iter().map(Into::into).collect())
        .unwrap_or_default()
}

/// Gives the core the person's answer to the call `id`. `false` when it no longer waits (the
/// agent withdrew it, its time ran out): the answer went nowhere and nothing ran.
#[command]
pub fn answer_approval(
    id: String,
    answer: ApprovalAnswerItem,
    app: AppHandle,
    approvals: State<'_, ApprovalsState>,
) -> bool {
    let answered = ApprovalId::parse(&id).is_some_and(|id| {
        approvals.endpoint.lock().is_ok_and(|endpoint| {
            endpoint
                .as_ref()
                .is_some_and(|endpoint| endpoint.answer(&id, answer.into()).is_ok())
        })
    });
    let _ = ApprovalsChanged.emit(&app);
    answered
}

/// Refuses the call `id` and makes every agent read-only (ADR-039), the card's third button. The
/// core refuses first, so when the file is not written the call stays refused and the error
/// says why every agent is not read-only.
#[command]
pub async fn refuse_and_make_agents_read_only(
    id: String,
    app: AppHandle,
    approvals: State<'_, ApprovalsState>,
    sessions: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let sessions = sessions.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let core = sessions.core();
    let set = match (ApprovalId::parse(&id), approvals.endpoint.lock()) {
        (Some(id), Ok(endpoint)) => endpoint
            .as_ref()
            .map(|endpoint| core.refuse_and_make_read_only(endpoint, &id)),
        (None, _) | (_, Err(_)) => None,
    };
    // No question was open here: every agent is made read-only all the same.
    let set = set.unwrap_or_else(|| core.make_agents_read_only());
    let _ = ApprovalsChanged.emit(&app);
    sessions.reloaded_core()?;
    let _ = AgentRulesChanged.emit(&app);
    set.map_err(|error| crate::reasons::not_saved(crate::reasons::agents_write(error)))
}

/// Tells every window when a question comes or goes, and draws the person's eye to the app
/// when one comes, without taking the focus from what they are typing in: no window is raised.
fn forward(app: AppHandle, mut notices: ApprovalNotices) {
    tauri::async_runtime::spawn(async move {
        while let Some(notice) = notices.recv().await {
            match notice {
                // A test's windows never reach the person's taskbar (SSH-326): the question still
                // goes to every page below, as ever.
                ApprovalNotice::Asked(_) if crate::windows::offscreen() => {}
                ApprovalNotice::Asked(request) => {
                    let mut in_front = false;
                    for window in app.webview_windows().values() {
                        if window.is_focused().unwrap_or(false) {
                            in_front = true;
                        } else {
                            let _ = window.request_user_attention(Some(
                                tauri::UserAttentionType::Informational,
                            ));
                        }
                    }
                    if !in_front {
                        notify(
                            &app,
                            waiting(&request.client, &request.target, &request.call),
                        );
                    }
                }
                ApprovalNotice::Ended { .. } => {}
            }
            let _ = ApprovalsChanged.emit(&app);
        }
    });
}

/// The notification that a call waits. It takes from the call its kind alone, and of a container
/// or a pod the server or the cluster entry it is on.
fn waiting(client: &str, target: &ApprovalTarget, call: &ApprovalCall) -> Notice {
    Notice::Approval {
        client: client.to_owned(),
        server: target.name().to_owned(),
        asks: match call {
            ApprovalCall::RunCommand { .. } => Asks::RunCommand,
            ApprovalCall::WriteFile { .. } => Asks::WriteFile,
            ApprovalCall::SendInput { .. } => Asks::SendInput,
        },
    }
}

/// Raises `notice` when the person's file, as it is now, asks for it (`approval_notice`, on unless
/// they turned it off). The file is read away from here, so the question's card never waits.
fn notify(app: &AppHandle, notice: Notice) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let wanted = app
            .try_state::<Option<Sessions>>()
            .and_then(|sessions| sessions.as_ref()?.reloaded_core().ok())
            .is_some_and(|core| core.agent_servers().rules.approval_notice);
        if wanted {
            raise(&app, notice);
        }
    });
}

#[cfg(test)]
mod tests {
    use spelaionssh_config::{ClusterKey, ConnectionId, ConnectionKey};

    use super::*;

    /// ADR-039: notifications are seen on locked and shared screens, so nothing the agent put in
    /// the call may reach one: not the command, the path or the input, nor the container or the
    /// pod it named.
    #[test]
    fn the_notification_holds_nothing_of_the_call() {
        const MARK: &str = "marker-of-the-call";
        let mark = || MARK.to_owned();
        let calls = [
            (
                ApprovalCall::RunCommand { command: mark() },
                Asks::RunCommand,
            ),
            (
                ApprovalCall::WriteFile {
                    path: mark(),
                    bytes: 7,
                },
                Asks::WriteFile,
            ),
            (
                ApprovalCall::SendInput {
                    shell: mark(),
                    text: mark(),
                    keys: vec![mark()],
                    screen: vec![mark()],
                },
                Asks::SendInput,
            ),
        ];
        let connection = ConnectionKey::personal(ConnectionId::new(MARK));
        let targets = [
            ApprovalTarget::Server {
                connection: connection.clone(),
                name: "web".into(),
            },
            ApprovalTarget::Container {
                connection,
                name: "web".into(),
                engine: None,
                container: mark(),
            },
            ApprovalTarget::Pod {
                cluster: ClusterKey::personal(MARK),
                name: "web".into(),
                pod: mark(),
                container: Some(mark()),
            },
        ];
        for (call, asks) in &calls {
            for target in &targets {
                let notice = waiting("agent", target, call);
                assert!(!format!("{notice:?}").contains(MARK), "{notice:?}");
                assert_eq!(
                    notice,
                    Notice::Approval {
                        client: "agent".into(),
                        server: "web".into(),
                        asks: *asks,
                    }
                );
            }
        }
    }

    #[test]
    fn the_page_gets_exactly_what_would_run_or_be_sent() {
        let call = ApprovalCall::SendInput {
            shell: "s1".into(),
            text: "rm -rf build\n".into(),
            keys: vec!["Enter".into()],
            screen: vec!["$ ".into()],
        };
        assert_eq!(
            ApprovalCallItem::from(call),
            ApprovalCallItem::SendInput {
                shell: "s1".into(),
                text: "rm -rf build\n".into(),
                keys: vec!["Enter".into()],
                screen: vec!["$ ".into()],
            }
        );
        assert_eq!(
            ApprovalCallItem::from(ApprovalCall::WriteFile {
                path: "/etc/motd".into(),
                bytes: 12,
            }),
            ApprovalCallItem::WriteFile {
                path: "/etc/motd".into(),
                bytes: 12.0,
            }
        );
        assert_eq!(
            ApprovalAnswer::from(ApprovalAnswerItem::Refuse),
            ApprovalAnswer::Refuse
        );
    }
}
