//! What the app has under way, which ends with it: an update that is to be installed names it to
//! the person first, and nothing more starts meanwhile (SSH-423, SSH-424). Each part of the core
//! keeps its own and holds it back under its own lock; [`crate::Core::hold_new_work`] asks them
//! all.

use std::sync::{Arc, Mutex, MutexGuard};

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
    /// while the session's tab is open, connected or not, and is told with the life it started
    /// with.
    Forward(ForwardId, Option<LifeId>),
    /// A run of the command runner that has not ended.
    Run(RunId, StartId),
    /// A file open in the person's editor: what is saved afterwards is not uploaded.
    Edit(EditId),
    /// A short change to a server, or to a container of this computer's.
    Change(Change, StartId),
    /// The person's X server, when the app started it: what is shown in it goes with it. Told
    /// with the life of the session it was started for, if it was for one.
    XServer(StartId, Option<LifeId>),
}

impl Work {
    /// The life of the session it came with. Whoever was told of that session was told of this:
    /// it is what connecting it does.
    pub fn came_with(&self) -> Option<LifeId> {
        match self {
            Self::Forward(_, life) | Self::XServer(_, life) => *life,
            Self::Session(_)
            | Self::Transfer(..)
            | Self::Run(..)
            | Self::Edit(_)
            | Self::Change(..) => None,
        }
    }
}

/// A change that is asked for and ends by itself, soon as a rule: cut half way, it may be half
/// done with nobody told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Change {
    /// A public key being installed in an account.
    PublicKey,
    /// Lines being added to an account's startup file.
    StartupFile,
    /// A container being started, stopped or restarted.
    Container,
    /// A folder being deleted, with all that is in it.
    Deletion,
}

/// Refused: an update of the app is being installed, which would cut it with nobody asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("an update of the app is being installed")]
pub struct UpdateInstalling;

#[derive(Default)]
struct Inner {
    last: u64,
    going: Vec<Work>,
    /// None more starts, but what a session brings with it ([`Starts::hold`]).
    held: bool,
}

/// What is under way with no registry of its own: the short changes, and the X server the app
/// started. Cloning it shares it.
#[derive(Clone, Default)]
pub(crate) struct Starts {
    inner: Arc<Mutex<Inner>>,
}

impl Starts {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// `what` starts, and is under way until what this gives is dropped. Refused while an update
    /// of the app is installed, unless it came with a session, which was live before.
    pub(crate) fn start(
        &self,
        what: impl FnOnce(StartId) -> Work,
    ) -> Result<Going, UpdateInstalling> {
        let mut inner = self.lock();
        inner.last += 1;
        let work = what(StartId(inner.last));
        if inner.held && work.came_with().is_none() {
            return Err(UpdateInstalling);
        }
        inner.going.push(work);
        Ok(Going {
            starts: self.clone(),
            work,
        })
    }

    /// What is under way of it, oldest first.
    pub(crate) fn going(&self) -> Vec<Work> {
        self.lock().going.clone()
    }

    /// From now until `held` is `false` again, none starts. What is under way goes on.
    pub(crate) fn hold(&self, held: bool) {
        self.lock().held = held;
    }
}

/// One thing under way ([`Starts::start`]), until it is dropped: ended, failed or given up.
pub(crate) struct Going {
    starts: Starts,
    work: Work,
}

impl Drop for Going {
    fn drop(&mut self) {
        let mut inner = self.starts.lock();
        inner.going.retain(|work| *work != self.work);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_under_way_until_it_ends_and_none_starts_while_held() {
        let starts = Starts::default();
        let change = |starts: &Starts| starts.start(|id| Work::Change(Change::Deletion, id));
        let first = change(&starts).unwrap();
        let told = starts.going();
        assert!(matches!(told[..], [Work::Change(Change::Deletion, _)]));

        starts.hold(true);
        assert_eq!(change(&starts).err(), Some(UpdateInstalling));
        assert_eq!(starts.going(), told);
        drop(first);
        assert!(starts.going().is_empty());

        // The same again is another.
        starts.hold(false);
        let _second = change(&starts).unwrap();
        assert_ne!(starts.going(), told);
    }

    #[test]
    fn what_a_session_brings_starts_while_held() {
        let starts = Starts::default();
        starts.hold(true);
        let x_server = |life| starts.start(|id| Work::XServer(id, life));
        assert!(x_server(None).is_err());
        let _brought: Going = x_server(Some(LifeId(3))).unwrap();
        assert_eq!(starts.going()[0].came_with(), Some(LifeId(3)));
    }
}
