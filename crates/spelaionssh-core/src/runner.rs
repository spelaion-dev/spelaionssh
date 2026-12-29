//! The command runner (WORK-11, SSH-139): one command, or a snippet, run on every chosen
//! server, each on a channel of its own with no terminal (unless asked for one), its results
//! kept in memory for the window that asked until it lets them go.
//!
//! Nothing runs before the person has seen the line each server gets and confirmed it, and a
//! server whose environment type asks first is confirmed apart ([`Confirmation`]): the core
//! refuses a run that lacks either, before it connects anywhere. Every server is connected
//! first, asking the person through the usual prompts (an unknown host key, a password not
//! kept); only then do the commands start, a few at a time. Nothing is ever run twice by
//! itself: a server runs again only when the person asks for that server
//! ([`Core::run_again`]). A command runs with the code that runs an agent's
//! ([`crate::agents::run_on_channel`]): bounded in time and in output.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaionssh_config::{
    ConnectionKey, ResolvedEndpoint, ServerField, SnippetError, ValueRefusal, expand_snippet,
};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use crate::agents::{
    ChannelFailed, CommandExit, CommandLimits, CommandOutput, Ran, run_on_channel,
};
use crate::core::Core;
use crate::under_way::{StartId, UpdateInstalling};
use spelaion_transport::Interaction;

/// What asks the person about one server of a run (an unknown host key, a password not
/// kept): each server's questions name it.
pub type Asking = Arc<dyn Fn(&ConnectionKey) -> Arc<dyn Interaction> + Send + Sync>;

/// A run of one command on several servers, for as long as its window keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RunId(pub u64);

/// The most servers a run works on at once.
pub const MOST_AT_ONCE: usize = 16;

/// How a run goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunOptions {
    /// A pseudo-terminal for each command (WinSSHTerm's "PTY allocation"), for a command that
    /// needs one. Its error output then arrives with its output, as a terminal mixes them.
    pub terminal: bool,
    /// How many servers are connected, and run, at once: 1 to [`MOST_AT_ONCE`].
    pub at_once: usize,
    /// Each command's time limit and how much of each output is kept.
    pub limits: CommandLimits,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            terminal: false,
            at_once: 4,
            limits: CommandLimits {
                output_bytes: 1024 * 1024,
                timeout: Duration::from_secs(60),
            },
        }
    }
}

/// What a server will get: the line with its own values, and whether it asks first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedServer {
    pub key: ConnectionKey,
    pub name: String,
    pub line: String,
    /// Its environment type asks first: it is confirmed apart.
    pub guarded: bool,
}

/// A chosen server whose value someone else wrote (a team folder's server's name, host, user or
/// a tag) cannot go into a line (SSH-238, SSH-245).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedServer {
    pub key: ConnectionKey,
    pub name: String,
    pub field: ServerField,
    pub reason: ValueRefusal,
}

/// Why a line cannot run on the servers chosen. Nothing ran.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("no server was chosen")]
    NoServers,
    /// Values someone else wrote cannot go into a line: every chosen server whose value is
    /// refused, in the order chosen. The line runs on none of them.
    #[error(
        "{}: the line runs on no server",
        servers
            .iter()
            .map(|one| format!("the `{}` of {} cannot go into a line ({})", one.field, one.name, one.reason))
            .collect::<Vec<_>>()
            .join("; ")
    )]
    Refused { servers: Vec<RefusedServer> },
    /// The line is not one line, or uses a `${…}` that is not a server's value.
    #[error("{0}")]
    Invalid(spelaionssh_config::SnippetProblem),
    /// A value of a server would put a control character in the line.
    #[error("a value of {server} would put a control character in the line")]
    ControlCharacter { server: String },
    /// A server has no value for a variable the line uses.
    #[error("{server} has no `{field}`: the line cannot run on it")]
    NoValue { server: String, field: ServerField },
    /// A server is not an SSH server's shell: a Telnet device, or a container saved as a
    /// connection.
    #[error("{server} is not an SSH server: the command runner runs commands over SSH only")]
    NotSsh { server: String },
    /// A server does not resolve now: its id, and why.
    #[error("{server}: {error}")]
    Unknown {
        server: String,
        error: Box<spelaionssh_config::ResolveError>,
    },
}

