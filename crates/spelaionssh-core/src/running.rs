//! Whether other copies of the app run with the same personal folder. An update replaces the
//! program of all of them, and on Windows its installer closes them without asking, sessions and
//! all: one is installed only while a single copy runs (SSH-416).

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;

/// In the personal folder. Every copy that runs has it locked, shared with the others; the
/// system lets go of the lock of one that ends, however it ends.
const LOCK: &str = "ssh/running.lock";

/// This copy, which counts for the others until it is dropped.
#[derive(Debug)]
pub struct Running {
    lock: File,
}

impl Running {
    /// Counts this copy among those that run with the personal folder `personal`. One that starts
    /// while another is [`Alone`] does not count.
    pub fn new(personal: &Path) -> io::Result<Self> {
        let file = personal.join(LOCK);
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(file)?;
        let _ = lock.try_lock_shared();
        Ok(Self { lock })
    }

    /// `None` when another copy runs. A disk without locks cannot tell, which is no reason for
    /// never having an update.
    pub fn alone(&self) -> Option<Alone<'_>> {
        // A shared lock is not made exclusive in place on every system: it is let go first.
        let _ = self.lock.unlock();
        let another = matches!(self.lock.try_lock(), Err(TryLockError::WouldBlock));
        // Dropped, it shares the lock again.
        let alone = Alone { lock: &self.lock };
        (!another).then_some(alone)
    }
}

/// No other copy runs, nor counts if it starts, until this is dropped.
#[derive(Debug)]
pub struct Alone<'a> {
    lock: &'a File,
}

impl Drop for Alone<'_> {
    fn drop(&mut self) {
        let _ = self.lock.unlock();
        let _ = self.lock.try_lock_shared();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        drop(alone);
        assert!(one.alone().is_some());
    }

    #[test]
    fn the_copies_of_another_personal_folder_do_not_count() {
        let (here, there) = (spelaionssh_testing::folder(), spelaionssh_testing::folder());
        let one = Running::new(here.path()).unwrap();
        let _other = Running::new(there.path()).unwrap();
        assert!(one.alone().is_some());
    }
}
