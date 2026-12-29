//! A folder for a test, which leaves nothing behind (SSH-418).

use std::cell::RefCell;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// How long what a test started has to let go of its folder, once the test has ended. Far more
/// than it takes: past it, something goes on that nobody is waiting for.
const LET_GO_WITHIN: Duration = Duration::from_secs(20);

/// The folders made in this run, so that no two share a name.
static MADE: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static LEFT: RefCell<Left> = const { RefCell::new(Left(Vec::new())) };
}

/// A new, empty folder in the system's temporary one, gone when the test ends.
///
/// It is not removed as it is dropped, but as the test's thread ends. Windows does not remove a
/// file that is open, and at that moment one often is: the state file is closed by a thread of its
/// own, a little after the last `Store` goes, and a session's task holds one until its runtime
/// ends, which is after everything the test declared. So where a test or its fixture declares
/// its folder does not matter.
///
/// One that cannot be removed ends the test program with an error.
pub fn folder() -> Folder {
    loop {
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        // Never the tests' made-up passwords, which tests look for in what the app says.
        let path =
            std::env::temp_dir().join(format!("spelaion-scratch-{}-{number}", std::process::id()));
        match private(&path) {
            Ok(()) => return Folder { path },
            // Of an earlier program with the same id, which did not end by itself.
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => panic!(
                "could not make the test's folder {}: {error}",
                path.display()
            ),
        }
    }
}

/// Makes `path`, for this person alone.
fn private(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    return std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(path);
    #[cfg(not(unix))]
    fs::create_dir(path)
}

/// See [`folder`].
#[derive(Debug)]
pub struct Folder {
    path: PathBuf,
}

impl Folder {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for Folder {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.path);
        let late = LEFT.try_with(|left| left.borrow_mut().0.push(path.clone()));
        if late.is_err() {
            // The thread is ending already.
            remove(&path);
        }
    }
}

/// The folders a thread is done with, removed as it ends.
struct Left(Vec<PathBuf>);

impl Drop for Left {
    fn drop(&mut self) {
        for path in &self.0 {
            remove(path);
        }
    }
}

fn remove(path: &Path) {
    let started = Instant::now();
    loop {
        match fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(error) if error.kind() == ErrorKind::NotFound && !path.exists() => return,
            Err(_) if started.elapsed() < LET_GO_WITHIN => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                // A panic while a thread ends would only abort, without saying which folder.
                let _ = writeln!(
                    std::io::stderr(),
                    "\nthe test's folder {} is still there {LET_GO_WITHIN:?} after the test: {error}\n",
                    path.display()
                );
                std::process::exit(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of `folder` open as SQLite opens its own: Windows does not remove it meanwhile.
    fn held(folder: &Path) -> fs::File {
        let mut options = fs::File::options();
        options.write(true).create(true).truncate(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
        options.open(folder.join("state.db")).unwrap()
    }

    #[test]
    fn a_folders_path_holds_no_made_up_password() {
        let folder = folder();
        let path = folder.path().to_string_lossy().into_owned();
        for password in [crate::SSH_PASSWORD, crate::KEY_PASSPHRASE] {
            assert!(!path.contains(password), "{path}");
        }
    }

    #[test]
    fn a_folder_goes_though_a_file_in_it_is_closed_after_the_test() {
        let path = std::thread::spawn(|| {
            let folder = folder();
            let path = folder.path().to_owned();
            let file = held(&path);
            drop(folder);
            assert!(path.exists(), "removed under what still uses it");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                drop(file);
            });
            path
        })
        .join()
        .unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn a_folder_goes_though_its_test_fails() {
        let (tell, told) = std::sync::mpsc::channel();
        let failed = std::thread::spawn(move || {
            let folder = folder();
            fs::write(folder.path().join("file"), "x").unwrap();
            tell.send(folder.path().to_owned()).unwrap();
            // As a failed assertion does, without its noise in the output.
            std::panic::resume_unwind(Box::new("failed"));
        })
        .join();
        assert!(failed.is_err());
        assert!(!told.recv().unwrap().exists());
    }

    #[test]
    fn no_two_folders_are_the_same() {
        let (one, other) = (folder(), folder());
        assert_ne!(one.path(), other.path());
        assert!(one.path().is_dir() && other.path().is_dir());
    }
}
