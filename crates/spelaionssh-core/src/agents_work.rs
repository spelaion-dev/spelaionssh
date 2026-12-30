//! What agents have under way, told between processes (SSH-428). The agents' server the app sets
//! up in a client is the app's own program started with `mcp`, one process per client, with a
//! core of its own. On Windows the installer of an update closes every program of that name, so
//! the app asks the person first about what agents are doing, and no call starts meanwhile.
//!
//! Two empty files of the personal folder, by their locks alone, which the system lets go of when
//! a process ends, however it ends. The *work* is shared by each call that runs and each shell
//! that is open. The *gate* is shared for an instant by each that starts, and is the app's alone
//! from its last look to the end: whoever is past it shares the work already, so nothing starts
//! unseen. One file would not do: the person may agree to cut a shell, whose lock would keep the
//! app from closing the way in.
//!
//! The app ends as it starts the installer, which only then closes the agents' servers: the gate's
//! lock is gone by then. What keeps calls out until it does is a *mark*, a third file with the time
//! it was left. It counts for a while and no more, so that an installer that comes to nothing never
//! leaves the agents without work.
//!
//! A lock says that agents have something under way, never what nor how many.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::time::Instant;

use crate::under_way::UpdateInstalling;

const WORK: &str = "ssh/agents-work.lock";
const GATE: &str = "ssh/agents-gate.lock";
const MARK: &str = "ssh/agents-installer";

/// How long the mark counts: an installer closes the servers in its first seconds, and the new
/// version takes the mark away as it starts.
const MARK_COUNTS: Duration = Duration::from_secs(120);

/// How long either side tries for a lock that the other has only for an instant, and how often.
const AN_INSTANT: Duration = Duration::from_secs(2);
const TRIES_EVERY: Duration = Duration::from_millis(5);

/// How long the last look goes on finding work before it believes it: another window that looks at
/// the same moment has the lock too.
const LOOKS_FOR: Duration = Duration::from_millis(100);

/// What agents have under way with one personal folder, from either side.
#[derive(Debug, Clone)]
pub struct AgentsWork {
    work: PathBuf,
    gate: PathBuf,
    mark: PathBuf,
}

/// A file whose lock is this process's until it is dropped.
#[derive(Debug)]
struct Locked(File);

impl Drop for Locked {
    fn drop(&mut self) {
        // Closing it lets go of the lock too, on Windows only some time later.
        let _ = self.0.unlock();
    }
}

/// How a try for a lock ended.
enum Tried {
    Has(Locked),
    /// Another has it.
    Taken,
    /// The disk has no locks, or the file cannot be opened: there is no telling, which is no
    /// reason for refusing an agent's call nor for never having an update.
    NoTelling,
}

fn opened(path: &Path) -> io::Result<File> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

fn tried(path: &Path, lock: impl FnOnce(&File) -> Result<(), TryLockError>) -> Tried {
    let Ok(file) = opened(path) else {
        return Tried::NoTelling;
    };
    match lock(&file) {
        Ok(()) => Tried::Has(Locked(file)),
        Err(TryLockError::WouldBlock) => Tried::Taken,
        Err(TryLockError::Error(_)) => Tried::NoTelling,
    }
}

/// Tries for a lock until it is free, for `limit` at most.
async fn tried_for(
    limit: Duration,
    path: &Path,
    lock: impl Fn(&File) -> Result<(), TryLockError>,
) -> Tried {
    let until = Instant::now() + limit;
    loop {
        match tried(path, &lock) {
            Tried::Taken if Instant::now() < until => tokio::time::sleep(TRIES_EVERY).await,
            ended => return ended,
        }
    }
}

/// A call of an agent that runs, or a shell of its own that is open, until this is dropped.
#[derive(Debug)]
pub(crate) struct AtWork {
    _work: Option<Locked>,
}

/// No call of an agent starts until this is dropped.
#[derive(Debug)]
pub struct AgentsHeld {
    _gate: Option<Locked>,
    under_way: bool,
}

impl AgentsHeld {
    /// Whether agents had something under way once nothing more could start.
    pub fn under_way(&self) -> bool {
        self.under_way
    }
}

impl AgentsWork {
    pub fn new(personal: &Path) -> Self {
        Self {
            work: personal.join(WORK),
            gate: personal.join(GATE),
            mark: personal.join(MARK),
        }
    }

    /// A call, or a shell, starts; refused while the app installs an update.
    pub(crate) async fn start(&self) -> Result<AtWork, UpdateInstalling> {
        // Kept until the work is shared.
        let _gate = match tried(&self.gate, File::try_lock_shared) {
            Tried::Has(gate) => gate,
            Tried::Taken => return Err(UpdateInstalling),
            Tried::NoTelling => return Ok(AtWork { _work: None }),
        };
        if self.installer_started() {
            return Err(UpdateInstalling);
        }
        // The app has it for itself only as it looks.
        match tried_for(AN_INSTANT, &self.work, File::try_lock_shared).await {
            Tried::Has(work) => Ok(AtWork { _work: Some(work) }),
            Tried::Taken => Err(UpdateInstalling),
            Tried::NoTelling => Ok(AtWork { _work: None }),
        }
    }

    /// Whether agents have something under way now.
    pub fn under_way(&self) -> bool {
        matches!(tried(&self.work, File::try_lock), Tried::Taken)
    }

    /// The app is about to start the installer and end: no call starts until the installer closes
    /// the servers, or for [`MARK_COUNTS`]. Asked for while calls are held ([`Self::hold`]).
    pub fn installer_starts(&self) {
        // One that cannot be left is no reason for not updating.
        let _ = std::fs::write(&self.mark, now().as_secs().to_string());
    }

