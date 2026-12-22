//! Ending the shell of a container's or a pod's session when the person closes it (SSH-349).
//!
//! An SSH server hangs up the terminal of a session that is closed, and its shell ends. An
//! engine does not: once `docker exec -it` is gone, what it started goes on in the container
//! with nobody at its terminal, until the container stops. So the shell starts with a mark in
//! its environment ([`SHELL_BODY`]), and closing the session runs [`END_BODY`] in the container,
//! which finds the marked shell and sends it the signal a terminal that closes sends (HUP). The
//! shell then does with what it started what it does over SSH.
//!
//! The mark is a number of the session's life ([`ShellMark`]) and the shell's own process id,
//! which stays when the script becomes the shell. Everything the shell starts inherits the mark
//! but has another id, so a `tmux` server or a program left with `setsid` is never taken for it,
//! and what a process of the container writes in its own mark can end only that process.
//!
//! Only what the engine's client runs with [`crate::containers::ContainerSession::Shell`] is
//! ended this way: followed logs run on the host, and end with their channel. With the
//! connection lost, or the app killed, nothing can be sent and the shell stays.

use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::timeout;

use crate::connection_log::Recorder;
use crate::core::Core;
use crate::routes::{Lease, OwnConnection};
use crate::session::SessionId;

/// The script a shell session runs in the container: marked with its first argument and its own
/// process id, it becomes the first of `bash` and `sh` the container has. One argument of
/// `sh -c`; on a host, between single quotes. No backslash and no `!`, so every login shell reads
/// it alike (ADR-022).
pub(crate) const SHELL_BODY: &str = "export SPELAION_SESSION=$1.$$.; \
     if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi";

/// The script that ends the shell marked with its first argument, and says [`ENDED`] when there
/// was one. Only what every `sh` has built in: a small image has no `grep` nor `tr`. A process's
/// environment is read line by line, since a variable may hold several.
pub(crate) const END_BODY: &str = "for p in /proc/[0-9]*; do n=${p#/proc/}; \
     while IFS= read -r l || [ -n \"$l\" ]; do \
     case $l in *SPELAION_SESSION=$1.$n.*) kill -HUP $n && echo ended; break;; esac; \
     done 2>/dev/null <$p/environ; done";

/// What [`END_BODY`] prints for the shell it ended.
const ENDED: &str = "ended";

/// How long ending a shell may hold its host's connection, which closes after its last session.
const END_WITHIN: Duration = Duration::from_secs(5);

/// How long after an ending that found no shell it is asked for again.
const ASK_AGAIN_AFTER: Duration = Duration::from_millis(250);

/// The number of one life of a session's shell, written by the core and never taken from text.
/// It tells one shell from another, those of other runs of the app too; it is no secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShellMark(u64);

impl ShellMark {
    pub(crate) fn new() -> Self {
        static MADE: AtomicU64 = AtomicU64::new(0);
        // Seeded by the system's randomness.
        Self(RandomState::new().hash_one(MADE.fetch_add(1, Ordering::Relaxed)))
    }

    #[cfg(test)]
    pub(crate) fn of(number: u64) -> Self {
        Self(number)
    }
}

impl std::fmt::Display for ShellMark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// `sh` running `body` with `mark`, as the end of a command for a host: its login shell reads it.
pub(crate) fn on_host(body: &str, mark: ShellMark) -> String {
    format!("sh -c '{body}' sh {mark}")
}

/// `sh` running `body`, as a list no shell reads, for this machine's engine. The mark's number
/// is the argument after it, which the session adds for each of its lives.
pub(crate) fn as_arguments(body: &str) -> [String; 4] {
    ["sh".into(), "-c".into(), body.into(), "sh".into()]
}

/// The sessions with a shell in a container that nothing has ended yet, those being ended
/// included: what quitting the app waits for.
#[derive(Clone)]
pub(crate) struct ContainerShells(Arc<watch::Sender<HashSet<SessionId>>>);

