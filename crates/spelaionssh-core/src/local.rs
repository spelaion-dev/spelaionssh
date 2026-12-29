//! A program on the person's machine behind a pseudo-terminal (ADR-015, SSH-92): ConPTY on
//! Windows, a pty on Unix, through `portable-pty` (the crate SSH-91 chose; the workspace forbids
//! `unsafe`).
//!
//! What SSH-91 found on Windows shapes it:
//! - the program is started by its full path, found by [`crate::tools::find_program`] (with
//!   `PATHEXT` on Windows: an extensionless file on the `PATH` is never the one started);
//! - ConPTY asks where the cursor is (`ESC[6n`) when it starts, and sends nothing more until a
//!   terminal answers: a view's xterm.js answers, and the session answers itself while it has
//!   no view (the actor's part);
//! - ConPTY keeps its output open after the program exits: the end is known from the child, not
//!   from the output.
//!
//! The program runs from a list of arguments, never a shell line. It and everything it started
//! end with the session: the child is killed and the pseudo-terminal closed (ConPTY ends every
//! process attached to it; a pty's session gets its hang-up).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
#[cfg(unix)]
use std::time::Duration;

use portable_pty::{Child, ChildKiller, MasterPty, PtySize, native_pty_system};
use tokio::sync::{mpsc, oneshot};

use crate::first_size::EarlySize;
use crate::session::TerminalSize;

/// A local program a session runs: what the window shows, and what starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalProgram {
    /// The session's name, as the tab shows it.
    pub name: String,
    /// A path, or a name found on the `PATH` (on Windows, with `PATHEXT`).
    pub program: String,
    /// Each one argument: no shell reads them.
    pub args: Vec<String>,
    /// Variables set for the program over this process's own (Docker's `DOCKER_HOST` for a
    /// test's daemon, SSH-98); empty for most.
    pub env: Vec<(String, String)>,
    /// What it opens in a container or a pod, when it is an engine's client.
    pub container: Option<LocalContainer>,
}

/// What this machine's engine, or its `kubectl`, opens in a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalContainer {
    /// Its followed logs, which end with the engine's client.
    Logs,
    /// A shell, which the engine leaves running when its client goes (SSH-349). `ends` are the
    /// program's arguments that end it. The core adds a number after them, and the same one
    /// after the session's own arguments: a new one each time it starts. `early_size`: what is
    /// done with a size that changes while the client starts.
    Shell {
        ends: Vec<String>,
        early_size: EarlySize,
    },
}

/// How many reads may wait for the session before the program is held back: the slowest view
/// holds the session back, and with it the program, as a server is held back by its channel.
const READS_IN_FLIGHT: usize = 8;

/// A running program behind a pseudo-terminal.
///
/// Its fields drop in this order on purpose: the output first, so the reader thread is never
/// left blocked on a full channel while ConPTY's close waits for its output to be read.
/// Why a local shell did not start: no pseudo-terminal, or its program did not start. `detail`
/// is the system's words.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SpawnError {
    #[error("no pseudo-terminal: {detail}")]
    NoTerminal { detail: String },
    #[error("{} could not start: {detail}", program.display())]
    DidNotStart {
        program: std::path::PathBuf,
        detail: String,
    },
}

pub(crate) struct LocalPty {
    /// What the program writes, as it comes.
    pub(crate) output: mpsc::Receiver<Vec<u8>>,
    /// Its exit code once it has ended (`None`: one the system does not give).
    pub(crate) exit: oneshot::Receiver<Option<u32>>,
    stop: Stop,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
}

