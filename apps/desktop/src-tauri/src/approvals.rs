//! The person's approval of an agent's calls in the app (ADR-034, SSH-217): the app opens the
//! core's local endpoint at start, shows every window the calls waiting on it, and gives the
//! core the person's answer to one. Every rule is the core's (`spelaionssh_core::approval`):
//! who may ask, what is shown, one question per server, how long it waits, what is audited.
//! These commands only translate, and tell every window when the questions changed.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::personal_folder;
use spelaionssh_core::approval::{
    ApprovalAnswer, ApprovalCall, ApprovalEndpoint, ApprovalId, ApprovalNotice, ApprovalNotices,
    ApprovalRequest, EndpointError,
};
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::connections::ConnectionKeyItem;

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
    /// The server it would run on.
    pub connection: ConnectionKeyItem,
    /// The server's name, as the tree shows it.
    pub server_name: String,
    /// The agent's client, as it named itself: its own word, not proof of who it is.
    pub client: String,
    pub call: ApprovalCallItem,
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
            connection: ConnectionKeyItem::from(&request.connection),
            server_name: request.server_name,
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

/// Tells every window when a question comes or goes, and draws the person's eye to the app
/// when one comes, without taking the focus from what they are typing in.
fn forward(app: AppHandle, mut notices: ApprovalNotices) {
    tauri::async_runtime::spawn(async move {
        while let Some(notice) = notices.recv().await {
            match notice {
                // A test's windows never reach the person's taskbar (SSH-326): the question still
                // goes to every page below, as ever.
                ApprovalNotice::Asked(_) if crate::windows::offscreen() => {}
                ApprovalNotice::Asked(_) => {
                    for window in app.webview_windows().values() {
                        if !window.is_focused().unwrap_or(false) {
                            let _ = window.request_user_attention(Some(
                                tauri::UserAttentionType::Informational,
                            ));
                        }
                    }
                }
                ApprovalNotice::Ended { .. } => {}
            }
            let _ = ApprovalsChanged.emit(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
