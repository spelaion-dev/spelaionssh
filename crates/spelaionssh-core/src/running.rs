//! Whether other copies of the app run with the same personal folder. An update replaces the
//! program of all of them, and on Windows its installer closes them without asking, sessions and
//! all: one is installed only while a single copy runs (SSH-416).

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// In the personal folder. Every copy that runs has it locked, shared with the others; the
/// system lets go of the lock of one that ends, however it ends.
const LOCK: &str = "ssh/running.lock";

/// How often a copy that could not share the lock tries again (SSH-421).
const TRIES_EVERY: Duration = Duration::from_millis(200);

/// This copy, which counts for the others until it is dropped.
#[derive(Debug)]
pub struct Running(Arc<Lock>);

#[derive(Debug)]
struct Lock {
    file: File,
    count: Mutex<Count>,
}

/// Where this copy is with the lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Count {
    /// It shares the lock, or its disk has no locks to share.
    Settled,
    /// Another copy had the lock for itself: this one does not count yet, and keeps trying.
    Waiting,
    /// It has the lock for itself.
    Alone,
    /// It ends, and never counts again.
    Gone,
}

impl Lock {
    fn count(&self) -> MutexGuard<'_, Count> {
        self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Shares the lock with the other copies, or waits for its turn.
    fn share(&self) -> Count {
        match self.file.try_lock_shared() {
            Err(TryLockError::WouldBlock) => Count::Waiting,
            Ok(()) | Err(TryLockError::Error(_)) => Count::Settled,
        }
    }

    /// Shares the lock, trying behind until it has it when another copy keeps it for itself.
    fn settle(self: &Arc<Self>, count: &mut Count) {
        let trying = *count == Count::Waiting;
        *count = self.share();
        if trying || *count != Count::Waiting {
            return;
        }
        let lock = Arc::clone(self);
        // Without a thread it does not count, as one that starts now would not.
        let _ = std::thread::Builder::new()
            .name("running-copies".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(TRIES_EVERY);
                    let mut count = lock.count();
                    if *count != Count::Waiting {
                        return;
                    }
                    *count = lock.share();
                }
            });
    }
}

impl Running {
    /// Counts this copy among those that run with the personal folder `personal`. One that starts
    /// while another is [`Alone`] counts as soon as that one no longer is.
    pub fn new(personal: &Path) -> io::Result<Self> {
        let file = personal.join(LOCK);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(file)?;
        let lock = Arc::new(Lock {
            file,
            count: Mutex::new(Count::Settled),
        });
        lock.settle(&mut lock.count());
        Ok(Self(lock))
    }

    /// `None` when another copy runs, or when this one is already [`Alone`] for another update. A
    /// disk without locks cannot tell, which is no reason for never having an update.
    pub fn alone(&self) -> Option<Alone<'_>> {
        let mut count = self.0.count();
        match *count {
            Count::Settled | Count::Waiting => {}
            Count::Alone | Count::Gone => return None,
        }
        // A shared lock is not made exclusive in place on every system: it is let go first.
        let _ = self.0.file.unlock();
        if matches!(self.0.file.try_lock(), Err(TryLockError::WouldBlock)) {
            self.0.settle(&mut count);
            return None;
        }
        *count = Count::Alone;
        // Dropped, it shares the lock again.
        Some(Alone { lock: &self.0 })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // The thread that tries may still hold the file a moment.
        *self.0.count() = Count::Gone;
        let _ = self.0.file.unlock();
    }
}

/// No other copy runs, nor counts if it starts, until this is dropped.
#[derive(Debug)]
pub struct Alone<'a> {
    lock: &'a Arc<Lock>,
}

impl Drop for Alone<'_> {
    fn drop(&mut self) {
        let mut count = self.lock.count();
        let _ = self.lock.file.unlock();
        self.lock.settle(&mut count);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// Whether `copy` finds out, in a while, that another one runs.
    fn sees_another(copy: &Running) -> bool {
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(10) {
            if copy.alone().is_none() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn a_copy_is_alone_only_while_no_other_runs() {
        let personal = spelaionssh_testing::folder();
        let one = Running::new(personal.path()).unwrap();
        assert!(one.alone().is_some());

        let other = Running::new(personal.path()).unwrap();
        // Asking changes nothing for either, however many times.
        for _ in 0..3 {
            assert!(one.alone().is_none());
            assert!(other.alone().is_none());
        }
        drop(other);
        assert!(one.alone().is_some());
    }

    #[test]
    fn a_copy_that_was_alone_counts_again() {
        let personal = spelaionssh_testing::folder();
        let one = Running::new(personal.path()).unwrap();
        drop(one.alone());
        let other = Running::new(personal.path()).unwrap();
        assert!(other.alone().is_none());
    }

    #[test]
    fn two_copies_are_never_alone_at_once() {
        let personal = spelaionssh_testing::folder();
        let one = Running::new(personal.path()).unwrap();
        let alone = one.alone().unwrap();
        // One that starts now does not count, but it is not alone either.
        let other = Running::new(personal.path()).unwrap();
        assert!(other.alone().is_none());
        // Nor is this one twice: a second update would let go of the lock of the first.
        assert!(one.alone().is_none());
        assert!(other.alone().is_none());
        drop(alone);
    }

    #[test]
    fn a_copy_that_started_during_an_update_that_failed_counts_afterwards() {
        let personal = spelaionssh_testing::folder();
        let one = Running::new(personal.path()).unwrap();
        let alone = one.alone().unwrap();
        let other = Running::new(personal.path()).unwrap();
        // The installer did not start: the first copy goes on, and the other is there.
        drop(alone);
        assert!(sees_another(&one), "the other copy never counted");
        drop(other);
        assert!(one.alone().is_some());
    }

    #[test]
    fn a_copy_that_ended_while_it_waited_never_counts() {
        let personal = spelaionssh_testing::folder();
        let one = Running::new(personal.path()).unwrap();
        let alone = one.alone().unwrap();
        drop(Running::new(personal.path()).unwrap());
        drop(alone);
        let asked = Instant::now();
        while asked.elapsed() < TRIES_EVERY * 3 {
            assert!(one.alone().is_some());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn copies_that_ask_at_the_same_time_still_count_afterwards() {
        let personal = spelaionssh_testing::folder();
        let copies = [(); 2].map(|()| Running::new(personal.path()).unwrap());
        std::thread::scope(|scope| {
            for copy in &copies {
                scope.spawn(|| {
                    for _ in 0..200 {
                        drop(copy.alone());
                    }
                });
            }
        });
        // Each may have found the lock taken by the other as it went to share it again.
        std::thread::sleep(TRIES_EVERY * 3);
        for copy in &copies {
            assert!(copy.alone().is_none());
        }
    }

    #[test]
    fn the_copies_of_another_personal_folder_do_not_count() {
        let (here, there) = (spelaionssh_testing::folder(), spelaionssh_testing::folder());
        let one = Running::new(here.path()).unwrap();
        let _other = Running::new(there.path()).unwrap();
        assert!(one.alone().is_some());
    }
}
