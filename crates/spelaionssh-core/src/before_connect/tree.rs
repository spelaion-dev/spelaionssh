//! A program that runs before a connection opens and everything it starts, stopped together: at
//! its time limit, or when the person cancels. Killing only the program would leave a client it
//! started trying to connect.
//!
//! On Unix it leads a session of its own, and with it a process group, which is killed. A new
//! session has no terminal: a program that asks there for a password (`sudo`) ends at once, instead
//! of waiting, out of sight, on the terminal the app was started from. On Windows it is in a job
//! object from before it runs, and closing the job ends every process in it. **Nothing is stopped
//! by a number that may be another program's by then**: a group is killed only while its leader has
//! not been collected.
//!
//! **What it set apart from itself on purpose is not stopped**: what left the group (`setsid`), or
//! asked Windows to be out of the job (`CREATE_BREAKAWAY_FROM_JOB`), as what starts a service does.
//! Windows would refuse it unless the job says otherwise, and the program would fail for it.
//!
//! Once it ends by itself, well or not, nothing more is stopped: a client that goes on running in
//! the background is what most of them are for.

use std::fs::File;
use std::io;
use std::process::ExitStatus;
use std::time::Duration;

use process_wrap::tokio::ChildWrapper;
use tokio::process::Command;

/// How long what was stopped is given to be gone.
const STOP_WAIT: Duration = Duration::from_secs(5);

/// How often a group that was killed is looked at.
#[cfg(unix)]
const LOOK_AGAIN: Duration = Duration::from_millis(20);

/// Why a program did not start.
#[derive(Debug)]
pub(super) enum NotStarted {
    /// The system did not start it.
    System(io::Error),
    /// It could not be held together with what it would start, so it was not let run.
    #[cfg(windows)]
    NotHeld(io::Error),
}

/// A started program with all it starts. Dropped before the program ends, all of it is stopped.
pub(super) struct Tree {
    child: Box<dyn ChildWrapper>,
    /// Ends every process in it when closed. `None` once closed, or left.
    #[cfg(windows)]
    job: Option<win32job::Job>,
}

impl Tree {
    /// Starts `command`, with no window of its own.
    pub(super) fn start(mut command: Command) -> Result<Self, NotStarted> {
        command.kill_on_drop(true);
        #[cfg(unix)]
        {
            use process_wrap::tokio::{CommandWrap, ProcessSession};

            let child = CommandWrap::from(command)
                .wrap(ProcessSession)
                .spawn()
                .map_err(NotStarted::System)?;
            // The program alone: the wrapper around it would also wait for what it leaves running.
            let child = child.into_inner();
            Ok(Self { child })
        }
        #[cfg(windows)]
        {
            const CREATE_SUSPENDED: u32 = 0x0000_0004;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            // It does not run yet: one that did could start a process the job does not have.
            command.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
            let child = command.spawn().map_err(NotStarted::System)?;
            // On an error the program, which never ran, is killed with its child, dropped here.
            let job = held(&child).map_err(NotStarted::NotHeld)?;
            Ok(Self {
                child: Box::new(child),
                job: Some(job),
            })
        }
    }

    /// Its outputs, to be read apart.
    pub(super) fn outputs(&mut self) -> Vec<File> {
        let stdout = self.child.stdout().take().map(|output| {
            #[cfg(unix)]
            return output.into_owned_fd();
            #[cfg(windows)]
            output.into_owned_handle()
        });
        let stderr = self.child.stderr().take().map(|output| {
            #[cfg(unix)]
            return output.into_owned_fd();
            #[cfg(windows)]
            output.into_owned_handle()
        });
        [stdout, stderr]
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(File::from)
            .collect()
    }

    /// Waits until the program ends by itself. What it left running stays from then on.
    pub(super) async fn ended(&mut self) -> io::Result<ExitStatus> {
        let status = self.child.wait().await?;
        #[cfg(windows)]
        if let Some(job) = self.job.take() {
            // What it left is still in the job, closed or not, so it may set others apart too.
            let mut no_limit = win32job::ExtendedLimitInfo::new();
            no_limit.limit_breakaway_ok();
            if job.set_extended_limit_info(&no_limit).is_err() {
                // Closing it would end what the program left: it stays open while the app runs.
                std::mem::forget(job);
            }
        }
        Ok(status)
    }

    /// Stops the program and all it started, but what it set apart from itself. Whether all the rest
    /// is known to be gone: one that runs as another user (`sudo`) is not ours to stop.
    pub(super) async fn stop(&mut self) -> bool {
        #[cfg(unix)]
        let group = self.group();
        self.kill();
        let gone = async {
            if self.child.wait().await.is_err() {
                return false;
            }
            #[cfg(unix)]
            if let Some(group) = group {
                // Only looked at: its leader is collected, so its number is not ours any more.
                while rustix::process::test_kill_process_group(group)
                    != Err(rustix::io::Errno::SRCH)
                {
                    tokio::time::sleep(LOOK_AGAIN).await;
                }
            }
            true
        };
        tokio::time::timeout(STOP_WAIT, gone).await.unwrap_or(false)
    }

    /// The program's group while it is still its own: none once the program was collected.
    #[cfg(unix)]
    fn group(&self) -> Option<rustix::process::Pid> {
        self.child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(rustix::process::Pid::from_raw)
    }

    fn kill(&mut self) {
        #[cfg(unix)]
        if let Some(group) = self.group() {
            // Gone already, or not ours to stop: what is left is looked at by `stop`.
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        #[cfg(windows)]
        drop(self.job.take());
        let _ = self.child.start_kill();
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Puts `child`, not running yet, in a job that ends all of its processes when closed, and lets it
/// run. A process that asks to be out of the job is.
#[cfg(windows)]
fn held(child: &tokio::process::Child) -> io::Result<win32job::Job> {
    use std::os::windows::io::AsRawHandle;

    let mut ends_with_it = win32job::ExtendedLimitInfo::new();
    ends_with_it.limit_kill_on_job_close().limit_breakaway_ok();
    let job = win32job::Job::create_with_limit_info(&ends_with_it).map_err(io::Error::other)?;
    let program = child
        .process_handle()
        .ok_or_else(|| io::Error::other("the program ended before it ran"))?;
    // A handle is an address-sized value; the job only passes it to Windows.
    job.assign_process(program.as_raw_handle() as isize)
        .map_err(io::Error::other)?;
    process_wrap::tokio::resume_process(program)?;
    Ok(job)
}
