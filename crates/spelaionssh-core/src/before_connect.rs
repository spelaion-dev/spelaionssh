//! What runs before a server's route connects: the person's tool that the server names (ADR-018,
//! CONN-8, SSH-129, SSH-180), here, and the program of the person's network profile (ADR-046), in
//! [`profile`]. Both are started by [`program`], and by nothing else.
//!
//! A server's `before_connect` names one of the person's own tools (`ssh/tools.toml`), never a
//! program and never one the app brings. It runs to its end, within its time limit, from its
//! list of arguments, never a shell line. If it fails, runs out of time or cannot start, the
//! connection does not start.
//!
//! - A terminal session runs it as the first stage of connecting
//!   ([`crate::session::ConnectStage::BeforeConnect`]) when its route has no connection up,
//!   and shows its output in the terminal, never in the session's log.
//! - The explorer, transfers and forwards run it in the route's actor
//!   ([`crate::routes`]) before each connection of the route opens: a route already up does
//!   not run it again. A tool started on the server ([`crate::tools`]) runs it before its own
//!   route opens. Their output is shown with their error when it stops them.
//!
//! No secret is handed to it: its placeholders are the server's name, host, port, user and
//! tags, as for any tool. It runs only for something the person started: an agent's call to
//! such a server is refused ([`crate::agents`]), and the app's own work does not open such a
//! route. A team folder's first ask for a given tool is put to the person, and only a yes is
//! kept, in their own folder.

use std::path::Path;

use spelaion_transport::Interaction;
use spelaionssh_config::{ResolvedConnection, ResolvedEndpoint, ToolDefinition};

pub(crate) use self::profile::{Asked, ProfilePrograms, only_when_started};
use self::program::Launch;
pub(crate) use self::program::{OUTPUT_KEPT, Ran};
use crate::said::Said;
use crate::session::{BeforeConnectProblem, FailureKind};
use crate::tools::{ToolValues, tool_arguments};

mod profile;
mod program;
mod tree;

/// The most of its output an error shown as text carries (a forward's row, the explorer's
/// message): its last lines, the ones that say why.
const OUTPUT_IN_A_MESSAGE: usize = 2 * 1024;

/// Why the tool stopped a connection: as a session's failure kind, with how it ran when it did.
#[derive(Debug)]
pub(crate) struct Stopped {
    pub(crate) kind: FailureKind,
    /// `None` when it never started: not defined, not let by the person, the answers unread.
    pub(crate) ran: Option<Ran>,
}

impl Stopped {
    /// In English, and with the last of the tool's output: for an action that shows its error
    /// as text (the explorer, a transfer, a forward, a tool).
    pub(crate) fn described(&self) -> Said {
        let message = failure_message(&self.kind);
        match self.tail() {
            None => message.into(),
            Some((said, tail)) => Said::then(format!("{message}; {said}:\n"), &tail),
        }
    }

    /// The last of what it printed, when it ran and printed something (SSH-236): its own
    /// words, for the window to show after its sentence.
    pub(crate) fn output_tail(&self) -> Option<Said> {
        self.tail().map(|(_, tail)| Said::by_a_program(tail))
    }

    /// How much of its output is shown, and that output's end.
    fn tail(&self) -> Option<(&'static str, String)> {
        let ran = self.ran.as_ref()?;
        let text = String::from_utf8_lossy(&ran.output);
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let cut = text.len() > OUTPUT_IN_A_MESSAGE;
        let tail = if cut {
            let mut start = text.len() - OUTPUT_IN_A_MESSAGE;
            while !text.is_char_boundary(start) {
                start += 1;
            }
            &text[start..]
        } else {
            text
        };
        let said = if cut || ran.truncated {
            "the last of what it said"
        } else {
            "it said"
        };
        Some((said, tail.to_owned()))
    }
}