/// What the person confirmed, after the window showed them the line each server gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmation {
    /// Nobody was asked: nothing runs.
    NotAsked,
    /// They confirmed the list, which has no server that asks first, or whose servers that ask
    /// first they were not asked about apart.
    Servers,
    /// They confirmed the list, then, apart, every server in it that asks first.
    ServersAndGuarded,
}

/// Why a run did not start. Nothing ran, and nothing was connected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Plan(#[from] PlanError),
    #[error("the person has not confirmed the run")]
    NotConfirmed,
    /// Servers that ask first, in the order chosen, which the person has not confirmed apart.
    #[error("these servers ask first and were not confirmed apart: {}", names.join(", "))]
    MustConfirmGuarded { names: Vec<String> },
    #[error("there is no such run")]
    NoRun,
    /// The run still runs: a server runs again only once the run has ended.
    #[error("the run has not ended yet")]
    StillRunning,
    #[error("the run has no server {0}")]
    NoServer(usize),
    #[error(transparent)]
    UpdateInstalling(#[from] UpdateInstalling),
}

/// Why a server's command never started (SSH-246): values the window words in the person's
/// language. It prints in English for a saved run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotReached {
    /// A Telnet device: it has no channels.
    #[error("a Telnet device has no channels to run a command on")]
    NotSsh,
    /// It does not resolve now (its team folder not trusted or not there).
    #[error("{0}")]
    Unresolved(spelaionssh_config::ResolveError),
    /// It could not be reached: why, as a session's failure says it.
    #[error("{0}")]
    Unreached(crate::Unreached),
    /// The server took no more sessions on its connection: its own words.
    #[error("the server allows no more sessions on this connection: {said}")]
    NoFreeSession { said: String },
    /// Its channel was opened, but the server gave it no terminal ([`RunOptions::terminal`]).
    #[error("the server gave no terminal: {0}")]
    NoTerminal(crate::Unreached),
    /// Its channel was opened, but the command did not start on it.
    #[error("the command could not start: {0}")]
    NotStarted(crate::Unreached),
}

/// Where one server of a run is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerState {
    /// Its turn has not come.
    Waiting,
    /// Its connection is being made, asking the person what it needs.
    Connecting,
    /// Connected, waiting for the others before any command starts.
    Connected,
    /// Its command runs.
    Running,
    /// Its command ended: by itself, or at the time limit.
    Finished(Finished),
    /// It could not be reached, or refused: its command never started.
    Unreachable { why: NotReached },
    /// The run was stopped before its command started: it did not run.
    NotRun,
    /// The run was stopped while its command ran: it may have done part of its work.
    Stopped { took: Duration },
}

impl ServerState {
    /// Whether nothing more happens to it.
    pub fn is_done(&self) -> bool {
        match self {
            ServerState::Finished(_)
            | ServerState::Unreachable { .. }
            | ServerState::NotRun
            | ServerState::Stopped { .. } => true,
            ServerState::Waiting
            | ServerState::Connecting
            | ServerState::Connected
            | ServerState::Running => false,
        }
    }
}

/// How a command ended, and what of its output is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub exit: CommandExit,
    pub took: Duration,
    pub output_bytes: usize,
    pub error_bytes: usize,
    /// More came than is kept: only the first bytes of an output are.
    pub truncated: bool,
    pub timed_out: bool,
}

/// A run as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    /// Connecting its servers, asking what they need; no command has started.
    Connecting,
    Running,
    /// The person stopped it; what ran is ending.
    Stopping,
    /// Every server is done.
    Ended,
}

