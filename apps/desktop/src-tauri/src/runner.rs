//! The command runner's commands (WORK-11, SSH-139): what the core plans and runs, as the
//! page shows it. Every check is the core's (`spelaionssh_core::runner`): the page shows the
//! line each server gets and asks, and the core refuses a run the person did not confirm.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::agents::{CommandExit, CommandLimits};
use spelaionssh_core::runner::{
    Asking, Confirmation, NotReached, PlanError, PlannedServer, RefusedServer, RunId, RunOptions,
    RunState, RunSummary, ServerState, StartError,
};
use spelaionssh_core::{ConnectionKey, Interaction};
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, State, WebviewWindow};
use tauri_specta::Event;

use crate::connections::ConnectionKeyItem;
use crate::error::{CmdResult, CommandError};
use crate::sessions::FailureKindItem;
use crate::sessions::{Sessions, core};
use crate::snippets::{ServerFieldItem, ValueRefusalItem};

/// A run, for as long as the window that started it keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct RunIdItem(#[specta(type = u32)] pub u64);

/// How a run goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RunOptionsItem {
    /// A pseudo-terminal for each command.
    pub terminal: bool,
    /// How many servers at once (the core keeps it between 1 and 16).
    pub at_once: u32,
    /// Each command's time limit, in seconds.
    pub timeout_secs: u32,
    /// How much of each output is kept, in KiB.
    pub output_kib: u32,
}

impl From<RunOptionsItem> for RunOptions {
    fn from(item: RunOptionsItem) -> Self {
        RunOptions {
            terminal: item.terminal,
            at_once: usize::try_from(item.at_once).unwrap_or(1),
            limits: CommandLimits {
                output_bytes: usize::try_from(item.output_kib.max(1))
                    .unwrap_or(usize::MAX / 1024)
                    .saturating_mul(1024),
                timeout: std::time::Duration::from_secs(u64::from(item.timeout_secs.max(1))),
            },
        }
    }
}

impl From<RunOptions> for RunOptionsItem {
    fn from(options: RunOptions) -> Self {
        RunOptionsItem {
            terminal: options.terminal,
            at_once: u32::try_from(options.at_once).unwrap_or(u32::MAX),
            timeout_secs: u32::try_from(options.limits.timeout.as_secs()).unwrap_or(u32::MAX),
            output_kib: u32::try_from(options.limits.output_bytes / 1024).unwrap_or(u32::MAX),
        }
    }
}

/// What a server will get.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PlannedServerItem {
    pub key: ConnectionKeyItem,
    pub name: String,
    pub line: String,
    /// Its environment type asks first: the window asks about it apart.
    pub guarded: bool,
}

impl From<PlannedServer> for PlannedServerItem {
    fn from(server: PlannedServer) -> Self {
        PlannedServerItem {
            key: ConnectionKeyItem::from(&server.key),
            name: server.name,
            line: server.line,
            guarded: server.guarded,
        }
    }
}

/// A chosen server whose value a team folder wrote cannot go into a line (SSH-238, SSH-245).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct RefusedServerItem {
    pub key: ConnectionKeyItem,
    pub name: String,
    pub field: ServerFieldItem,
    pub reason: ValueRefusalItem,
}

impl From<RefusedServer> for RefusedServerItem {
    fn from(server: RefusedServer) -> Self {
        RefusedServerItem {
            key: ConnectionKeyItem::from(&server.key),
            name: server.name,
            field: server.field.into(),
            reason: server.reason.into(),
        }
    }
}

/// Why a line cannot run on the servers chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PlanRefusal {
    NoServers,
    /// Values someone else wrote cannot go into a line: every such server. Nothing runs.
    Refused {
        servers: Vec<RefusedServerItem>,
    },
    Invalid {
        problem: crate::invalid::SnippetProblemItem,
    },
    /// A value of this server would put a control character in the line.
    ControlCharacter {
        server: String,
    },
    NoValue {
        server: String,
        field: ServerFieldItem,
    },
    NotSsh {
        server: String,
    },
    /// The server does not resolve now: its id, and why.
    Unknown {
        server: String,
        error: CommandError,
    },
}