    /// The installer did not start, or it is over: calls start again.
    pub fn installer_is_over(&self) {
        let _ = std::fs::remove_file(&self.mark);
    }

    /// Whether the mark is there and still counts. One from a time to come, after the clock was
    /// set back, does not.
    fn installer_started(&self) -> bool {
        std::fs::read_to_string(&self.mark)
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .and_then(|left| now().checked_sub(Duration::from_secs(left)))
            .is_some_and(|since| since < MARK_COUNTS)
    }

    /// Lets no call start from now on, and then looks. `None` when a call that was starting did
    /// not end doing so: another could start still.
    pub async fn hold(&self) -> Option<AgentsHeld> {
        let gate = match tried_for(AN_INSTANT, &self.gate, File::try_lock).await {
            Tried::Has(gate) => Some(gate),
            Tried::Taken => return None,
            Tried::NoTelling => None,
        };
        let work = tried_for(LOOKS_FOR, &self.work, File::try_lock).await;
        Some(AgentsHeld {
            _gate: gate,
            under_way: matches!(work, Tried::Taken),
        })
    }
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app ends before the installer closes the servers.
    #[tokio::test]
    async fn no_call_starts_between_the_end_of_the_app_and_the_installer() {
        let personal = spelaionssh_testing::folder();
        let (app, server) = (
            AgentsWork::new(personal.path()),
            AgentsWork::new(personal.path()),
        );
        let held = app.hold().await.unwrap();
        app.installer_starts();
        drop(held);
        assert!(server.start().await.is_err());
        // It did not start, or the new version did.
        app.installer_is_over();
        assert!(server.start().await.is_ok());
    }

    #[tokio::test]
    async fn an_installer_that_came_to_nothing_stops_agents_for_a_while_only() {
        let personal = spelaionssh_testing::folder();
        let server = AgentsWork::new(personal.path());
        drop(server.hold().await);
        let left = |at: u64| std::fs::write(&server.mark, at.to_string()).unwrap();
        let now = now().as_secs();
        left(now - 60);
        assert!(server.start().await.is_err());
        for other in [0, now - MARK_COUNTS.as_secs(), now + 3600] {
            left(other);
            assert!(server.start().await.is_ok(), "{other}");
        }
        std::fs::write(&server.mark, "not a time").unwrap();
        assert!(server.start().await.is_ok());
    }

    #[tokio::test]
    async fn work_is_seen_until_the_last_of_it_ends() {
        let personal = spelaionssh_testing::folder();
        let (app, server) = (
            AgentsWork::new(personal.path()),
            AgentsWork::new(personal.path()),
        );
        assert!(!app.under_way());
        let one = server.start().await.unwrap();
        let other = server.start().await.unwrap();
        // Looking changes nothing, however many times.
        for _ in 0..3 {
            assert!(app.under_way());
        }
        drop(one);
        assert!(app.under_way());
        drop(other);
        assert!(!app.under_way());
    }

    #[tokio::test]
    async fn nothing_starts_while_held_and_what_was_under_way_goes_on() {
        let personal = spelaionssh_testing::folder();
        let (app, server) = (
            AgentsWork::new(personal.path()),
            AgentsWork::new(personal.path()),
        );
        let shell = server.start().await.unwrap();
        let held = app.hold().await.unwrap();
        assert!(held.under_way());
        assert!(server.start().await.is_err());
        drop(shell);
        // Nor once all of it ended.
        assert!(server.start().await.is_err());
        assert!(!app.under_way());
        // The update was not installed.
        drop(held);
        let _again = server.start().await.unwrap();
        assert!(app.under_way());
    }

    /// One that is past the gate and has not shared the work yet keeps the app out: with the gate
    /// let go before, it would start unseen.
    #[tokio::test]
    async fn the_app_waits_for_a_start_that_is_half_way() {
        let personal = spelaionssh_testing::folder();
        let app = AgentsWork::new(personal.path());
        // As another window that looks has it.
        let Tried::Has(look) = tried(&app.work, File::try_lock) else {
            panic!("nobody has it");
        };
        let starting = tokio::spawn({
            let server = app.clone();
            async move { server.start().await }
        });
        while !matches!(tried(&app.gate, File::try_lock), Tried::Taken) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let holding = tokio::spawn({
            let app = app.clone();
            async move { app.hold().await }
        });
        tokio::time::sleep(TRIES_EVERY * 10).await;
        assert!(!holding.is_finished());
        drop(look);
        let _started = starting.await.unwrap().unwrap();
        assert!(holding.await.unwrap().unwrap().under_way());
    }

    /// Each start is either seen by the look that holds it, or refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn no_call_starts_unseen_however_they_cross() {
        let personal = spelaionssh_testing::folder();
        let app = AgentsWork::new(personal.path());
        for _ in 0..100 {
            let starts: Vec<_> = (0..3)
                .map(|_| {
                    let server = AgentsWork::new(personal.path());
                    tokio::spawn(async move { server.start().await })
                })
                .collect();
            let held = app.hold().await.expect("a start takes an instant");
            let mut started = Vec::new();
            for start in starts {
                started.extend(start.await.unwrap().ok());
            }
            assert_eq!(held.under_way(), !started.is_empty());
        }
    }

    #[tokio::test]
    async fn another_personal_folder_is_apart() {
        let (here, there) = (spelaionssh_testing::folder(), spelaionssh_testing::folder());
        let app = AgentsWork::new(here.path());
        let server = AgentsWork::new(there.path());
        let _held = app.hold().await.unwrap();
        let _work = server.start().await.unwrap();
        assert!(!app.under_way());
    }
}