/// One server's row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRow {
    pub server: PlannedServer,
    pub state: ServerState,
}

/// A run, as its window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSummary {
    pub id: RunId,
    /// The line as the person wrote it.
    pub line: String,
    pub options: RunOptions,
    pub state: RunState,
    pub rows: Vec<RunRow>,
}

/// What one server's command said, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}

struct Entry {
    summary: RunSummary,
    outputs: Vec<Option<RunOutput>>,
    stop: watch::Sender<bool>,
    /// The last time it started, or a server of it again.
    start: StartId,
}

#[derive(Default)]
struct Inner {
    next: u64,
    /// The last start of any run.
    last_start: u64,
    runs: BTreeMap<RunId, Entry>,
    listeners: Vec<mpsc::UnboundedSender<RunId>>,
    /// None more starts ([`Runs::hold`]).
    held: bool,
}

impl Inner {
    fn new_start(&mut self) -> StartId {
        self.last_start += 1;
        StartId(self.last_start)
    }
}

/// The core's runs, for every window. Cloning it shares them.
#[derive(Clone, Default)]
pub struct Runs {
    inner: Arc<Mutex<Inner>>,
}

impl Runs {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The id of every run that changes from now on.
    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<RunId> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.lock().listeners.push(sender);
        receiver
    }

    /// The runs that have not ended.
    pub(crate) fn unfinished(&self) -> Vec<(RunId, StartId)> {
        let inner = self.lock();
        inner
            .runs
            .iter()
            .filter(|(_, entry)| entry.summary.state != RunState::Ended)
            .map(|(id, entry)| (*id, entry.start))
            .collect()
    }

    /// From now until `held` is `false` again, no run starts, nor a server's again. Those that
    /// have not ended go on.
    pub(crate) fn hold(&self, held: bool) {
        self.lock().held = held;
    }

    pub fn get(&self, id: RunId) -> Option<RunSummary> {
        self.lock().runs.get(&id).map(|entry| entry.summary.clone())
    }

    /// What `row`'s command said, once it ended.
    pub fn output(&self, id: RunId, row: usize) -> Option<RunOutput> {
        self.lock()
            .runs
            .get(&id)
            .and_then(|entry| entry.outputs.get(row).cloned().flatten())
    }

    /// Stops `id`: what has not started does not run, and what runs is ended.
    pub fn stop(&self, id: RunId) {
        let mut inner = self.lock();
        let Some(entry) = inner.runs.get_mut(&id) else {
            return;
        };
        if matches!(
            entry.summary.state,
            RunState::Connecting | RunState::Running
        ) {
            entry.summary.state = RunState::Stopping;
            let _ = entry.stop.send(true);
            announce(&mut inner, id);
        }
    }

    /// Lets `id` go, stopping it first: its results are not kept anywhere.
    pub fn forget(&self, id: RunId) {
        let mut inner = self.lock();
        if let Some(entry) = inner.runs.remove(&id) {
            let _ = entry.stop.send(true);
        }
    }

    /// The run's results as text, for the person to save: each server, its line, how it ended
    /// and its output.
    pub fn report(&self, id: RunId) -> Option<String> {
        let inner = self.lock();
        let entry = inner.runs.get(&id)?;
        let mut text = format!("Command: {}\n", entry.summary.line);
        for (row, output) in entry.summary.rows.iter().zip(&entry.outputs) {
            text.push_str(&format!(
                "\n== {} ({})\n$ {}\n{}\n",
                row.server.name,
                row.server.key.id,
                row.server.line,
                state_words(&row.state)
            ));
            if let Some(output) = output {
                text.push_str("-- output\n");
                text.push_str(&String::from_utf8_lossy(&output.stdout));
                if !output.stderr.is_empty() {
                    text.push_str("\n-- error output\n");
                    text.push_str(&String::from_utf8_lossy(&output.stderr));
                }
                if output.truncated {
                    text.push_str("\n-- cut at the limit\n");
                }
                text.push('\n');
            }
        }
        Some(text)
    }

    fn add(
        &self,
        line: String,
        options: RunOptions,
        servers: Vec<PlannedServer>,
    ) -> Result<(RunId, watch::Receiver<bool>), UpdateInstalling> {
        let mut inner = self.lock();
        if inner.held {
            return Err(UpdateInstalling);
        }
        inner.next += 1;
        let id = RunId(inner.next);
        let start = inner.new_start();
        let (stop, stopped) = watch::channel(false);
        let outputs = vec![None; servers.len()];
        let rows = servers
            .into_iter()
            .map(|server| RunRow {
                server,
                state: ServerState::Waiting,
            })
            .collect();
        inner.runs.insert(
            id,
            Entry {
                summary: RunSummary {
                    id,
                    line,
                    options,
                    state: RunState::Connecting,
                    rows,
                },
                outputs,
                stop,
                start,
            },
        );
        announce(&mut inner, id);
        Ok((id, stopped))
    }

    /// Moves `row` to `state`: the one place a row changes. A run whose rows are all done has
    /// ended. A run that was let go is left alone.
    fn set(&self, id: RunId, row: usize, state: ServerState, output: Option<RunOutput>) {
        let mut inner = self.lock();
        let Some(entry) = inner.runs.get_mut(&id) else {
            return;
        };
        let Some(slot) = entry.summary.rows.get_mut(row) else {
            return;
        };
        slot.state = state;
        if let Some(output) = output {
            entry.outputs[row] = Some(output);
        }
        if entry.summary.rows.iter().all(|row| row.state.is_done()) {
            entry.summary.state = RunState::Ended;
        }
        announce(&mut inner, id);
    }

    fn set_run(&self, id: RunId, state: RunState) {
        let mut inner = self.lock();
        let Some(entry) = inner.runs.get_mut(&id) else {
            return;
        };
        // A stop is never undone by the run moving on, nor is an end: a run whose servers
        // were all unreachable has ended before any command could start.
        if matches!(entry.summary.state, RunState::Stopping | RunState::Ended) {
            return;
        }
        entry.summary.state = state;
        announce(&mut inner, id);
    }

    fn is_stopped(&self, id: RunId) -> bool {
        self.lock()
            .runs
            .get(&id)
            .is_none_or(|entry| *entry.stop.borrow())
    }
}

