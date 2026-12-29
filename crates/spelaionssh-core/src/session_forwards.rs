//! A server's forwards that start with its sessions (FWD-2, SSH-174): `with_session = true` in
//! one of its `[[forwards]]`. When a session of the server connects, they start on that
//! session's connection, unless they are running already; when the server's last session
//! closes, they stop. The forwards themselves are [`crate::forwards::Forwards`]'s, listed with
//! every other: this only remembers which ones a server's sessions started.
//!
//! - **Nothing reopens on its own**: a forward whose connection ended stays `Failed`. A session
//!   the person connects again starts its server's forwards again, as opening one does.
//! - **A start that ends after the sessions it was for** is stopped at once: each start has a
//!   turn, and only the server's current one keeps what it started.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use spelaionssh_config::ConnectionKey;

use crate::forwards::{ForwardId, Forwards};

/// Where a server's with-session forwards are: one lifecycle, its transitions below.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Started {
    /// A session connected and its forwards are being started, by the start of this turn.
    Starting { turn: u64 },
    /// Started: these forwards (none when the server has no such forward).
    Running(Vec<ForwardId>),
}

#[derive(Default)]
struct Inner {
    next_turn: u64,
    by_server: HashMap<ConnectionKey, Started>,
}

/// The forwards each server's sessions started, for the whole core.
#[derive(Default)]
pub(crate) struct SessionForwards {
    inner: Mutex<Inner>,
}

impl SessionForwards {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A session of `server` connected. `Some(turn)` when its forwards are to be started now,
    /// by a start of that turn; `None` when they are being started or one of them still runs.
    pub(crate) fn connected(&self, server: &ConnectionKey, forwards: &Forwards) -> Option<u64> {
        let mut inner = self.lock();
        let busy = match inner.by_server.get(server) {
            None => false,
            Some(Started::Starting { .. }) => true,
            Some(Started::Running(ids)) => ids
                .iter()
                .any(|id| forwards.state(*id).is_some_and(|state| state.is_live())),
        };
        if busy {
            return None;
        }
        inner.next_turn += 1;
        let turn = inner.next_turn;
        inner
            .by_server
            .insert(server.clone(), Started::Starting { turn });
        Some(turn)
    }

    /// The start of `turn` started `ids`. Returns the ones to stop now: all of them when the
    /// turn is no longer the server's (its sessions closed meanwhile), none otherwise.
    pub(crate) fn started(
        &self,
        server: &ConnectionKey,
        turn: u64,
        ids: Vec<ForwardId>,
    ) -> Vec<ForwardId> {
        let mut inner = self.lock();
        match inner.by_server.get(server) {
            Some(Started::Starting { turn: current }) if *current == turn => {
                inner
                    .by_server
                    .insert(server.clone(), Started::Running(ids));
                Vec::new()
            }
            Some(Started::Starting { .. } | Started::Running(_)) | None => ids,
        }
    }

    /// The server's last session closed. Returns the forwards to stop; a start still going on
    /// stops its own when it ends.
    pub(crate) fn closed(&self, server: &ConnectionKey) -> Vec<ForwardId> {
        match self.lock().by_server.remove(server) {
            Some(Started::Running(ids)) => ids,
            Some(Started::Starting { .. }) | None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forwards::{Forward, ForwardOwner, ForwardState, StartedBy};
    use crate::session::LifeId;
    use spelaionssh_config::ConnectionId;

    const LIFE: LifeId = LifeId(1);

    fn server(id: &str) -> ConnectionKey {
        ConnectionKey::personal(ConnectionId::new(id))
    }

    fn forward(forwards: &Forwards, key: &ConnectionKey) -> ForwardId {
        forwards
            .opening(
                ForwardOwner::Connection(key.clone()),
                Forward::Dynamic { port: 0 },
                StartedBy::Session(LIFE),
            )
            .unwrap()
    }

    #[test]
    fn a_second_session_does_not_start_them_again_while_one_runs() {
        let (started, forwards, web) = (SessionForwards::default(), Forwards::new(), server("web"));
        let turn = started.connected(&web, &forwards).unwrap();
        // A second session connecting while the first one's start goes on.
        assert_eq!(started.connected(&web, &forwards), None);
        let id = forward(&forwards, &web);
        assert!(started.started(&web, turn, vec![id]).is_empty());
        assert_eq!(started.connected(&web, &forwards), None);
        // Another server's are its own.
        assert!(started.connected(&server("db"), &forwards).is_some());
    }

    /// Its session may have disconnected, with its tab open: an update would cut it all the same
    /// (SSH-424). It still starts while others are held: its session was live before.
    #[test]
    fn a_session_s_own_forward_is_under_way_and_starts_while_others_are_held() {
        let (forwards, web) = (Forwards::new(), server("web"));
        forwards.hold(true);
        let id = forward(&forwards, &web);
        assert_eq!(forwards.live(), [(id, Some(LIFE))]);
        let another = forwards.opening(
            ForwardOwner::Connection(web),
            Forward::Dynamic { port: 0 },
            StartedBy::Itself,
        );
        assert_eq!(another, Err(crate::under_way::UpdateInstalling));
    }

    #[test]
    fn they_start_again_once_none_runs() {
        let (started, forwards, web) = (SessionForwards::default(), Forwards::new(), server("web"));
        let turn = started.connected(&web, &forwards).unwrap();
        let id = forward(&forwards, &web);
        started.started(&web, turn, vec![id]);
        // Its connection ended: the session, connected again, starts it again.
        forwards.set(
            id,
            ForwardState::Failed {
                message: "the connection ended".into(),
            },
        );
        assert!(started.connected(&web, &forwards).is_some());
    }

    #[test]
    fn the_last_session_closing_stops_them_and_a_late_start_stops_its_own() {
        let (started, forwards, web) = (SessionForwards::default(), Forwards::new(), server("web"));
        let turn = started.connected(&web, &forwards).unwrap();
        let id = forward(&forwards, &web);
        started.started(&web, turn, vec![id]);
        assert_eq!(started.closed(&web), vec![id]);
        assert!(started.closed(&web).is_empty());

        // Closed while starting: nothing to stop yet, and the start stops what it started.
        let late = started.connected(&web, &forwards).unwrap();
        assert!(started.closed(&web).is_empty());
        let second = forward(&forwards, &web);
        assert_eq!(started.started(&web, late, vec![second]), vec![second]);

        // Closed and opened again while the first start went on: the old turn stops its own,
        // the new one keeps its.
        let old = started.connected(&web, &forwards).unwrap();
        started.closed(&web);
        let new = started.connected(&web, &forwards).unwrap();
        let (a, b) = (forward(&forwards, &web), forward(&forwards, &web));
        assert_eq!(started.started(&web, old, vec![a]), vec![a]);
        assert!(started.started(&web, new, vec![b]).is_empty());
        assert_eq!(started.closed(&web), vec![b]);
    }
}
