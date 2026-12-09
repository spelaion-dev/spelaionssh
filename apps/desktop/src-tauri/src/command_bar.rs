//! The command bar's commands (WORK-5, SSH-44): a line sent to the chosen sessions, and the
//! lines sent before. The core checks and sends; this only carries the answer to the page.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::{LineError, Sending, SessionId};
use spelaionssh_desktop_macros::command;
use tauri::State;

use crate::error::CmdResult;
use crate::sessions::{SessionIdItem, Sessions, core};

/// What became of a line, for the page to say where it was taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LineOutcome {
    /// Written to `sent`; `notConnected` were skipped and never get it later.
    Sent {
        sent: Vec<SessionIdItem>,
        not_connected: Vec<SessionIdItem>,
    },
    /// Sent to none: these chosen sessions' connections ask first (a production server), by
    /// name, in the order they were chosen. The page asks, naming them, and sends again with
    /// `agreed` once the person said yes.
    MustAsk { names: Vec<String> },
    /// Sent to none: the line has a line break or another control character.
    NotOneLine,
    /// Sent to none: a chosen session is not there any more.
    NoSession { session: SessionIdItem },
}

/// Sends `line`, then Enter, to `sessions` as the command bar (never to their input groups).
/// `agreed`: the person was asked, naming every session whose connection asks first, and said
/// yes.
#[command]
pub async fn send_line(
    sessions: Vec<SessionIdItem>,
    line: String,
    agreed: bool,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<LineOutcome> {
    let chosen: Vec<SessionId> = sessions
        .iter()
        .map(|session| SessionId(session.0))
        .collect();
    let sending = if agreed {
        Sending::PersonAgreed
    } else {
        Sending::NotAsked
    };
    let item = |sessions: Vec<SessionId>| {
        sessions
            .into_iter()
            .map(|session| SessionIdItem(session.0))
            .collect()
    };
    Ok(match core(&state)?.send_line(&chosen, &line, sending) {
        Ok(sent) => LineOutcome::Sent {
            sent: item(sent.sent),
            not_connected: item(sent.not_connected),
        },
        Err(LineError::MustAsk { names }) => LineOutcome::MustAsk { names },
        Err(LineError::NotOneLine) => LineOutcome::NotOneLine,
        Err(LineError::NoSession(session)) => LineOutcome::NoSession {
            session: SessionIdItem(session),
        },
    })
}

/// The command bar's lines, the newest last: offered again, never sent on their own.
#[command]
pub async fn command_history(state: State<'_, Option<Sessions>>) -> CmdResult<Vec<String>> {
    Ok(core(&state)?.command_history())
}
