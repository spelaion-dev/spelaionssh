//! What the core announces to whoever subscribed: every window of the app, the MCP server.

use serde::{Deserialize, Serialize};
use spelaionssh_config::ConnectionKey;

use crate::connection_log::LogLine;
use crate::session::{GroupId, SessionId, SessionKind, SessionState};

/// Something changed in the core. Events of one session arrive in order; an adapter that
/// subscribes late asks for the current sessions first and then follows these.
///
/// A session's output is not an event: it goes to its views (`view`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum CoreEvent {
    /// A session exists. `connection` is `None` for one opened without a saved connection
    /// (quick connect).
    SessionOpened {
        session: SessionId,
        kind: SessionKind,
        connection: Option<ConnectionKey>,
        name: String,
        state: SessionState,
    },
    SessionChanged {
        session: SessionId,
        state: SessionState,
    },
    /// A password the person asked to remember was not saved in the system keychain
    /// (`message` says why, never the password). The session goes on.
    SecretNotSaved { session: SessionId, message: String },
    /// One more line of the session's connection log (TERM-12): what a hop did, what the core
    /// did with the connection, or why the session stopped. Never a secret.
    SessionLog { session: SessionId, line: LogLine },
    /// The session's channel is on connection `number` of its route: 1 for the first, 2 for
    /// a second one opened after asking the person (ADR-021).
    SessionOnConnection { session: SessionId, number: u32 },
    /// The session is connected with a legacy algorithm, which only its server's
    /// `legacy_algorithms` switch offers (ADR-019): `algorithms` names them. Announced once,
    /// as soon as the connection is up (before the session is `Connected`), and never for a
    /// session that uses none.
    LegacyAlgorithms {
        session: SessionId,
        algorithms: Vec<String>,
    },
    /// The session is closed and gone; its id is never used again.
    SessionRemoved { session: SessionId },
    /// An input group's members, after any change. No members: the group is gone.
    GroupChanged {
        group: GroupId,
        members: Vec<SessionId>,
    },
}