fn announce(inner: &mut Inner, id: RunId) {
    inner.listeners.retain(|listener| listener.send(id).is_ok());
}

fn state_words(state: &ServerState) -> String {
    match state {
        ServerState::Waiting => "waiting".to_owned(),
        ServerState::Connecting => "connecting".to_owned(),
        ServerState::Connected => "connected".to_owned(),
        ServerState::Running => "running".to_owned(),
        ServerState::Finished(finished) => {
            let exit = match &finished.exit {
                CommandExit::Status(code) => format!("exit {code}"),
                CommandExit::Signal(signal) => format!("ended by signal {signal}"),
                CommandExit::Unknown => "no exit status".to_owned(),
            };
            let timed_out = if finished.timed_out {
                ", timed out"
            } else {
                ""
            };
            format!("{exit}, {} ms{timed_out}", finished.took.as_millis())
        }
        ServerState::Unreachable { why } => format!("not reached: {why}"),
        ServerState::NotRun => "not run: the run was stopped first".to_owned(),
        ServerState::Stopped { took } => {
            format!("stopped after {} ms, while it ran", took.as_millis())
        }
    }
}

impl Core {
    /// What `line` becomes on each of `servers`, in the order chosen (each once), for the
    /// person to see before anything runs. `${server.name}`, `host`, `port`, `user` and
    /// `tags` are each server's own, as a snippet's are (WORK-9); `$$` is a `$`. A value a team
    /// folder wrote goes in only as [`spelaionssh_config::value_refusal`] allows (SSH-238,
    /// SSH-245): when any server's is refused, the line runs on none, and every such server is
    /// named in [`PlanError::Refused`].
    pub fn plan_run(
        &self,
        servers: &[ConnectionKey],
        line: &str,
    ) -> Result<Vec<PlannedServer>, PlanError> {
        spelaionssh_config::check_snippet_line(line).map_err(PlanError::Invalid)?;
        let config = self.config_now();
        let mut planned: Vec<PlannedServer> = Vec::new();
        let mut refused: Vec<RefusedServer> = Vec::new();
        for key in servers {
            if planned.iter().any(|server| &server.key == key)
                || refused.iter().any(|server| &server.key == key)
            {
                continue;
            }
            let connection = config.resolve(key).map_err(|error| PlanError::Unknown {
                server: key.id.to_string(),
                error: Box::new(error),
            })?;
            if connection.container.is_some()
                || !matches!(connection.endpoint, ResolvedEndpoint::Ssh { .. })
            {
                return Err(PlanError::NotSsh {
                    server: connection.name,
                });
            }
            let values = crate::snippets::server_values(&config, &connection, false);
            match expand_snippet(line, &values) {
                Ok(expanded) => planned.push(PlannedServer {
                    key: key.clone(),
                    name: connection.name.clone(),
                    line: expanded,
                    guarded: connection.guarded(),
                }),
                Err(SnippetError::Refused { field, reason, .. }) => refused.push(RefusedServer {
                    key: key.clone(),
                    name: connection.name.clone(),
                    field,
                    reason,
                }),
                Err(SnippetError::Invalid(problem)) => return Err(PlanError::Invalid(problem)),
                Err(SnippetError::ControlCharacter { session }) => {
                    return Err(PlanError::ControlCharacter { server: session });
                }
                Err(SnippetError::NoValue { session, field }) => {
                    return Err(PlanError::NoValue {
                        server: session,
                        field,
                    });
                }
            }
        }
        if !refused.is_empty() {
            return Err(PlanError::Refused { servers: refused });
        }
        if planned.is_empty() {
            return Err(PlanError::NoServers);
        }
        Ok(planned)
    }

