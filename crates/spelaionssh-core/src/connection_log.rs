//! A session's connection log (TERM-12, SSH-156): what each hop of its route did, as the
//! transport told it (`spelaion_transport::LogEvent`, which can hold no secret), what the core
//! did with the connection, and why the session stopped. Kept in memory for the session's
//! life, and written to a file only when the person asks (the adapter's).

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use spelaion_transport::LogEvent;

use crate::core::CoreRef;
use crate::event::CoreEvent;
use crate::session::{DisconnectReason, FailureKind, SecretFailure, SessionId, SessionState};

/// One line of the log.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LogLine {
    /// Milliseconds since the session opened.
    pub elapsed_ms: u64,
    pub text: String,
}

impl fmt::Display for LogLine {
    /// `+1.234s  hop 1: reaching …`: what the panel shows, and what a saved file holds.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "+{}.{:03}s  {}",
            self.elapsed_ms / 1000,
            self.elapsed_ms % 1000,
            self.text
        )
    }
}

/// A session's lines, shared by its actor (which writes them) and the core (which lists them).
pub(crate) type Lines = Arc<Mutex<Vec<LogLine>>>;

/// Writes a session's log and tells every window of each line.
#[derive(Clone)]
pub(crate) struct Recorder {
    session: SessionId,
    started: Instant,
    lines: Lines,
    core: CoreRef,
}

impl Recorder {
    pub(crate) fn new(session: SessionId, lines: Lines, core: CoreRef) -> Self {
        Self {
            session,
            started: Instant::now(),
            lines,
            core,
        }
    }

    /// Adds `text` to the log.
    pub(crate) fn line(&self, text: String) {
        let line = LogLine {
            elapsed_ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            text,
        };
        self.lines
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(line.clone());
        if let Some(core) = self.core.upgrade() {
            core.changed(CoreEvent::SessionLog {
                session: self.session,
                line,
            });
        }
    }

    /// What the transport tells while this session connects. A connection outlives the session
    /// that opened it and serves others (ADR-021): once `stop` is called its later events (the
    /// channels of other sessions) are no longer this session's.
    pub(crate) fn transport(&self) -> (impl Fn(LogEvent) + Send + Sync + 'static, Arc<AtomicBool>) {
        let recording = Arc::new(AtomicBool::new(true));
        let this = self.clone();
        let on = recording.clone();
        let sink = move |event: LogEvent| {
            if on.load(Ordering::Relaxed) {
                this.line(event.to_string());
            }
        };
        (sink, recording)
    }

    /// Why a life of the session stopped.
    pub(crate) fn stopped(&self, state: &SessionState) {
        let text = match state {
            SessionState::Failed { failure } => match &failure.kind {
                // A password helper can print credentials on stderr. Only its typed
                // status belongs in an exportable log or a SessionLog event.
                FailureKind::Secrets {
                    problem:
                        SecretFailure::Program {
                            whose,
                            program,
                            how,
                            ..
                        },
                } => format!("not connected: {whose}: the password's {program} failed: {how}"),
                // Every other kind, named: a new one that carries a program's output has to be
                // weighed here before it can reach the log.
                FailureKind::Secrets {
                    problem: SecretFailure::Keychain { .. } | SecretFailure::Env { .. },
                }
                | FailureKind::HostKeyChanged { .. }
                | FailureKind::HostKeyRevoked { .. }
                | FailureKind::HybridHostKeyMissing { .. }
                | FailureKind::HostKeyRejected { .. }
                | FailureKind::Authentication { .. }
                | FailureKind::Unreachable { .. }
                | FailureKind::Timeout { .. }
                | FailureKind::Proxy { .. }
                | FailureKind::SessionRefused { .. }
                | FailureKind::Cancelled
                | FailureKind::BeforeConnect { .. }
                // Without what the program wrote, which is only shown.
                | FailureKind::ProfileProgram { .. }
                | FailureKind::SavedContainer { .. }
                | FailureKind::NotForwarded { .. }
                | FailureKind::UnknownEncoding { .. }
                | FailureKind::SecretsStopped
                | FailureKind::NoTerminal { .. }
                | FailureKind::ProgramDidNotStart { .. }
                | FailureKind::Hop { .. }
                | FailureKind::Route { .. }
                | FailureKind::Connect { .. }
                | FailureKind::CoreClosing
                | FailureKind::UpdateInstalling
                | FailureKind::Other { .. } => format!("not connected: {}", failure.message),
            },
            SessionState::Disconnected {
                reason: DisconnectReason::Ended { exit_status },
            } => match exit_status {
                Some(status) => format!("the session ended (exit status {status})"),
                None => "the session ended".to_owned(),
            },
            SessionState::Disconnected {
                reason: DisconnectReason::ContainerEnded { exit_status },
            } => match exit_status {
                Some(status) => format!("the container stopped (exit status {status})"),
                None => "the container stopped".to_owned(),
            },
            SessionState::Disconnected {
                reason: DisconnectReason::Lost { message },
            } => format!("the connection was lost: {message}"),
            SessionState::Connecting { .. } | SessionState::Connected | SessionState::Closed => {
                return;
            }
        };
        self.line(text);
    }
}

/// Stops recording what a connection tells.
pub(crate) fn stop(recording: &AtomicBool) {
    recording.store(false, Ordering::Relaxed);
}
