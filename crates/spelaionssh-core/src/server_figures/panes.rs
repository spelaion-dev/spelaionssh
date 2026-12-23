//! Which connections have a reader, and what each is told (ADR-041): the sessions on it, which of
//! them a window shows, whether the person turned the figures on, and when something was last
//! typed or printed in a visible one.
//!
//! Its lock is taken before the core's directory's, never after: what a reader says goes to the
//! sessions while it is held, so they hear it in order. The readers are told things under it
//! too, so a reader says nothing while it borrows what it was told.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use spelaionssh_config::{ConnectionKey, FiguresTarget, FilesProtocol, ResolvedConnection};
use tokio::sync::watch;
use tokio::time::Instant;

use super::ServerFigures;
use super::reader::{self, Told};
use super::sftp::Server;
use crate::core::Shared;
use crate::event::CoreEvent;
use crate::routes::{FiguresDoor, Lease};
use crate::session::SessionId;

/// How often, at most, a reader is told that something was typed or printed.
const TOLD_EVERY: Duration = Duration::from_secs(1);

/// A connection up: its saved entry and which of its route's connections it is.
type ConnectionUp = (ConnectionKey, u64);

/// The readers of every connection with a session that can show figures.
#[derive(Default)]
pub(crate) struct Panes(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    /// The sessions each window shows now.
    windows: HashMap<String, HashSet<SessionId>>,
    readers: HashMap<ConnectionUp, Reader>,
}

/// One connection's reader, as its sessions see it.
struct Reader {
    /// The sessions on the connection, each with whether a window shows it.
    sessions: HashMap<SessionId, Arc<AtomicBool>>,
    told: watch::Sender<Told>,
    activity: watch::Sender<Instant>,
    /// What it said last.
    says: Option<ServerFigures>,
}

impl Inner {
    fn shows(&self, session: SessionId) -> bool {
        self.windows.values().any(|shown| shown.contains(&session))
    }
}

impl Reader {
    /// Which of its sessions are visible may have changed: `shows` says of each.
    fn look(&self, shows: impl Fn(SessionId) -> bool) {
        let mut came_into_view = false;
        for (session, visible) in &self.sessions {
            let now = shows(*session);
            came_into_view |= now && !visible.swap(now, Ordering::Relaxed);
        }
        let any = self
            .sessions
            .values()
            .any(|visible| visible.load(Ordering::Relaxed));
        self.told.send_if_modified(|told| {
            let changed = came_into_view || told.visible != any;
            if changed {
                told.visible = any;
                told.since = Instant::now();
                told.shows += u64::from(came_into_view);
            }
            changed
        });
    }
}

impl Panes {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `window` shows `sessions` now, and no others; none when it is minimised or gone.
    pub(crate) fn window_shows(&self, window: &str, sessions: HashSet<SessionId>) {
        let mut inner = self.inner();
        if sessions.is_empty() {
            inner.windows.remove(window);
        } else {
            inner.windows.insert(window.to_owned(), sessions);
        }
        for reader in inner.readers.values() {
            reader.look(|session| inner.shows(session));
        }
    }

    /// The person's settings may have changed: `on` says which servers show their figures.
    pub(crate) fn settings_changed(&self, on: impl Fn(&ConnectionKey) -> bool) {
        for ((server, _), reader) in &self.inner().readers {
            let on = on(server);
            reader.told.send_if_modified(|told| {
                let changed = told.on != on;
                told.on = on;
                changed
            });
        }
    }

    /// What `connection`'s reader says now, to each of its sessions.
    fn said(&self, core: &Arc<Shared>, connection: &ConnectionUp, says: Option<ServerFigures>) {
        let mut inner = self.inner();
        let Some(reader) = inner.readers.get_mut(connection) else {
            return;
        };
        if reader.says == says {
            return;
        }
        reader.says = says;
        for session in reader.sessions.keys() {
            announce(core, *session, says);
        }
    }

    fn leave(&self, core: &Arc<Shared>, connection: &ConnectionUp, session: SessionId) {
        let mut inner = self.inner();
        let Some(mut reader) = inner.readers.remove(connection) else {
            return;
        };
        if reader.sessions.remove(&session).is_some() && reader.says.is_some() {
            announce(core, session, None);
        }
        // With no session left the reader is dropped, which ends its task.
        if !reader.sessions.is_empty() {
            reader.look(|session| inner.shows(session));
            inner.readers.insert(connection.clone(), reader);
        }
    }
}

fn announce(core: &Arc<Shared>, session: SessionId, figures: Option<ServerFigures>) {
    core.changed(CoreEvent::ServerFigures { session, figures });
}

/// A session's place at its connection's reader, for as long as its terminal lasts there.
pub(crate) struct Seat {
    core: Weak<Shared>,
    connection: ConnectionUp,
    session: SessionId,
    visible: Arc<AtomicBool>,
    activity: watch::Sender<Instant>,
    /// When the reader was last told.
    told: Option<Instant>,
}

impl Seat {
    /// The place of `session`, an SSH terminal connected to `server` on `lease`'s connection.
    /// None for a quick connection, which is in no folder of the tree.
    pub(crate) fn take(
        core: &Arc<Shared>,
        session: SessionId,
        server: &ResolvedConnection,
        lease: &Lease,
    ) -> Option<Self> {
        if server.key.is_quick() {
            return None;
        }
        let door = lease.figures();
        let connection = (server.key.clone(), door.connection());
        let on = shows(core, &server.key);
        let mut inner = core.panes().inner();
        let visible = Arc::new(AtomicBool::new(false));
        let reader = inner
            .readers
            .entry(connection.clone())
            .or_insert_with(|| start(core, connection.clone(), door, server, on));
        reader.sessions.insert(session, visible.clone());
        let activity = reader.activity.clone();
        if reader.says.is_some() {
            announce(core, session, reader.says);
        }
        if let Some(reader) = inner.readers.get(&connection) {
            reader.look(|session| inner.shows(session));
        }
        Some(Self {
            core: Arc::downgrade(core),
            connection,
            session,
            visible,
            activity,
            told: None,
        })
    }

    /// Something was typed or printed in the session.
    pub(crate) fn active(&mut self) {
        if !self.visible.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        if self.told.is_none_or(|told| now - told >= TOLD_EVERY) {
            self.told = Some(now);
            self.activity.send_replace(now);
        }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        if let Some(core) = self.core.upgrade() {
            core.panes().leave(&core, &self.connection, self.session);
        }
    }
}

/// Whether the person turned the figures of `server` on.
pub(crate) fn shows(core: &Shared, server: &ConnectionKey) -> bool {
    core.config()
        .shows_server_figures(&FiguresTarget::Server(server.clone()))
}

/// The reader of a connection just had by its first session.
fn start(
    core: &Arc<Shared>,
    connection: ConnectionUp,
    door: FiguresDoor,
    server: &ResolvedConnection,
    on: bool,
) -> Reader {
    let now = Instant::now();
    let (told, hears) = watch::channel(Told {
        on,
        visible: false,
        since: now,
        shows: 0,
    });
    let (activity, active) = watch::channel(now);
    let source = Server {
        door,
        no_sftp: server.files.protocol == Some(FilesProtocol::Scp),
    };
    let core = Arc::downgrade(core);
    tokio::spawn(reader::run(source, hears, active, move |says| {
        if let Some(core) = core.upgrade() {
            core.panes().said(&core, &connection, says);
        }
    }));
    Reader {
        sessions: HashMap::new(),
        told,
        activity,
        says: None,
    }
}
