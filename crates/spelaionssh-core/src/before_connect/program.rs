//! Runs one program to its end before a connection opens, for the server's tool (ADR-018) and the
//! network profile's program (ADR-046) alike: from a list of arguments, never a shell line, with
//! no window and no input, and within its time limit.

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::oneshot;

use super::tree::{NotStarted, Tree};
use crate::session::BeforeConnectProblem;

/// The most of its output that is kept to show: the rest is dropped, and the terminal says so.
pub(crate) const OUTPUT_KEPT: usize = 64 * 1024;

/// How long its output is still waited for once it has ended: a program it left running may hold
/// its output open.
const AFTER_EXIT: Duration = Duration::from_millis(500);

/// What to run.
pub(super) struct Launch {
    /// Where it is, already found.
    pub(super) program: PathBuf,
    pub(super) args: Vec<String>,
    /// The folder it starts in; `None` for the app's.
    pub(super) folder: Option<PathBuf>,
    /// In seconds.
    pub(super) time_limit: u32,
}

/// How a program ran: its output, and whether the connection may start.
#[derive(Clone)]
pub(crate) struct Ran {
    pub(crate) output: Vec<u8>,
    /// More than [`OUTPUT_KEPT`] came.
    pub(crate) truncated: bool,
    /// `Err` with why the connection does not start.
    pub(crate) result: Result<(), BeforeConnectProblem>,
}

/// Its output's length, never what it says: a program may print a password.
impl std::fmt::Debug for Ran {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ran")
            .field("output", &self.output.len())
            .field("truncated", &self.truncated)
            .field("result", &self.result)
            .finish()
    }
}

impl Ran {
    /// It never started.
    pub(super) fn not_run(problem: BeforeConnectProblem) -> Self {
        Self {
            output: Vec::new(),
            truncated: false,
            result: Err(problem),
        }
    }
}

/// Runs it to its end, within its time limit. Dropping the future stops it with all it started, as
/// the limit does.
pub(super) async fn run(launch: Launch) -> Ran {
    let mut command = tokio::process::Command::new(&launch.program);
    command
        .args(&launch.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(folder) = &launch.folder {
        command.current_dir(folder);
    }
    let mut tree = match Tree::start(&mut command) {
        Ok(tree) => tree,
        Err(NotStarted::System(error)) => {
            return Ran::not_run(BeforeConnectProblem::DidNotStart {
                program: launch.program.display().to_string(),
                detail: error.to_string(),
            });
        }
        #[cfg(windows)]
        Err(NotStarted::NotHeld(error)) => {
            return Ran::not_run(BeforeConnectProblem::NotHeld {
                detail: error.to_string(),
            });
        }
    };
    let kept = Arc::new(Mutex::new(Kept::default()));
    let reading: Vec<oneshot::Receiver<()>> = tree
        .outputs()
        .into_iter()
        .map(|output| read_apart(output, kept.clone()))
        .collect();
    let limit = Duration::from_secs(launch.time_limit.into());
    let seconds = launch.time_limit;
    let result = match tokio::time::timeout(limit, tree.ended()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(match status.code() {
            Some(code) => BeforeConnectProblem::Exited { code },
            None => BeforeConnectProblem::Ended,
        }),
        Ok(Err(error)) => Err(BeforeConnectProblem::NotStarted {
            detail: error.to_string(),
        }),
        Err(_) => Err(match tree.stop().await {
            true => BeforeConnectProblem::TimedOut { seconds },
            false => BeforeConnectProblem::NotStopped { seconds },
        }),
    };
    let _ = tokio::time::timeout(AFTER_EXIT, async {
        for output in reading {
            let _ = output.await;
        }
    })
    .await;
    let kept = std::mem::take(&mut *kept.lock().unwrap_or_else(PoisonError::into_inner));
    Ran {
        output: kept.bytes,
        truncated: kept.truncated,
        result,
    }
}

#[derive(Default)]
struct Kept {
    bytes: Vec<u8>,
    truncated: bool,
}

/// Reads one output until it closes, keeping its start; what it gives ends then.
///
/// It goes on being read, and dropped, for as long as something the program left running holds it:
/// that one is never blocked, nor ended by a closed output. On a thread of its own, since a
/// runtime waits for its blocking reads when it ends, and the app would not close while one lasts.
fn read_apart(mut output: File, kept: Arc<Mutex<Kept>>) -> oneshot::Receiver<()> {
    let (ended, reading) = oneshot::channel();
    let read = move || {
        let mut buffer = [0u8; 4096];
        loop {
            match output.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                    let room = OUTPUT_KEPT.saturating_sub(kept.bytes.len());
                    kept.truncated |= read > room;
                    kept.bytes.extend_from_slice(&buffer[..read.min(room)]);
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        drop(ended);
    };
    // Without a thread nothing of it is shown, and the program still runs.
    let _ = std::thread::Builder::new()
        .name("before-connect-output".into())
        .spawn(read);
    reading
}
