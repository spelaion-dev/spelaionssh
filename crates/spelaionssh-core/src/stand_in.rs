//! The programs that tests write and start.

use std::path::Path;

/// Writes `text` to `path` as a program that can be started at once.
///
/// On Unix a shell writes it, never this process. Linux refuses to start a file that anyone has
/// open for writing ("Text file busy", os error 26), and a process that another test's thread
/// starts holds, until it runs its own program, whatever this one had open at that moment.
#[cfg(unix)]
pub(crate) fn write_program(path: &Path, text: &str) {
    let wrote = std::process::Command::new("sh")
        .args(["-c", "printf %s \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh"])
        .arg(text)
        .arg(path)
        .status()
        .unwrap();
    assert!(wrote.success(), "{}: {wrote}", path.display());
}

#[cfg(windows)]
pub(crate) fn write_program(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

#[cfg(target_os = "linux")]
mod tests {
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::*;

    /// Written with `std::fs::write`, some 15 of the 200 were refused.
    #[test]
    fn a_program_just_written_starts_while_other_threads_start_theirs() {
        let dir = tempfile::tempdir().unwrap();
        let done = AtomicBool::new(false);
        // They end by themselves too, should writing a program fail the test.
        let until = Instant::now() + Duration::from_secs(60);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while !done.load(Ordering::Relaxed) && Instant::now() < until {
                        Command::new("true").status().unwrap();
                    }
                });
            }
            let started: Vec<_> = (0..200)
                .map(|n| {
                    let program = dir.path().join(format!("program-{n}"));
                    write_program(&program, "#!/bin/sh\nexit 0\n");
                    Command::new(&program).status()
                })
                .collect();
            done.store(true, Ordering::Relaxed);
            let refused: Vec<_> = started.iter().filter(|ran| ran.is_err()).collect();
            assert!(
                refused.is_empty(),
                "{} of 200: {:?}",
                refused.len(),
                refused[0]
            );
        });
    }
}