impl Default for ContainerShells {
    fn default() -> Self {
        Self(Arc::new(watch::channel(HashSet::new()).0))
    }
}

impl ContainerShells {
    /// `session`'s shell starts. Drop what this returns once it ended.
    pub(crate) fn starts(&self, session: SessionId) -> OpenShell {
        self.0.send_modify(|open| {
            open.insert(session);
        });
        OpenShell {
            shells: self.clone(),
            session,
        }
    }

    /// Closes the sessions that have one, all at once, and waits for their shells to end, for
    /// at most `limit`.
    pub(crate) async fn end_all(&self, core: &Core, limit: Duration) {
        let mut shells = self.0.subscribe();
        // Copied first: what is borrowed is locked, and closing a session changes it.
        let open: Vec<SessionId> = shells.borrow().iter().copied().collect();
        for session in open {
            core.close(session);
        }
        let _ = timeout(limit, shells.wait_for(HashSet::is_empty)).await;
    }
}

pub(crate) struct OpenShell {
    shells: ContainerShells,
    session: SessionId,
}

impl Drop for OpenShell {
    fn drop(&mut self) {
        self.shells.0.send_modify(|open| {
            open.remove(&self.session);
        });
    }
}

/// Runs `command`, which ends the shell of a session just closed, on a channel of its host's
/// connection. That connection stays until it is done, for at most [`END_WITHIN`]; nothing
/// waits for it, no connection is opened and nobody is asked anything.
pub(crate) fn end_on_host(
    connection: OwnConnection,
    lease: Lease,
    command: String,
    open: OpenShell,
    log: Recorder,
) {
    tokio::spawn(async move {
        until_ended(Ending::OnHost(&connection, &command), &log).await;
        drop((lease, open));
    });
}

/// Runs `program`, this machine's engine, with `args`, which end the shell of a session just
/// closed. Nothing waits for it, and it is stopped after [`END_WITHIN`].
pub(crate) fn end_locally(
    program: &Path,
    args: Vec<String>,
    env: &[(String, String)],
    open: OpenShell,
    log: Recorder,
) {
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .envs(env.iter().map(|(name, value)| (name, value)))
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true);
    // On Windows, the engine runs without a console window of its own flashing up.
    #[cfg(windows)]
    command.creation_flags(crate::containers::CREATE_NO_WINDOW);
    tokio::spawn(async move {
        until_ended(Ending::Here(&mut command), &log).await;
        drop(open);
    });
}

/// What runs [`END_BODY`] in the container.
enum Ending<'a> {
    /// A command, on a channel of its host's connection.
    OnHost(&'a OwnConnection, &'a str),
    /// This machine's engine.
    Here(&'a mut tokio::process::Command),
}

impl Ending<'_> {
    /// Runs it once: whether it ended the shell.
    async fn run(&mut self) -> bool {
        let printed = match self {
            Ending::OnHost(connection, command) => {
                crate::containers::exec_within(connection, command, END_WITHIN)
                    .await
                    .map(|ran| ran.stdout)
            }
            Ending::Here(command) => command.output().await.ok().map(|ran| ran.stdout),
        };
        printed.is_some_and(|out| String::from_utf8_lossy(&out).contains(ENDED))
    }
}

