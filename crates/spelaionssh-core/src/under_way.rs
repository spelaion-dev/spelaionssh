//! What the app has under way, which ends with it: an update that is to be installed names it to
//! the person first, and nothing more starts meanwhile (SSH-423, SSH-424). Each part of the core
//! keeps its own and holds it back under its own lock; [`crate::Core::hold_new_work`] asks them
//! all.

use crate::edits::EditId;
use crate::forwards::ForwardId;
use crate::runner::RunId;
use crate::session::LifeId;
use crate::transfers::TransferId;

/// One start of something that can be started again: tried again it is another, as a session
/// connected again is another life. Never used again among those of its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StartId(pub u64);

/// One thing under way. Named rather than counted: one that ended and another that started are
/// not the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Work {
    /// A session connecting or connected, by the life it is in.
    Session(LifeId),
    /// A transfer queued, running or paused: the queue goes with the app.
    Transfer(TransferId, StartId),
    /// A forward opening or listening. One that started with a session is there too: it goes on
    /// while the session's tab is open, connected or not.
    Forward(ForwardId),
    /// A run of the command runner that has not ended.
    Run(RunId, StartId),
    /// A file open in the person's editor: what is saved afterwards is not uploaded.
    Edit(EditId),
}

/// Refused: an update of the app is being installed, which would cut it with nobody asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("an update of the app is being installed")]
pub struct UpdateInstalling;