impl LocalPty {
    /// Starts `program` (a full path) with `args`, in a pseudo-terminal of `size`, in
    /// `directory` (else this process's own).
    pub(crate) fn spawn(
        program: &Path,
        args: &[String],
        env: &[(String, String)],
        directory: Option<&Path>,
        size: TerminalSize,
    ) -> Result<Self, SpawnError> {
        let no_terminal = |error: &dyn std::fmt::Display| SpawnError::NoTerminal {
            detail: error.to_string(),
        };
        let pair = native_pty_system()
            .openpty(pty_size(size))
            .map_err(|error| no_terminal(&error))?;
        let mut command = portable_pty::CommandBuilder::new(program);
        command.args(args);
        for (name, value) in env {
            command.env(name, value);
        }
        match directory {
            Some(directory) => command.cwd(directory),
            None => {
                if let Ok(current) = std::env::current_dir() {
                    command.cwd(current);
                }
            }
        }
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| SpawnError::DidNotStart {
                program: program.to_path_buf(),
                detail: error.to_string(),
            })?;
        // The program holds the other end; this side only keeps the master.
        drop(pair.slave);
        let stop = Stop::of(child.as_ref());
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| no_terminal(&error))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| no_terminal(&error))?;
        let (sender, output) = mpsc::channel(READS_IN_FLIGHT);
        std::thread::spawn(move || {
            let mut buffer = vec![0u8; 64 * 1024];
            let mut session_gone = false;
            // Read until the pseudo-terminal closes, even once the session is gone (its reads
            // then thrown away): ConPTY's close waits for its output to be read.
            while let Ok(read) = reader.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                if !session_gone && sender.blocking_send(buffer[..read].to_vec()).is_err() {
                    session_gone = true;
                }
            }
        });
        let (ended, exit) = oneshot::channel();
        let waiting = stop.clone();
        std::thread::spawn(move || {
            let _ = ended.send(waiting.wait(child));
        });
        Ok(Self {
            master: pair.master,
            writer,
            stop,
            output,
            exit,
        })
    }

    /// Sends what was typed. A failed write is the program having ended, which its exit says.
    pub(crate) fn write(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    pub(crate) fn resize(&self, size: TerminalSize) {
        let _ = self.master.resize(pty_size(size));
    }
}

impl LocalPty {
    /// Ends the program and closes the pseudo-terminal on a thread of its own: closing ConPTY
    /// can block until its output has been read, which must never hold up the session's task
    /// (or the runtime it runs on).
    pub(crate) fn close(self) {
        std::thread::spawn(move || drop(self));
    }
}

impl Drop for LocalPty {
    /// Ends the program, and with the pseudo-terminal closed, what it started.
    fn drop(&mut self) {
        self.stop.stop();
        // The reader thread stops at its next read instead of waiting on a full channel, and
        // reads on until the pseudo-terminal closes: ConPTY's close waits for that.
        self.output.close();
        while self.output.try_recv().is_ok() {}
    }
}

/// How long after a look that found the program still there it is looked at again. Only for a
/// system that tells of an end too soon ([`until_told_of_its_end`]).
#[cfg(unix)]
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// What ends a program while another thread waits for its end; `None` once it has ended.
///
/// On Unix that is a signal to the program's number, and the system may give the number to another
/// program as soon as the end is collected. So the end is collected, and this emptied, under the
/// lock that a stop takes: nothing is sent to a number that is no longer the program's.
#[derive(Clone)]
struct Stop(Arc<Mutex<Option<Box<dyn ChildKiller + Send + Sync>>>>);

impl Stop {
    fn of(child: &(dyn Child + Send + Sync)) -> Self {
        Self(Arc::new(Mutex::new(Some(child.clone_killer()))))
    }

    fn lock(&self) -> MutexGuard<'_, Option<Box<dyn ChildKiller + Send + Sync>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the program to end, and gives its exit code.
    #[cfg(unix)]
    fn wait(&self, mut child: Box<dyn Child + Send + Sync>) -> Option<u32> {
        loop {
            until_told_of_its_end(child.as_ref());
            {
                let mut killer = self.lock();
                let ended = child.try_wait();
                if !matches!(ended, Ok(None)) {
                    *killer = None;
                    return ended.ok().flatten().map(|status| status.exit_code());
                }
            }
            std::thread::sleep(LOOK_AGAIN);
        }
    }

    /// Waits for the program to end, and gives its exit code. Windows ends a program by its
    /// handle, which is never another's.
    #[cfg(windows)]
    fn wait(&self, mut child: Box<dyn Child + Send + Sync>) -> Option<u32> {
        let ended = child.wait();
        *self.lock() = None;
        ended.ok().map(|status| status.exit_code())
    }

    /// Ends the program, unless it has ended.
    fn stop(&self) {
        if let Some(killer) = self.lock().as_mut() {
            let _ = killer.kill();
        }
    }
}

/// Waits until the system tells that the program ended, without collecting its end: its number
/// stays its own. It may come back before that, for instance on macOS while the program is only
/// suspended, so whether it ended is asked afterwards.
#[cfg(unix)]
fn until_told_of_its_end(child: &(dyn Child + Send + Sync)) {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
    let number = child.process_id().and_then(|id| i32::try_from(id).ok());
    if let Some(number) = number.and_then(Pid::from_raw) {
        let end = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        let _ = waitid(WaitId::Pid(number), end);
    }
}

