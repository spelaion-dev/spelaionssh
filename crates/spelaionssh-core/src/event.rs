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
    /// The session's log could not be written (`message` names the file and why). The session
    /// goes on; nothing more of this life is written.
    SessionLogFailed { session: SessionId, message: String },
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
    /// The key exchange each hop of the session's route agreed, and whether it is post-quantum
    /// (AUTH-10). Announced once for a session over SSH, as soon as its connection is up
    /// (before the session is `Connected`); never for Telnet or a local shell.
    KeyExchanges {
        session: SessionId,
        exchanges: Vec<crate::HopKeyExchange>,
    },
    /// The post-quantum host keys the servers of the session's route proved and that nothing
    /// pins yet (ADR-029), every one that stands now: none once each is added, or once the
    /// session's connection ends. Never for an agent's connection.
    HostKeyOffers {
        session: SessionId,
        offers: Vec<crate::HostKeyOffer>,
    },
    /// What the session's options did that the person should know (SSH-71, TERM-7): announced
    /// once, before the session is `Connected`, and never for a session that has nothing to say.
    SessionNotices {
        session: SessionId,
        notices: Vec<SessionNotice>,
    },
    /// What the session's status line shows of its server's CPU, memory and disk (ADR-041):
    /// numbers alone, for the windows and nobody else. `None`: the person did not turn it on for
    /// the server, or the session is not connected.
    ServerFigures {
        session: SessionId,
        figures: Option<crate::ServerFigures>,
    },
    /// The session is closed and gone; its id is never used again.
    SessionRemoved { session: SessionId },
    /// An input group, after its members changed or one of them connected or stopped being
    /// connected (ADR-009). No members: the group is gone. `members` in the order they joined;
    /// `not_connected` those the group skips now, which do not get later what was typed
    /// meanwhile.
    GroupChanged {
        group: GroupId,
        members: Vec<SessionId>,
        not_connected: Vec<SessionId>,
    },
}

/// Something a session's options did, for the window to say (SSH-71).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "notice", rename_all = "snake_case")]
pub enum SessionNotice {
    /// The person's agent is forwarded to the server: while the connection is up, the server,
    /// and anyone with root on it, can ask the agent to sign with its keys (never read them).
    AgentForwarded,
    /// The server refused to forward the agent: the session goes on without it.
    AgentForwardingRefused,
    /// The server did not set these environment variables (an OpenSSH server sets only the
    /// names its `AcceptEnv` lists): the session goes on without them.
    EnvRefused { names: Vec<String> },
    /// X11 is forwarded to `display` (SSH-72): while the connection is up, a program on the
    /// server can show windows on it, watch it and type into it.
    X11Forwarded { display: String },
    /// The server refused X11 forwarding: the session goes on without it.
    X11Refused,
    /// X11 is not forwarded because no X server answers here (`display`, `None` when none is
    /// set), and why: the session goes on without it.
    X11Unavailable {
        display: Option<String>,
        why: String,
    },
    /// The shell did not start in the server's `[session] start_directory` (TERM-10, SSH-120),
    /// written as the file writes it, and why: it started in the home directory.
    StartDirectoryNotUsed {
        directory: String,
        problem: StartDirectoryProblem,
    },
}

/// Why a session's shell did not start in its start directory (SSH-120).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StartDirectoryProblem {
    /// `cd` could not enter it (it does not exist, is not a directory, or the account may not
    /// enter it), with the first line of what the server said.
    Missing { detail: String },
    /// The account's login shell does not read a quoted path as a POSIX shell does (ADR-022):
    /// nothing with the directory in it was sent.
    ShellNotPosix,
    /// The server did not answer the questions asked before the shell (no channel for them, or
    /// no answer in time).
    NoAnswer,
    /// The directory cannot be written as a command's word (it holds a NUL).
    Unwritable,
}
