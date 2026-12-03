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
use std::path::Path;

use portable_pty::{ChildKiller, MasterPty, PtySize, native_pty_system};
use tokio::sync::{mpsc, oneshot};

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
}

/// How many reads may wait for the session before the program is held back: the slowest view
/// holds the session back, and with it the program, as a server is held back by its channel.
const READS_IN_FLIGHT: usize = 8;

/// A running program behind a pseudo-terminal.
///
/// Its fields drop in this order on purpose: the output first, so the reader thread is never
/// left blocked on a full channel while ConPTY's close waits for its output to be read.
pub(crate) struct LocalPty {
    /// What the program writes, as it comes.
    pub(crate) output: mpsc::Receiver<Vec<u8>>,
    /// Its exit code once it has ended (`None`: one the system does not give).
    pub(crate) exit: oneshot::Receiver<Option<u32>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
}

impl LocalPty {
    /// Starts `program` (a full path) with `args`, in a pseudo-terminal of `size`.
    pub(crate) fn spawn(
        program: &Path,
        args: &[String],
        env: &[(String, String)],
        size: TerminalSize,
    ) -> Result<Self, String> {
        let pair = native_pty_system()
            .openpty(pty_size(size))
            .map_err(|error| format!("no pseudo-terminal: {error}"))?;
        let mut command = portable_pty::CommandBuilder::new(program);
        command.args(args);
        for (name, value) in env {
            command.env(name, value);
        }
        if let Ok(home) = std::env::current_dir() {
            command.cwd(home);
        }
        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| format!("{} could not start: {error}", program.display()))?;
        // The program holds the other end; this side only keeps the master.
        drop(pair.slave);
        let killer = child.clone_killer();
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| error.to_string())?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| error.to_string())?;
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
        std::thread::spawn(move || {
            let code = child.wait().ok().map(|status| status.exit_code());
            let _ = ended.send(code);
        });
        Ok(Self {
            master: pair.master,
            writer,
            killer,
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
        let _ = self.killer.kill();
        // The reader thread stops at its next read instead of waiting on a full channel, and
        // reads on until the pseudo-terminal closes: ConPTY's close waits for that.
        self.output.close();
        while self.output.try_recv().is_ok() {}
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

/// Whether `bytes` holds a terminal's cursor-position query (`ESC[6n`, a DSR).
pub(crate) fn asks_for_the_cursor(bytes: &[u8]) -> bool {
    bytes.windows(4).any(|window| window == b"\x1b[6n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_query_is_found_in_what_conpty_sends_first() {
        assert!(asks_for_the_cursor(b"\x1b[6n"));
        assert!(asks_for_the_cursor(b"abc\x1b[6n\x1b[?9001h"));
        assert!(!asks_for_the_cursor(b"\x1b[6"));
        assert!(!asks_for_the_cursor(b"\x1b[5n"));
    }
}