fn pty_size(size: TerminalSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// This computer's own shell, for a local shell tab whose settings name none (WORK-8, SSH-108):
/// on Windows PowerShell 7 (`pwsh`) when it is installed, else Windows PowerShell, else
/// `ComSpec` (`cmd.exe`); elsewhere the account's shell (`SHELL`), else `/bin/zsh` on macOS and
/// `/bin/sh` on Linux. On macOS it starts as a login shell (`-l`), as the system's own terminal
/// starts it, so the profile that sets the `PATH` is read.
pub fn default_shell() -> (String, Vec<String>) {
    if cfg!(windows) {
        for candidate in ["pwsh", "powershell"] {
            if crate::tools::find_program(candidate).is_ok() {
                return (candidate.to_owned(), Vec::new());
            }
        }
        let comspec = std::env::var("ComSpec").unwrap_or_default();
        let program = if comspec.trim().is_empty() {
            "cmd".to_owned()
        } else {
            comspec
        };
        return (program, Vec::new());
    }
    let account = std::env::var("SHELL")
        .ok()
        .filter(|shell| Path::new(shell).is_absolute() && Path::new(shell).is_file());
    let fallback = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/sh"
    };
    let args = if cfg!(target_os = "macos") {
        vec!["-l".to_owned()]
    } else {
        Vec::new()
    };
    (account.unwrap_or_else(|| fallback.to_owned()), args)
}

/// A shell found on this computer, for the settings to offer (WORK-8, SSH-108).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundShell {
    /// What the settings' `program` says to run it: a name found on the `PATH`, or a path.
    pub program: String,
    /// Its full path here.
    pub path: PathBuf,
}

/// The shells found on this computer, the default first: on Windows PowerShell 7, Windows
/// PowerShell, `cmd`, Git's bash and `wsl` where each is; elsewhere the ones `/etc/shells`
/// lists that exist. Nothing is run to find them.
pub fn found_shells() -> Vec<FoundShell> {
    let mut found: Vec<FoundShell> = Vec::new();
    let mut add = |program: String, path: PathBuf| {
        if !found.iter().any(|shell| shell.path == path) {
            found.push(FoundShell { program, path });
        }
    };
    if cfg!(windows) {
        for name in ["pwsh", "powershell", "cmd", "bash", "wsl"] {
            if let Ok(path) = crate::tools::find_program(name) {
                add(name.to_owned(), path);
            }
        }
        for git in ["ProgramFiles", "ProgramW6432"] {
            if let Some(root) = std::env::var_os(git) {
                let bash = PathBuf::from(root).join("Git").join("bin").join("bash.exe");
                if bash.is_file() {
                    add(bash.display().to_string(), bash);
                }
            }
        }
    } else {
        let (default, _) = default_shell();
        add(default.clone(), PathBuf::from(&default));
        let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
        for line in listed.lines().map(str::trim) {
            if line.starts_with('/') && Path::new(line).is_file() {
                add(line.to_owned(), PathBuf::from(line));
            }
        }
    }
    found
}

/// The person's home folder, where a local shell starts.
pub(crate) fn home() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|home| home.is_dir())
}

/// What a local shell's program gets over this process's variables: on Unix the terminal type
/// and true colour, as a terminal sets them; on Windows nothing, as Windows' own terminals.
pub(crate) fn shell_environment(term_type: &str) -> Vec<(String, String)> {
    if cfg!(windows) {
        Vec::new()
    } else {
        vec![
            ("TERM".to_owned(), term_type.to_owned()),
            ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ]
    }
}