    /// Runs `line` on `servers` (WORK-11), once the person confirmed it: planned again here,
    /// so what runs is what the configuration says now, and refused whole when a server that
    /// asks first was not confirmed apart, or when a server's value is refused (SSH-245). Every
    /// server is connected first, asking through `asking` (the usual prompts), then the
    /// commands run, `options.at_once` at a time. Follow it with [`Runs::subscribe`] and
    /// [`Runs::get`].
    pub fn start_run(
        &self,
        servers: &[ConnectionKey],
        line: &str,
        options: RunOptions,
        confirmation: Confirmation,
        asking: Asking,
    ) -> Result<RunId, StartError> {
        let planned = self.plan_run(servers, line)?;
        confirmed(&planned, confirmation)?;
        let options = RunOptions {
            at_once: options.at_once.clamp(1, MOST_AT_ONCE),
            ..options
        };
        let rows: Vec<usize> = (0..planned.len()).collect();
        let lines: Vec<(ConnectionKey, String)> = planned
            .iter()
            .map(|server| (server.key.clone(), server.line.clone()))
            .collect();
        let (id, stop) = self.runs().add(line.to_owned(), options, planned)?;
        tokio::spawn(drive(self.clone(), id, rows, lines, options, stop, asking));
        Ok(id)
    }