impl From<PlanError> for PlanRefusal {
    fn from(error: PlanError) -> Self {
        match error {
            PlanError::NoServers => PlanRefusal::NoServers,
            PlanError::Refused { servers } => PlanRefusal::Refused {
                servers: servers.into_iter().map(RefusedServerItem::from).collect(),
            },
            PlanError::Invalid(problem) => PlanRefusal::Invalid {
                problem: problem.into(),
            },
            PlanError::ControlCharacter { server } => PlanRefusal::ControlCharacter { server },
            PlanError::NoValue { server, field } => PlanRefusal::NoValue {
                server,
                field: field.into(),
            },
            PlanError::NotSsh { server } => PlanRefusal::NotSsh { server },
            PlanError::Unknown { server, error } => PlanRefusal::Unknown {
                server,
                error: crate::reasons::resolve(*error).into_error(crate::reasons::not_opened),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PlanOutcome {
    Planned { servers: Vec<PlannedServerItem> },
    Refused { refusal: PlanRefusal },
}

/// What the person confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ConfirmationItem {
    NotAsked,
    Servers,
    ServersAndGuarded,
}

impl From<ConfirmationItem> for Confirmation {
    fn from(item: ConfirmationItem) -> Self {
        match item {
            ConfirmationItem::NotAsked => Confirmation::NotAsked,
            ConfirmationItem::Servers => Confirmation::Servers,
            ConfirmationItem::ServersAndGuarded => Confirmation::ServersAndGuarded,
        }
    }
}

/// What became of a start, or of running a server again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StartOutcome {
    Started {
        run: RunIdItem,
    },
    Refused {
        refusal: PlanRefusal,
    },
    NotConfirmed,
    /// Servers that ask first, which the person has not confirmed apart.
    MustConfirmGuarded {
        names: Vec<String>,
    },
    /// The run is gone, still runs, or has no such server: the window reads it again.
    NotNow,
    /// An update of the app is being installed, which would cut it.
    UpdateInstalling,
}

fn start_outcome(result: Result<RunId, StartError>) -> StartOutcome {
    match result {
        Ok(run) => StartOutcome::Started {
            run: RunIdItem(run.0),
        },
        Err(StartError::Plan(error)) => StartOutcome::Refused {
            refusal: error.into(),
        },
        Err(StartError::NotConfirmed) => StartOutcome::NotConfirmed,
        Err(StartError::MustConfirmGuarded { names }) => StartOutcome::MustConfirmGuarded { names },
        Err(StartError::NoRun | StartError::StillRunning | StartError::NoServer(_)) => {
            StartOutcome::NotNow
        }
        Err(StartError::UpdateInstalling(_)) => StartOutcome::UpdateInstalling,
    }
}

/// How a command ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExitItem {
    Status { code: u32 },
    Signal { signal: String },
    Unknown,
}

impl From<CommandExit> for ExitItem {
    fn from(exit: CommandExit) -> Self {
        match exit {
            CommandExit::Status(code) => ExitItem::Status { code },
            CommandExit::Signal(signal) => ExitItem::Signal { signal },
            CommandExit::Unknown => ExitItem::Unknown,
        }
    }
}

fn millis(duration: std::time::Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}

/// Why a server's command never started (`spelaionssh_core::runner::NotReached`, SSH-246):
/// typed, worded by the page in the person's language. `detail` and `said` are a server's or
/// another program's own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum NotReachedItem {
    /// A Telnet device: it has no channels.
    NotSsh,
    /// It does not resolve now: why, as a command's error.
    Unresolved { error: CommandError },
    /// It could not be reached: why, as a session's failure says it, and the last of what the
    /// tool that runs before connecting printed when it stopped it.
    Unreached {
        failure: Box<FailureKindItem>,
        #[specta(type = Option<String>)]
        said: Option<spelaionssh_core::Said>,
    },
    /// The server took no more sessions on its connection.
    NoFreeSession { detail: String },
    /// The server gave its channel no terminal.
    NoTerminal { failure: Box<FailureKindItem> },
    /// The command did not start on its channel.
    NotStarted { failure: Box<FailureKindItem> },
}

impl From<NotReached> for NotReachedItem {
    fn from(why: NotReached) -> Self {
        let failure = |unreached: &spelaionssh_core::Unreached| -> Box<FailureKindItem> {
            Box::new(unreached.kind().clone().into())
        };
        match why {
            NotReached::NotSsh => NotReachedItem::NotSsh,
            NotReached::Unresolved(error) => NotReachedItem::Unresolved {
                error: crate::reasons::resolve(error).into_error(crate::reasons::not_opened),
            },
            NotReached::Unreached(unreached) => NotReachedItem::Unreached {
                failure: failure(&unreached),
                said: unreached.said().cloned(),
            },
            NotReached::NoFreeSession { said } => NotReachedItem::NoFreeSession { detail: said },
            NotReached::NoTerminal(unreached) => NotReachedItem::NoTerminal {
                failure: failure(&unreached),
            },
            NotReached::NotStarted(unreached) => NotReachedItem::NotStarted {
                failure: failure(&unreached),
            },
        }
    }
}