/// Runs the server's tool before a connection of its route opens, for something the person
/// started: `Ok(None)` when the server names none, `Ok(Some(ran))` when it ran and ended well.
/// A team server's tool the person has not let yet is asked about through `interaction`, and
/// a yes is kept in `personal`. Dropping the future kills the tool.
pub(crate) async fn prepare(
    connection: &ResolvedConnection,
    personal: &Path,
    interaction: &dyn Interaction,
) -> Result<Option<Ran>, Box<Stopped>> {
    let Some(before) = &connection.before_connect else {
        return Ok(None);
    };
    let name = before.name.clone();
    let stopped = |problem: BeforeConnectProblem| {
        Box::new(Stopped {
            kind: FailureKind::BeforeConnect {
                tool: name.clone(),
                problem,
            },
            ran: None,
        })
    };
    let Some(definition) = &before.definition else {
        return Err(stopped(BeforeConnectProblem::NotDefined));
    };
    if let Some(root) = &connection.key.folder {
        match spelaionssh_config::before_connect_allowed(personal, root, &name) {
            Ok(true) => {}
            Ok(false) => {
                let request = spelaion_transport::ToolBeforeConnecting {
                    tool: name.clone(),
                    program: definition.program.clone(),
                    folder: root.as_path().to_path_buf(),
                };
                if !interaction.confirm_tool_before_connecting(&request).await {
                    return Err(Box::new(Stopped {
                        kind: FailureKind::Cancelled,
                        ran: None,
                    }));
                }
                if let Err(error) = spelaionssh_config::allow_before_connect(personal, root, &name)
                {
                    return Err(stopped(BeforeConnectProblem::AnswerNotKept {
                        detail: error.to_string(),
                    }));
                }
            }
            Err(problem) => {
                return Err(stopped(BeforeConnectProblem::AnswersUnreadable {
                    detail: problem.to_string(),
                }));
            }
        }
    }
    let mut ran = run(definition, &values_of(connection)).await;
    match std::mem::replace(&mut ran.result, Ok(())) {
        Ok(()) => Ok(Some(ran)),
        Err(problem) => {
            let mut stopped = stopped(problem.clone());
            ran.result = Err(problem);
            stopped.ran = Some(ran);
            Err(stopped)
        }
    }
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

/// Runs the tool to its end, within its time limit. Dropping the future kills it, with all it
/// started.
pub(crate) async fn run(definition: &ToolDefinition, values: &ToolValues) -> Ran {
    let program = match crate::tools::find_program(&definition.program) {
        Ok(program) => program,
        Err(missing) => return Ran::not_run(BeforeConnectProblem::ProgramMissing { missing }),
    };
    let args = match tool_arguments(&definition.args, values) {
        Ok(args) => args,
        Err(problem) => return Ran::not_run(BeforeConnectProblem::Arguments { problem }),
    };
    program::run(Launch {
        program,
        args,
        folder: None,
        time_limit: definition.time_limit,
    })
    .await
}

/// A failure of the before-connect stage in English, for the session's `message` (the window
/// words it from its kind).
pub(crate) fn failure_message(kind: &FailureKind) -> String {
    let (what, runs, problem) = if let FailureKind::BeforeConnect { tool, problem } = kind {
        (
            format!("the tool `{tool}` that runs before connecting"),
            format!("runs your tool `{tool}` before connecting"),
            problem,
        )
    } else if let FailureKind::ProfileProgram {
        profile,
        program,
        problem,
    } = kind
    {
        (
            format!("`{program}`, which your network profile `{profile}` runs before its route,"),
            // Without the program: it is also what an agent would read.
            format!("goes through your network profile `{profile}`, which runs a program first"),
            problem,
        )
    } else {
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
            format!(
                "did not end within {seconds} s, and was stopped (a program it started separately \
                 may still be running)"
            )
        }
        BeforeConnectProblem::NotStopped { seconds } => {
            format!("did not end within {seconds} s, and may still be running")
        }
        BeforeConnectProblem::NotHeld { detail } => format!(
            "was not run: the system did not let it be held together with what it starts, to stop \
             it at its time limit: {detail}"
        ),
        BeforeConnectProblem::NotStarted { detail } => format!("could not start: {detail}"),
        BeforeConnectProblem::ProgramMissing { missing } => format!("could not start: {missing}"),
        BeforeConnectProblem::DidNotStart { program, detail } => {
            format!("could not start: {program}: {detail}")
        }
        BeforeConnectProblem::Arguments { problem } => format!("could not start: {problem}"),
        BeforeConnectProblem::OnlyWhenStarted { connection } => {
            return format!(
                "{connection} {runs}, which only something you start does: open it yourself first"
            );
        }
        BeforeConnectProblem::AnswerNotKept { detail } => {
            format!("was allowed, and the answer could not be kept: {detail}")
        }
        BeforeConnectProblem::AnswersUnreadable { detail } => {
            format!("cannot be checked: your answers to team folders do not load: {detail}")
        }
    };
    format!("{what} {why}: the connection did not start")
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

    /// Stopped at its limit, what it had set apart may go on; and one the system did not stop may
    /// itself. Neither is said to be gone.
    #[test]
    fn what_may_still_be_running_is_said_to_be() {
        for (problem, says) in [
            (
                BeforeConnectProblem::TimedOut { seconds: 2 },
                "was stopped (a program it started separately may still be running)",
            ),
            (
                BeforeConnectProblem::NotStopped { seconds: 2 },
                "did not end within 2 s, and may still be running",
            ),
        ] {
            for kind in [
                FailureKind::BeforeConnect {
                    tool: "vpn".into(),
                    problem: problem.clone(),
                },
                FailureKind::ProfileProgram {
                    profile: "vpn".into(),
                    program: "openvpn".into(),
                    problem: problem.clone(),
                },
            ] {
                let message = failure_message(&kind);
                assert!(message.contains(says), "{message}");
            }
        }
    }
}