    /// Runs `row`'s server of `id` again, and only it, once the run has ended: the person
    /// asked for that server. Its line is made again from the configuration as it is now; a
    /// server that asks first needs [`Confirmation::ServersAndGuarded`] again.
    pub fn run_again(
        &self,
        id: RunId,
        row: usize,
        confirmation: Confirmation,
        asking: Asking,
    ) -> Result<(), StartError> {
        let summary = self.runs().get(id).ok_or(StartError::NoRun)?;
        if summary.state != RunState::Ended {
            return Err(StartError::StillRunning);
        }
        let key = summary
            .rows
            .get(row)
            .ok_or(StartError::NoServer(row))?
            .server
            .key
            .clone();
        let planned = self.plan_run(std::slice::from_ref(&key), &summary.line)?;
        confirmed(&planned, confirmation)?;
        let server = planned
            .into_iter()
            .next()
            .ok_or(StartError::NoServer(row))?;
        let stop = {
            let runs = self.runs();
            let mut inner = runs.lock();
            if inner.held {
                return Err(UpdateInstalling.into());
            }
            let start = inner.new_start();
            let entry = inner.runs.get_mut(&id).ok_or(StartError::NoRun)?;
            entry.start = start;
            let (stop, stopped) = watch::channel(false);
            entry.stop = stop;
            entry.outputs[row] = None;
            entry.summary.rows[row] = RunRow {
                server: server.clone(),
                state: ServerState::Waiting,
            };
            entry.summary.state = RunState::Connecting;
            announce(&mut inner, id);
            stopped
        };
        tokio::spawn(drive(
            self.clone(),
            id,
            vec![row],
            vec![(server.key, server.line)],
            summary.options,
            stop,
            asking,
        ));
        Ok(())
    }
}

/// Whether `planned` may run on `confirmation`.
fn confirmed(planned: &[PlannedServer], confirmation: Confirmation) -> Result<(), StartError> {
    match confirmation {
        Confirmation::NotAsked => Err(StartError::NotConfirmed),
        Confirmation::ServersAndGuarded => Ok(()),
        Confirmation::Servers => {
            let names: Vec<String> = planned
                .iter()
                .filter(|server| server.guarded)
                .map(|server| server.name.clone())
                .collect();
            if names.is_empty() {
                Ok(())
            } else {
                Err(StartError::MustConfirmGuarded { names })
            }
        }
    }
}

/// A run's work: every row connected first, `at_once` at a time, then every command, as many
/// at a time. `rows[i]` runs `lines[i]`.
async fn drive(
    core: Core,
    id: RunId,
    rows: Vec<usize>,
    lines: Vec<(ConnectionKey, String)>,
    options: RunOptions,
    stop: watch::Receiver<bool>,
    asking: Asking,
) {
    let runs = core.runs().clone();
    // Connecting: what a server needs is asked now, before any command starts.
    let mut opened: Vec<Option<crate::routes::Opened>> = (0..rows.len()).map(|_| None).collect();
    let mut connecting = JoinSet::new();
    let mut next = 0;
    while next < rows.len() || !connecting.is_empty() {
        while next < rows.len() && connecting.len() < options.at_once && !runs.is_stopped(id) {
            let (row, key) = (rows[next], lines[next].0.clone());
            runs.set(id, row, ServerState::Connecting, None);
            let (core, interaction, index) = (core.clone(), asking(&key), next);
            connecting.spawn(async move { (index, connect(&core, &key, interaction).await) });
            next += 1;
        }
        let mut stopped = stop.clone();
        tokio::select! {
            joined = connecting.join_next(), if !connecting.is_empty() => {
                if let Some(Ok((index, result))) = joined {
                    match result {
                        Ok(channel) => {
                            runs.set(id, rows[index], ServerState::Connected, None);
                            opened[index] = Some(channel);
                        }
                        Err(why) => {
                            runs.set(id, rows[index], ServerState::Unreachable { why }, None);
                        }
                    }
                }
            }
            _ = stopped.wait_for(|stop| *stop) => {
                connecting.abort_all();
                break;
            }
        }
        if runs.is_stopped(id) && next < rows.len() && connecting.is_empty() {
            break;
        }
    }
    if runs.is_stopped(id) {
        // Nothing runs after a stop: what was waiting or connected never ran.
        for (index, row) in rows.iter().enumerate() {
            if opened[index].take().is_some() || !is_done(&runs, id, *row) {
                runs.set(id, *row, ServerState::NotRun, None);
            }
        }
        return;
    }
    runs.set_run(id, RunState::Running);
    let mut running = JoinSet::new();
    let mut waiting: Vec<usize> = (0..rows.len())
        .filter(|index| opened[*index].is_some())
        .collect();
    waiting.reverse();
    loop {
        while running.len() < options.at_once && !runs.is_stopped(id) {
            let Some(index) = waiting.pop() else {
                break;
            };
            let Some(channel) = opened[index].take() else {
                continue;
            };
            let row = rows[index];
            runs.set(id, row, ServerState::Running, None);
            let (line, stop) = (lines[index].1.clone(), stop.clone());
            running.spawn(async move {
                let started = tokio::time::Instant::now();
                let ran = run(channel, &line, options, stop).await;
                (row, ran, started.elapsed())
            });
        }
        if running.is_empty() {
            break;
        }
        if let Some(Ok((row, ran, took))) = running.join_next().await {
            match ran {
                Ok(Ran::Ended(output)) => {
                    let (state, kept) = finished(output, took);
                    runs.set(id, row, state, Some(kept));
                }
                Ok(Ran::Stopped) => runs.set(id, row, ServerState::Stopped { took }, None),
                Err(why) => runs.set(id, row, ServerState::Unreachable { why }, None),
            }
        }
    }
    // Stopped: what had not started did not run.
    for index in waiting {
        opened[index] = None;
        runs.set(id, rows[index], ServerState::NotRun, None);
    }
}