/// Where one server of a run is (`spelaionssh_core::runner::ServerState`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ServerStateItem {
    Waiting,
    Connecting,
    Connected,
    Running,
    #[serde(rename_all = "camelCase")]
    Finished {
        exit: ExitItem,
        took_ms: u32,
        output_bytes: u32,
        error_bytes: u32,
        truncated: bool,
        timed_out: bool,
    },
    Unreachable {
        why: NotReachedItem,
    },
    NotRun,
    #[serde(rename_all = "camelCase")]
    Stopped {
        took_ms: u32,
    },
}

impl From<ServerState> for ServerStateItem {
    fn from(state: ServerState) -> Self {
        match state {
            ServerState::Waiting => ServerStateItem::Waiting,
            ServerState::Connecting => ServerStateItem::Connecting,
            ServerState::Connected => ServerStateItem::Connected,
            ServerState::Running => ServerStateItem::Running,
            ServerState::Finished(finished) => ServerStateItem::Finished {
                exit: finished.exit.into(),
                took_ms: millis(finished.took),
                output_bytes: u32::try_from(finished.output_bytes).unwrap_or(u32::MAX),
                error_bytes: u32::try_from(finished.error_bytes).unwrap_or(u32::MAX),
                truncated: finished.truncated,
                timed_out: finished.timed_out,
            },
            ServerState::Unreachable { why } => ServerStateItem::Unreachable { why: why.into() },
            ServerState::NotRun => ServerStateItem::NotRun,
            ServerState::Stopped { took } => ServerStateItem::Stopped {
                took_ms: millis(took),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RunStateItem {
    Connecting,
    Running,
    Stopping,
    Ended,
}

impl From<RunState> for RunStateItem {
    fn from(state: RunState) -> Self {
        match state {
            RunState::Connecting => RunStateItem::Connecting,
            RunState::Running => RunStateItem::Running,
            RunState::Stopping => RunStateItem::Stopping,
            RunState::Ended => RunStateItem::Ended,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct RunRowItem {
    pub server: PlannedServerItem,
    pub state: ServerStateItem,
}

/// A run, as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct RunItem {
    pub id: RunIdItem,
    pub line: String,
    pub options: RunOptionsItem,
    pub state: RunStateItem,
    pub rows: Vec<RunRowItem>,
}

impl From<RunSummary> for RunItem {
    fn from(summary: RunSummary) -> Self {
        RunItem {
            id: RunIdItem(summary.id.0),
            line: summary.line,
            options: summary.options.into(),
            state: summary.state.into(),
            rows: summary
                .rows
                .into_iter()
                .map(|row| RunRowItem {
                    server: row.server.into(),
                    state: row.state.into(),
                })
                .collect(),
        }
    }
}

/// What one server's command said, as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct RunOutputItem {
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
}

/// A run changed, told to every window: the one that shows it reads it again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct RunChanged {
    pub run: RunIdItem,
}

/// Tells every window of every change of every run.
pub fn announce_to(sessions: &Sessions, app: AppHandle) {
    let mut changes = sessions.core().runs().subscribe();
    tauri::async_runtime::spawn(async move {
        while let Some(run) = changes.recv().await {
            let _ = RunChanged {
                run: RunIdItem(run.0),
            }
            .emit(&app);
        }
    });
}

fn keys(servers: Vec<ConnectionKeyItem>) -> Vec<ConnectionKey> {
    servers.into_iter().map(ConnectionKey::from).collect()
}

/// Asks in `window` about each server, naming it.
fn asking(state: &State<'_, Option<Sessions>>, window: WebviewWindow) -> CmdResult<Asking> {
    let prompts = state
        .as_ref()
        .ok_or(CommandError::NoPersonalFolder)?
        .prompts
        .clone();
    Ok(Arc::new(
        move |key: &ConnectionKey| -> Arc<dyn Interaction> {
            crate::prompts::interaction(&prompts, &window, key.id.to_string())
        },
    ))
}

/// The line each of `servers` would get. Nothing runs.
#[command]
pub async fn plan_run(
    servers: Vec<ConnectionKeyItem>,
    line: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<PlanOutcome> {
    Ok(match core(&state)?.plan_run(&keys(servers), &line) {
        Ok(planned) => PlanOutcome::Planned {
            servers: planned.into_iter().map(PlannedServerItem::from).collect(),
        },
        Err(error) => PlanOutcome::Refused {
            refusal: error.into(),
        },
    })
}

/// Runs `line` on `servers`, once the person confirmed it (`confirmation`); what they are asked
/// while connecting appears in `window`.
#[command]
pub async fn start_run(
    servers: Vec<ConnectionKeyItem>,
    line: String,
    options: RunOptionsItem,
    confirmation: ConfirmationItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<StartOutcome> {
    let asking = asking(&state, window)?;
    Ok(start_outcome(core(&state)?.start_run(
        &keys(servers),
        &line,
        options.into(),
        confirmation.into(),
        asking,
    )))
}

/// Runs row `row` of `run` again, and only it, once the run has ended.
#[command]
pub async fn run_again(
    run: RunIdItem,
    row: u32,
    confirmation: ConfirmationItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<StartOutcome> {
    let asking = asking(&state, window)?;
    let row = usize::try_from(row).unwrap_or(usize::MAX);
    Ok(
        match core(&state)?.run_again(RunId(run.0), row, confirmation.into(), asking) {
            Ok(()) => StartOutcome::Started { run },
            Err(error) => start_outcome(Err(error)),
        },
    )
}

/// The run as it is now, or `None` once it was let go.
#[command]
pub async fn run_state(
    run: RunIdItem,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Option<RunItem>> {
    Ok(core(&state)?.runs().get(RunId(run.0)).map(RunItem::from))
}

/// What row `row`'s command said, once it ended.
#[command]
pub async fn run_output(
    run: RunIdItem,
    row: u32,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Option<RunOutputItem>> {
    let row = usize::try_from(row).unwrap_or(usize::MAX);
    Ok(core(&state)?
        .runs()
        .output(RunId(run.0), row)
        .map(|output| RunOutputItem {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            truncated: output.truncated,
        }))
}

/// Stops `run`: what has not started does not run.
#[command]
pub async fn stop_run(run: RunIdItem, state: State<'_, Option<Sessions>>) -> CmdResult<()> {
    core(&state)?.runs().stop(RunId(run.0));
    Ok(())
}

/// Lets `run` go: its results are kept nowhere.
#[command]
pub async fn forget_run(run: RunIdItem, state: State<'_, Option<Sessions>>) -> CmdResult<()> {
    core(&state)?.runs().forget(RunId(run.0));
    Ok(())
}

/// What became of saving a run's results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SaveRunOutcome {
    Saved,
    /// The run is no longer kept: nothing was written.
    NoRun,
}

/// Saves `run`'s results as text to `path`, which the person typed. A file the system does not
/// write is `NotSaved`, with the system's words.
#[command]
pub async fn save_run(
    run: RunIdItem,
    path: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SaveRunOutcome> {
    let Some(report) = core(&state)?.runs().report(RunId(run.0)) else {
        return Ok(SaveRunOutcome::NoRun);
    };
    let path = std::path::PathBuf::from(path.trim());
    std::fs::write(&path, report)
        .map(|()| SaveRunOutcome::Saved)
        .map_err(|error| crate::reasons::not_saved(crate::reasons::io(&path, &error)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use spelaionssh_config::{ConnectionId, ResolveError, SnippetProblem};

    /// What crosses to the page is a value, never the core's English (SSH-246).
    #[test]
    fn why_a_server_was_not_reached_and_why_a_plan_was_refused_cross_as_values() {
        assert_eq!(
            NotReachedItem::from(NotReached::NotSsh),
            NotReachedItem::NotSsh
        );
        assert_eq!(
            NotReachedItem::from(NotReached::NoFreeSession {
                said: "administratively prohibited".into()
            }),
            NotReachedItem::NoFreeSession {
                detail: "administratively prohibited".into()
            }
        );
        let missing = || ResolveError::NotFound {
            key: ConnectionKey::personal(ConnectionId::new("web")),
        };
        assert_eq!(
            NotReachedItem::from(NotReached::Unresolved(missing())),
            NotReachedItem::Unresolved {
                error: CommandError::NotFound
            }
        );
        assert_eq!(
            PlanRefusal::from(PlanError::Unknown {
                server: "web".into(),
                error: Box::new(missing())
            }),
            PlanRefusal::Unknown {
                server: "web".into(),
                error: CommandError::NotFound
            }
        );
        assert_eq!(
            PlanRefusal::from(PlanError::Invalid(SnippetProblem::LineEmpty)),
            PlanRefusal::Invalid {
                problem: crate::invalid::SnippetProblemItem::LineEmpty
            }
        );
        assert_eq!(
            PlanRefusal::from(PlanError::ControlCharacter {
                server: "web".into()
            }),
            PlanRefusal::ControlCharacter {
                server: "web".into()
            }
        );
    }
}
