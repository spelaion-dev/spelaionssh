//! The person's tool that runs before a session connects (ADR-018, CONN-8, SSH-129).
//!
//! A server's `before_connect` names one of the person's own tools (`ssh/tools.toml`), never a
//! program and never one the app brings. The session's actor runs it as the first stage of
//! connecting ([`crate::session::ConnectStage::BeforeConnect`]): to its end, within its time
//! limit, from its list of arguments, never a shell line. If it fails, runs out of time or
//! cannot start, the connection does not start. Its output is shown in the session's terminal,
//! and never written to the session's log.
//!
//! No secret is handed to it: its placeholders are the server's name, host, port, user and
//! tags, as for any tool. It runs only for a session the person opened: an agent's call to
//! such a server is refused ([`crate::agents`]).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use spelaionssh_config::{ResolvedConnection, ResolvedEndpoint, ToolDefinition};
use tokio::io::AsyncReadExt;

use crate::session::{BeforeConnectProblem, FailureKind};
use crate::tools::{ToolValues, tool_arguments};

/// The most of its output that is kept to show: the rest is dropped, and the terminal says so.
pub(crate) const OUTPUT_KEPT: usize = 64 * 1024;

/// How long its output is still read once it has exited: a program it left running may hold
/// its output open.
const AFTER_EXIT: Duration = Duration::from_millis(500);

/// How the tool ran: its output, and whether the connection may start.
pub(crate) struct Ran {
    pub(crate) output: Vec<u8>,
    /// More than [`OUTPUT_KEPT`] came.
    pub(crate) truncated: bool,
    /// `Err` with why the connection does not start.
    pub(crate) result: Result<(), BeforeConnectProblem>,
}

/// The values its placeholders take: the server's own, never a secret.
pub(crate) fn values_of(connection: &ResolvedConnection) -> ToolValues {
    let (host, port, user) = match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => (server.host.clone(), server.port, server.user.clone()),
        ResolvedEndpoint::Telnet { host, port } => (host.clone(), *port, String::new()),
    };
    ToolValues {
        name: connection.name.clone(),
        host,
        port: Some(port),
        user,
        tags: Vec::new(),
        scheme: spelaionssh_config::ToolScheme::Http,
        path: "/".into(),
    }
}

/// Runs the tool to its end, within its time limit. Dropping the future kills it.
pub(crate) async fn run(definition: &ToolDefinition, values: &ToolValues) -> Ran {
    let failed = |detail: String| Ran {
        output: Vec::new(),
        truncated: false,
        result: Err(BeforeConnectProblem::NotStarted { detail }),
    };
    let program = match crate::tools::find_program(&definition.program) {
        Ok(program) => program,
        Err(detail) => return failed(detail),
    };
    let arguments = match tool_arguments(&definition.args, values) {
        Ok(arguments) => arguments,
        Err(detail) => return failed(detail),
    };
    let mut command = tokio::process::Command::new(&program);
    command
        .args(&arguments)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    // Its output is shown in the terminal: no console window of its own.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return failed(format!("{}: {error}", program.display())),
    };
    let kept = Arc::new(Mutex::new(Kept::default()));
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(tokio::spawn(read_into(stdout, kept.clone())));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(tokio::spawn(read_into(stderr, kept.clone())));
    }
    let limit = Duration::from_secs(u64::from(definition.time_limit));
    let result = match tokio::time::timeout(limit, child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(match status.code() {
            Some(code) => BeforeConnectProblem::Exited { code },
            None => BeforeConnectProblem::Ended,
        }),
        Ok(Err(error)) => Err(BeforeConnectProblem::NotStarted {
            detail: error.to_string(),
        }),
        Err(_) => {
            let _ = child.kill().await;
            Err(BeforeConnectProblem::TimedOut {
                seconds: definition.time_limit,
            })
        }
    };
    let _ = tokio::time::timeout(AFTER_EXIT, async {
        for reader in &mut readers {
            let _ = reader.await;
        }
    })
    .await;
    for reader in &readers {
        reader.abort();
    }
    let kept = std::mem::take(&mut *kept.lock().unwrap_or_else(PoisonError::into_inner));
    Ran {
        output: kept.bytes,
        truncated: kept.truncated,
        result,
    }
}

/// A failure of the before-connect stage in English, for the session's `message` (the window
/// words it from its kind).
pub(crate) fn failure_message(kind: &FailureKind) -> String {
    let FailureKind::BeforeConnect { tool, problem } = kind else {
        return "the team folder asked to run one of your tools before connecting, and it was \
                not let: the connection did not start"
            .into();
    };
    let why = match problem {
        BeforeConnectProblem::NotDefined => {
            "is not one of yours: define it in your ssh/tools.toml (a tool the app brings never \
             runs before connecting)"
                .to_owned()
        }
        BeforeConnectProblem::Exited { code } => format!("ended with exit status {code}"),
        BeforeConnectProblem::Ended => "was ended by a signal".to_owned(),
        BeforeConnectProblem::TimedOut { seconds } => {
            format!("did not end within {seconds} s, and was stopped")
        }
        BeforeConnectProblem::NotStarted { detail } => format!("could not start: {detail}"),
        BeforeConnectProblem::AnswerNotKept { detail } => {
            format!("was allowed, and the answer could not be kept: {detail}")
        }
        BeforeConnectProblem::AnswersUnreadable { detail } => {
            format!("cannot be checked: your answers to team folders do not load: {detail}")
        }
    };
    format!("the tool `{tool}` that runs before connecting {why}: the connection did not start")
}

#[derive(Default)]
struct Kept {
    bytes: Vec<u8>,
    truncated: bool,
}

async fn read_into(mut from: impl tokio::io::AsyncRead + Unpin, kept: Arc<Mutex<Kept>>) {
    let mut buffer = [0u8; 4096];
    while let Ok(read) = from.read(&mut buffer).await {
        if read == 0 {
            break;
        }
        let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
        let room = OUTPUT_KEPT.saturating_sub(kept.bytes.len());
        if read > room {
            kept.truncated = true;
        }
        kept.bytes.extend_from_slice(&buffer[..read.min(room)]);
    }
}

/// The tool's output as the terminal shows it: UTF-8 (anything else replaced), each line ended
/// with `\r\n`, and a last line that says what was dropped.
pub(crate) fn for_the_terminal(ran: &Ran) -> Vec<u8> {
    let text = String::from_utf8_lossy(&ran.output);
    let mut out = String::with_capacity(text.len() + 64);
    let mut previous = '\0';
    for c in text.chars() {
        if c == '\n' && previous != '\r' {
            out.push('\r');
        }
        out.push(c);
        previous = c;
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str("\r\n");
    }
    if ran.truncated {
        out.push_str(&format!(
            "[only the first {} KiB of its output are shown]\r\n",
            OUTPUT_KEPT / 1024
        ));
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_output_ends_each_line_for_the_terminal() {
        let ran = Ran {
            output: b"one\ntwo\r\nthree".to_vec(),
            truncated: false,
            result: Ok(()),
        };
        assert_eq!(for_the_terminal(&ran), b"one\r\ntwo\r\nthree\r\n");
        let ran = Ran {
            output: b"x\n".to_vec(),
            truncated: true,
            result: Ok(()),
        };
        let shown = String::from_utf8(for_the_terminal(&ran)).unwrap();
        assert!(shown.starts_with("x\r\n["), "{shown}");
        assert!(shown.contains("64 KiB"), "{shown}");
        let ran = Ran {
            output: Vec::new(),
            truncated: false,
            result: Ok(()),
        };
        assert!(for_the_terminal(&ran).is_empty());
    }
}
