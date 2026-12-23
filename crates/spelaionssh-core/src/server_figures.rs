//! A server's CPU, memory and disk in use, for its sessions' status line (ADR-041, TERM-13).
//!
//! They are read over one SFTP channel of the sessions' own connection, with no command run on
//! the server, and only when the person turned them on for it. One reader per connection
//! ([`reader`]), shared by the sessions on it ([`panes`]), reads while one of them is visible. It
//! never opens a connection, never keeps one open and asks the person nothing: the route lends it
//! a channel on a connection that is up, and takes it back as soon as anything else needs the
//! session (`routes.rs`).
//!
//! Nothing of this is stored or written to a log, and no agent gets it. Of what the server
//! answers only numbers are taken ([`parse`]).

use std::time::SystemTime;

use serde::{Deserialize, Serialize};

pub(crate) mod loan;
pub(crate) mod panes;
mod parse;
mod reader;
mod sftp;

/// What a session shows of its server's load. One reader's lifecycle: only
/// [`reader::run`] moves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ServerFigures {
    /// On, and no figure yet: the first reading is under way, or waits for a pane to be visible.
    Starting,
    /// The last figures, read every few seconds while a pane is visible.
    Reading { figures: Figures },
    /// Nothing was typed or printed for a while: the last figures, and when they were read. It
    /// goes on with the next key or output.
    Paused { figures: Figures, at: SystemTime },
    /// The server cannot say.
    NotAvailable { why: NoFigures },
}

/// The figures of one reading, each `None` when the server did not give it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Figures {
    /// The share of the CPU in use since the reading before, 0 to 100.
    pub cpu_percent: Option<u8>,
    pub memory: Option<MemoryFigures>,
    /// The share of `/` in use, 0 to 100, as `df` says it.
    pub disk_percent: Option<u8>,
}

/// The memory in use, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryFigures {
    pub used: u64,
    pub total: u64,
}

/// Why a server gives no figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoFigures {
    /// It has no SFTP, or its file says to use SCP.
    NoSftp,
    /// Neither `/proc/stat` nor `/proc/meminfo` can be read as a Linux server's.
    NoProc,
    /// It has no session free on this connection, or the one the figures had was needed.
    NoFreeSession,
    /// It did not answer in time, or closed the channel.
    NoAnswer,
}