fn is_done(runs: &Runs, id: RunId, row: usize) -> bool {
    runs.get(id)
        .and_then(|summary| summary.rows.get(row).map(|row| row.state.is_done()))
        .unwrap_or(true)
}

/// A channel on `key`'s server, asking the person what its connection needs.
async fn connect(
    core: &Core,
    key: &ConnectionKey,
    interaction: Arc<dyn Interaction>,
) -> Result<crate::routes::Opened, NotReached> {
    use crate::core::{NotOpened, Unopened};
    let (connection, route) =
        core.connection_and_route(key)
            .await
            .map_err(|unopened| match unopened {
                Unopened::NotSsh => NotReached::NotSsh,
                Unopened::Unresolved(error) => NotReached::Unresolved(error),
                Unopened::Unreached(unreached) => NotReached::Unreached(unreached),
            })?;
    core.person_channel(&connection, route, interaction)
        .await
        .map_err(|error| match error {
            NotOpened::Unavailable(unreached) => NotReached::Unreached(unreached),
            NotOpened::NoFreeSession(said) => NotReached::NoFreeSession { said },
        })
}

/// Runs `line` on its opened channel.
async fn run(
    opened: crate::routes::Opened,
    line: &str,
    options: RunOptions,
    stop: watch::Receiver<bool>,
) -> Result<Ran, NotReached> {
    let crate::routes::Opened { channel, lease, .. } = opened;
    let ran = run_on_channel(
        channel,
        line,
        options.terminal,
        &[],
        options.limits,
        Some(stop),
    )
    .await;
    drop(lease);
    ran.map_err(|failed| match failed {
        ChannelFailed::Terminal(unreached) => NotReached::NoTerminal(unreached),
        ChannelFailed::Start(unreached) | ChannelFailed::Input(unreached) => {
            NotReached::NotStarted(unreached)
        }
    })
}