/// Asks for the shell to be ended until one was, for at most [`END_WITHIN`]. That none was found
/// is no answer: closed as it opens, the engine may have the shell's command and start it only
/// after the ending looked for it.
async fn until_ended(mut ending: Ending<'_>, log: &Recorder) {
    let asking = async {
        while !ending.run().await {
            tokio::time::sleep(ASK_AGAIN_AFTER).await;
        }
    };
    log.line(
        match timeout(END_WITHIN, asking).await {
            Ok(()) => "its shell in the container was ended",
            Err(_) => "its shell in the container could not be ended, or had ended already",
        }
        .into(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_read_alike_in_every_login_shell() {
        for body in [SHELL_BODY, END_BODY] {
            assert!(!body.contains(['\\', '!', '\'', '\n']), "{body}");
        }
        assert_eq!(on_host("echo $1", ShellMark::of(7)), "sh -c 'echo $1' sh 7");
    }

    /// A process with `env`, that sleeps with the mark `mark` its script gives it. Ended with
    /// the test.
    #[cfg(target_os = "linux")]
    fn marked(mark: &str, env: &[(&str, &str)]) -> tokio::process::Child {
        tokio::process::Command::new("sh")
            .args([
                "-c",
                "export SPELAION_SESSION=$1; exec sleep 60",
                "sh",
                mark,
            ])
            .envs(env.iter().copied())
            .kill_on_drop(true)
            .spawn()
            .expect("sh runs")
    }

    /// The end script against processes that try to be taken for the session's shell, or to have
    /// another one ended: only the process that the mark names is.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn only_the_shell_that_carries_its_own_mark_is_ended() {
        use std::process::Stdio;
        let command = |shell: &str| {
            let mut words = shell.split(' ');
            let mut command = tokio::process::Command::new(words.next().unwrap());
            command.args(words);
            command
        };
        let mut tried = 0;
        // Those of a small image, of Debian's and of most others, where this machine has them.
        for shell in ["sh", "dash", "bash", "busybox sh"] {
            let known = command(shell).args(["-c", "exit 0"]).status().await;
            if !known.is_ok_and(|status| status.success()) {
                continue;
            }
            tried += 1;
            // The session's: its script's own id in the mark, with variables of several lines
            // before and after it, and one without an end of line.
            let session = |mark: u64| {
                tokio::process::Command::new("sh")
                    .args(["-c", "export SPELAION_SESSION=$1.$$.; exec sleep 60", "sh"])
                    .arg(mark.to_string())
                    .envs([("A", "one\n\ntwo \\ three\n"), ("ZZ", "\nlast")])
                    .kill_on_drop(true)
                    .spawn()
                    .expect("sh runs")
            };
            let mut mine = session(881);
            let id = mine.id().unwrap();
            let mut others = [
                session(882),
                // Numbers that only begin or end as this one.
                session(8810),
                session(1881),
                // The session's own mark, copied: what the shell starts inherits it.
                marked(&format!("881.{id}."), &[]),
                // One that names a process that is not its own.
                marked("881.1.", &[]),
                marked(&format!("881.{}.", std::process::id()), &[]),
                // Text for the script to run or to match, were it read as such.
                marked("881.*.", &[]),
                marked("881.$n.", &[("X", "`kill 1`$(kill 1);kill 1")]),
            ];
            // Until each has become the program it carries on as.
            tokio::time::sleep(Duration::from_millis(300)).await;
            let ran = command(shell)
                .args(["-c", END_BODY, "sh", "881"])
                .stderr(Stdio::piped())
                .output()
                .await
                .expect("runs");
            assert_eq!(String::from_utf8_lossy(&ran.stdout), "ended\n", "{shell}");
            let ended = timeout(Duration::from_secs(5), mine.wait()).await;
            assert!(ended.is_ok(), "{shell}: it goes on");
            for (index, other) in others.iter_mut().enumerate() {
                assert!(other.try_wait().unwrap().is_none(), "{shell}: {index}");
            }
            // Asked again, it finds none.
            let again = command(shell).args(["-c", END_BODY, "sh", "881"]).output();
            assert_eq!(again.await.expect("runs").stdout, b"", "{shell}");
        }
        assert!(tried > 0);
    }

    #[test]
    fn no_two_lives_share_a_mark() {
        let marks: HashSet<u64> = (0..1000).map(|_| ShellMark::new().0).collect();
        assert_eq!(marks.len(), 1000);
    }

    #[test]
    fn a_shell_counts_as_open_until_it_was_ended() {
        let shells = ContainerShells::default();
        let (one, two) = (shells.starts(SessionId(1)), shells.starts(SessionId(2)));
        drop(one);
        assert_eq!(*shells.0.borrow(), HashSet::from([SessionId(2)]));
        drop(two);
        assert!(shells.0.borrow().is_empty());
    }
}
