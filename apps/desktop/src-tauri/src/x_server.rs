//! The person's own X server (SSH-133): the settings page's state, Start and Stop, and the
//! app's part of when it runs. The core starts, checks and stops it (`spelaionssh_core::
//! x_server`); this only hands it the settings, starts it with the app when they say so, and
//! stops what the app started when the app closes.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::x_server::{XServerState, XServerStatus};
use spelaionssh_desktop_macros::command;
use tauri::Manager;

use crate::error::{CmdResult, CommandError};
use crate::sessions::Sessions;

/// What the person's X server is doing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum XServerStateItem {
    /// No program is set, and nothing answers at the display.
    NotSet,
    /// Nothing answers at the display.
    Off,
    /// The X server the app started answers.
    Started,
    /// An X server the app did not start answers: the app leaves it alone.
    AlreadyRunning,
}

impl From<XServerState> for XServerStateItem {
    fn from(state: XServerState) -> Self {
        match state {
            XServerState::NotSet => Self::NotSet,
            XServerState::Off => Self::Off,
            XServerState::Started => Self::Started,
            XServerState::AlreadyRunning => Self::AlreadyRunning,
        }
    }
}

/// The X server's state, at which display (`null`: none to try).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct XServerStatusItem {
    pub display: Option<String>,
    pub state: XServerStateItem,
}

impl From<XServerStatus> for XServerStatusItem {
    fn from(status: XServerStatus) -> Self {
        Self {
            display: status.display,
            state: status.state.into(),
        }
    }
}

/// Hands the core the settings' X server and display.
pub(crate) async fn apply(sessions: &Sessions, settings: &spelaionssh_config::Settings) {
    sessions
        .core()
        .x_server()
        .set(
            settings.x_server.clone(),
            settings.connection.x11_display.clone(),
        )
        .await;
}

/// At start: the settings' X server, started now when they say "with the app".
pub(crate) fn at_start(app: &tauri::App) {
    let Some(sessions) = app.state::<Option<Sessions>>().as_ref().map(Sessions::core) else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        let settings = crate::settings::current();
        let x_server = sessions.x_server();
        x_server
            .set(settings.x_server, settings.connection.x11_display)
            .await;
        // A failure is what the settings page and the first X11 session say: nothing to
        // interrupt the start with.
        let _ = x_server.start_with_app().await;
    });
}

/// When the app closes: the X server it started is stopped; one it did not start is left.
pub(crate) fn at_exit<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(core) = app.state::<Option<Sessions>>().as_ref().map(Sessions::core) {
        tauri::async_runtime::block_on(core.x_server().stop());
    }
}

fn core(state: &tauri::State<'_, Option<Sessions>>) -> CmdResult<spelaionssh_core::Core> {
    state
        .as_ref()
        .map(Sessions::core)
        .ok_or(CommandError::NoPersonalFolder)
}

/// Whether an X server answers at the display, and whether the app started it.
#[command]
pub async fn x_server_status(
    state: tauri::State<'_, Option<Sessions>>,
) -> CmdResult<XServerStatusItem> {
    Ok(core(&state)?.x_server().status().await.into())
}

/// Starts the settings' X server unless one answers, and waits until it does, for a limited
/// time. Refused with why: no program, a program not on this machine, no answer in time.
#[command]
pub async fn start_x_server(
    state: tauri::State<'_, Option<Sessions>>,
) -> CmdResult<XServerStatusItem> {
    core(&state)?
        .x_server()
        .start()
        .await
        .map(Into::into)
        .map_err(|detail| CommandError::XServerNotStarted { detail })
}

/// Stops the X server the app started; one it did not start is left alone.
#[command]
pub async fn stop_x_server(
    state: tauri::State<'_, Option<Sessions>>,
) -> CmdResult<XServerStatusItem> {
    let core = core(&state)?;
    core.x_server().stop().await;
    Ok(core.x_server().status().await.into())
}