fn finished(output: CommandOutput, took: Duration) -> (ServerState, RunOutput) {
    let state = ServerState::Finished(Finished {
        exit: output.exit,
        took,
        output_bytes: output.stdout.len(),
        error_bytes: output.stderr.len(),
        truncated: output.truncated,
        timed_out: output.timed_out,
    });
    let kept = RunOutput {
        stdout: output.stdout,
        stderr: output.stderr,
        truncated: output.truncated,
    };
    (state, kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use spelaionssh_config::ConnectionId;

    fn planned(name: &str, guarded: bool) -> PlannedServer {
        PlannedServer {
            key: ConnectionKey::personal(ConnectionId::new(name)),
            name: name.to_owned(),
            line: "true".to_owned(),
            guarded,
        }
    }

    #[test]
    fn why_a_server_was_not_reached_is_a_value_and_prints_for_a_saved_run() {
        use crate::session::FailureKind;
        use spelaion_transport::TransportError;
        let rejected = || {
            crate::Unreached::transport(&TransportError::HostKeyRejected {
                hop: 1,
                host: "bastion".into(),
            })
        };
        let key = ConnectionKey::personal(ConnectionId::new("web"));
        let cases = [
            (NotReached::NotSsh, "a Telnet device has no channels"),
            (
                NotReached::Unresolved(spelaionssh_config::ResolveError::NotFound { key }),
                "there is no connection",
            ),
            (NotReached::Unreached(rejected()), "hop 2 (bastion)"),
            (
                NotReached::NoFreeSession {
                    said: "administratively prohibited".into(),
                },
                "no more sessions on this connection: administratively prohibited",
            ),
            (
                NotReached::NoTerminal(rejected()),
                "the server gave no terminal: hop 2",
            ),
            (
                NotReached::NotStarted(rejected()),
                "the command could not start: hop 2",
            ),
        ];
        for (why, english) in cases {
            // The window gets the value; a saved run, its English.
            if let NotReached::Unreached(unreached)
            | NotReached::NoTerminal(unreached)
            | NotReached::NotStarted(unreached) = &why
            {
                assert!(matches!(
                    unreached.kind(),
                    FailureKind::HostKeyRejected { hop } if hop.host == "bastion"
                ));
            }
            let said = state_words(&ServerState::Unreachable { why });
            assert!(said.starts_with("not reached: "), "{said}");
            assert!(said.contains(english), "{said}");
        }
    }

    #[test]
    fn a_server_that_asks_first_needs_its_own_confirmation() {
        let plain = [planned("a", false)];
        let mixed = [planned("a", false), planned("p", true), planned("q", true)];
        assert_eq!(
            confirmed(&plain, Confirmation::NotAsked),
            Err(StartError::NotConfirmed)
        );
        assert_eq!(confirmed(&plain, Confirmation::Servers), Ok(()));
        assert_eq!(
            confirmed(&mixed, Confirmation::NotAsked),
            Err(StartError::NotConfirmed)
        );
        assert_eq!(
            confirmed(&mixed, Confirmation::Servers),
            Err(StartError::MustConfirmGuarded {
                names: vec!["p".to_owned(), "q".to_owned()]
            })
        );
        assert_eq!(confirmed(&mixed, Confirmation::ServersAndGuarded), Ok(()));
    }

    #[test]
    fn a_run_ends_when_every_row_is_done_and_a_stop_is_never_undone() {
        let runs = Runs::default();
        let (id, _stop) = runs
            .add(
                "true".into(),
                RunOptions::default(),
                vec![planned("a", false), planned("b", false)],
            )
            .unwrap();
        runs.set(id, 0, ServerState::NotRun, None);
        assert_eq!(runs.get(id).unwrap().state, RunState::Connecting);
        runs.stop(id);
        runs.set_run(id, RunState::Running);
        assert_eq!(runs.get(id).unwrap().state, RunState::Stopping);
        runs.set(id, 1, ServerState::NotRun, None);
        assert_eq!(runs.get(id).unwrap().state, RunState::Ended);
        assert!(
            runs.report(id)
                .unwrap()
                .contains("not run: the run was stopped first")
        );
        runs.forget(id);
        assert!(runs.get(id).is_none());
    }
}