/// Whether `bytes` holds a terminal's cursor-position query (`ESC[6n`, a DSR).
pub(crate) fn asks_for_the_cursor(bytes: &[u8]) -> bool {
    bytes.windows(4).any(|window| window == b"\x1b[6n")
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn the_cursor_query_is_found_in_what_conpty_sends_first() {
        assert!(asks_for_the_cursor(b"\x1b[6n"));
        assert!(asks_for_the_cursor(b"abc\x1b[6n\x1b[?9001h"));
        assert!(!asks_for_the_cursor(b"\x1b[6"));
        assert!(!asks_for_the_cursor(b"\x1b[5n"));
    }

    /// A program that says when its end was collected, which on Unix gives its number back to the
    /// system, and how many signals it was sent before and after that.
    #[cfg(unix)]
    #[derive(Debug)]
    struct Watched {
        program: std::process::Child,
        seen: Arc<Seen>,
    }

    #[cfg(unix)]
    #[derive(Debug, Default)]
    struct Seen {
        number_free: AtomicBool,
        signals: AtomicUsize,
        signals_to_a_free_number: AtomicUsize,
    }

    #[cfg(unix)]
    impl Watched {
        fn sh(script: &str) -> (Box<dyn Child + Send + Sync>, Arc<Seen>) {
            let program = std::process::Command::new("/bin/sh")
                .args(["-c", script])
                .spawn()
                .unwrap();
            let seen = Arc::new(Seen::default());
            let watched = Self {
                program,
                seen: seen.clone(),
            };
            (Box::new(watched), seen)
        }

        /// Time for a signal to come between the end being collected and its being known.
        fn collected(&self) {
            self.seen.number_free.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    #[cfg(unix)]
    impl Child for Watched {
        fn try_wait(&mut self) -> std::io::Result<Option<portable_pty::ExitStatus>> {
            let ended = self.program.try_wait()?;
            if ended.is_some() {
                self.collected();
            }
            Ok(ended.map(Into::into))
        }

        fn wait(&mut self) -> std::io::Result<portable_pty::ExitStatus> {
            let ended = self.program.wait()?;
            self.collected();
            Ok(ended.into())
        }

        fn process_id(&self) -> Option<u32> {
            Some(self.program.id())
        }
    }

    #[cfg(unix)]
    impl ChildKiller for Watched {
        fn kill(&mut self) -> std::io::Result<()> {
            unreachable!("ended only by its killer")
        }

        fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
            let killer = ChildKiller::clone_killer(&self.program);
            Box::new(Signals(killer, self.seen.clone()))
        }
    }

    #[cfg(unix)]
    #[derive(Debug)]
    struct Signals(Box<dyn ChildKiller + Send + Sync>, Arc<Seen>);

    #[cfg(unix)]
    impl ChildKiller for Signals {
        fn kill(&mut self) -> std::io::Result<()> {
            if self.1.number_free.load(Ordering::SeqCst) {
                self.1
                    .signals_to_a_free_number
                    .fetch_add(1, Ordering::SeqCst);
                return Ok(());
            }
            self.1.signals.fetch_add(1, Ordering::SeqCst);
            self.0.kill()
        }

        fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
            Box::new(Self(self.0.clone_killer(), self.1.clone()))
        }
    }

    /// The number of a program that ended may already be another program's: neither at once, when
    /// its end was collected and nobody was told yet, nor later is it sent anything (SSH-431).
    #[cfg(unix)]
    #[test]
    fn a_program_that_ended_is_sent_nothing() {
        let (program, seen) = Watched::sh("exit 7");
        let stop = Stop::of(program.as_ref());
        let waiting = stop.clone();
        let ended = std::thread::spawn(move || waiting.wait(program));
        while !seen.number_free.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        stop.stop();
        assert_eq!(ended.join().unwrap(), Some(7));
        stop.stop();
        assert_eq!(seen.signals_to_a_free_number.load(Ordering::SeqCst), 0);
        assert_eq!(seen.signals.load(Ordering::SeqCst), 0);
    }

    /// One that runs is ended, and its end collected.
    #[cfg(unix)]
    #[test]
    fn a_program_that_runs_is_ended() {
        let (program, seen) = Watched::sh("exec sleep 600");
        let stop = Stop::of(program.as_ref());
        let waiting = stop.clone();
        let started = std::time::Instant::now();
        let ended = std::thread::spawn(move || waiting.wait(program));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!ended.is_finished());
        stop.stop();
        ended.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(60));
        assert_eq!(seen.signals.load(Ordering::SeqCst), 1);
    }

    /// One that is only suspended has not ended: macOS tells of it as of one that did.
    #[cfg(unix)]
    #[test]
    fn a_suspended_program_has_not_ended() {
        let (program, seen) = Watched::sh("(sleep 1; kill -CONT $$) & kill -STOP $$; exit 7");
        let stop = Stop::of(program.as_ref());
        let started = std::time::Instant::now();
        assert_eq!(stop.wait(program), Some(7));
        assert!(started.elapsed() >= Duration::from_secs(1));
        stop.stop();
        assert_eq!(seen.signals_to_a_free_number.load(Ordering::SeqCst), 0);
    }
}
