//! A host's containers (ADR-015, CONT-1, CONT-4): the host's own `docker` or `podman`, run on
//! exec channels of the SSH connection the core already has to it, through every hop. Nothing
//! is installed on the server and no API socket is exposed or forwarded.
//!
//! Every command is built as ADR-022 says, from a fixed program, fixed options and names
//! checked against an allowlist ([`container_name`]); a name that does not match is refused
//! before anything is sent, so it can never become part of a command. Such a command needs no
//! probe of the server's shell. What the engine says is read from its machine-readable format
//! (JSON), never from its table.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use spelaion_transport::{ChannelEvent, Interaction, SessionChannel};
use spelaionssh_config::ConnectionKey;

use crate::container_shell::{self, END_BODY, SHELL_BODY, ShellMark};
use crate::core::Core;
use crate::first_size::EarlySize;
use crate::routes::{Asker, Lease};
use crate::session::{SavedContainerBy, SavedContainerProblem};
use crate::under_way::{Change, UpdateInstalling};

/// The container engines a host may have, tried in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerEngine {
    Docker,
    Podman,
}

impl ContainerEngine {
    pub const ALL: [ContainerEngine; 2] = [ContainerEngine::Docker, ContainerEngine::Podman];

    /// The program, as the host's `PATH` finds it.
    pub fn program(self) -> &'static str {
        match self {
            ContainerEngine::Docker => "docker",
            ContainerEngine::Podman => "podman",
        }
    }

    /// What is done with a size that changes while its client starts a shell.
    fn early_size(self) -> EarlySize {
        match self {
            ContainerEngine::Docker => EarlySize::SentAgain,
            ContainerEngine::Podman => EarlySize::Held,
        }
    }

    /// The listing command: every container, running or not, one JSON value for Docker per
    /// line, one JSON array for Podman.
    pub(crate) fn list_command(self) -> &'static str {
        match self {
            ContainerEngine::Docker => "docker ps --all --no-trunc --format '{{json .}}'",
            ContainerEngine::Podman => "podman ps --all --format json",
        }
    }

    /// The same listing as a list of arguments, for this machine's engine (SSH-98): no shell
    /// reads them.
    fn list_arguments(self) -> &'static [&'static str] {
        match self {
            ContainerEngine::Docker => &["ps", "--all", "--no-trunc", "--format", "{{json .}}"],
            ContainerEngine::Podman => &["ps", "--all", "--format", "json"],
        }
    }
}

/// Where this machine's engines are looked for, and what they are given (SSH-98, CONT-13).
/// The default is the person's own: this process's `PATH` and environment, so Docker's
/// context or `DOCKER_HOST` is theirs. A test gives its own daemon here, never touching the
/// machine's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalEngines {
    /// The `PATH` the engines are found on; `None`, this process's.
    pub path: Option<std::ffi::OsString>,
    /// Variables set for the engine over this process's (`DOCKER_HOST` and its TLS files).
    pub env: Vec<(String, String)>,
}

impl LocalEngines {
    /// The engine [`Core::local_containers`] would try first, found on this `PATH` without
    /// running anything: `None` where neither `docker` nor `podman` is (SSH-183). The window
    /// shows nothing of this machine's containers then.
    pub fn installed(&self) -> Option<ContainerEngine> {
        ContainerEngine::ALL.into_iter().find(|engine| {
            crate::tools::find_program_on(engine.program(), self.path.as_deref()).is_ok()
        })
    }
}

/// What a container is doing, as its engine says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerState {
    Created,
    Running,
    Paused,
    Restarting,
    Removing,
    Exited,
    Dead,
    /// A state this version does not know, as the engine wrote it.
    Other(String),
}

impl ContainerState {
    fn of(state: &str) -> ContainerState {
        match state.trim().to_ascii_lowercase().as_str() {
            "created" | "configured" | "initialized" => ContainerState::Created,
            "running" | "up" => ContainerState::Running,
            "paused" => ContainerState::Paused,
            "restarting" => ContainerState::Restarting,
            "removing" | "stopping" => ContainerState::Removing,
            "exited" | "stopped" => ContainerState::Exited,
            "dead" => ContainerState::Dead,
            _ => ContainerState::Other(state.trim().to_owned()),
        }
    }
}

/// One container of a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    /// Its full id.
    pub id: String,
    /// Its first name, without a leading `/`.
    pub name: String,
    pub image: String,
    pub state: ContainerState,
    /// The engine's own words for it (`Up 3 minutes`, `Exited (0) 2 hours ago`).
    pub status: String,
    pub labels: BTreeMap<String, String>,
}

/// What a host's containers are, as far as the core could tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostContainers {
    /// The engine answered: its containers, by name.
    Listed {
        engine: ContainerEngine,
        containers: Vec<Container>,
    },
    /// Neither `docker` nor `podman` is on the host's `PATH` for this account.
    NoEngine,
    /// The engine is there and this account may not use it (`permission denied` on its
    /// socket); `message` is the engine's own first line.
    NotAllowed {
        engine: ContainerEngine,
        message: String,
    },
}

/// What can be done to a container (CONT-4). The window asks first, twice on production.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerAction {
    Start,
    Stop,
    Restart,
}

impl ContainerAction {
    fn verb(self) -> &'static str {
        match self {
            ContainerAction::Start => "start",
            ContainerAction::Stop => "stop",
            ContainerAction::Restart => "restart",
        }
    }
}

/// What a container session shows (CONT-2, CONT-3, SSH-94).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerSession {
    /// A shell in the container: the first of `bash` and `sh` its image has.
    Shell,
    /// Its logs, the last ones and then as they come, until it stops.
    Logs,
}

/// A container to open a session in: which engine of its host, which container (a name or id
/// [`container_name`] accepts) and what of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerTarget {
    pub engine: ContainerEngine,
    pub name: String,
    pub session: ContainerSession,
}

/// How many lines of a container's logs a logs session starts with.
pub const LOG_TAIL_LINES: u32 = 500;

/// What a session on an exec channel of a host's connection runs in (SSH-94, SSH-104): a
/// container of the host's engine, or a pod's container through the host's `kubectl`. Kept with
/// the session to open it again, and to ask, when its program ends, whether it still runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InContainer {
    Engine(ContainerTarget),
    Pod(crate::kube::PodTarget),
}

impl InContainer {
    pub(crate) fn session(&self) -> ContainerSession {
        match self {
            InContainer::Engine(target) => target.session,
            InContainer::Pod(target) => target.session,
        }
    }

    /// What is done with a size that changes while its shell opens. None for followed logs:
    /// nothing in them has a size.
    pub(crate) fn early_size(&self) -> Option<EarlySize> {
        match (self.session(), self) {
            (ContainerSession::Logs, _) => None,
            (ContainerSession::Shell, InContainer::Engine(target)) => {
                Some(target.engine.early_size())
            }
            (ContainerSession::Shell, InContainer::Pod(_)) => Some(EarlySize::SentAgain),
        }
    }

    /// The session's name: the container's, or the pod's.
    pub(crate) fn name(&self) -> String {
        match self {
            InContainer::Engine(target) => target.name.clone(),
            InContainer::Pod(target) => match &target.container {
                Some(container) => format!("{}/{container}", target.pod),
                None => target.pod.clone(),
            },
        }
    }

    /// The command the session runs, its shell marked with `mark`, or why there is none.
    pub(crate) fn command(&self, mark: ShellMark) -> Result<String, InContainerError> {
        match self {
            InContainer::Engine(target) => {
                target.command(mark).map_err(InContainerError::Container)
            }
            InContainer::Pod(target) => target.host_command(mark).map_err(InContainerError::Kube),
        }
    }

    /// The command that ends the shell marked with `mark` (SSH-349). None for followed logs,
    /// whose program ends with the session's channel.
    pub(crate) fn end_command(&self, mark: ShellMark) -> Option<String> {
        match self.session() {
            ContainerSession::Logs => None,
            ContainerSession::Shell => match self {
                InContainer::Engine(target) => target.end_command(mark).ok(),
                InContainer::Pod(target) => target.host_end_command(mark).ok(),
            },
        }
    }

    /// The command that says whether it still runs, and what it prints when it does.
    pub(crate) fn running_command(&self) -> Option<(String, &'static str)> {
        match self {
            InContainer::Engine(target) => target.running_command().ok().map(|c| (c, "true")),
            InContainer::Pod(target) => target
                .running_command()
                .ok()
                .map(|c| (c, crate::kube::POD_RUNS)),
        }
    }
}

impl ContainerTarget {
    /// The command its session runs on an exec channel with a PTY, built as ADR-022 says: the
    /// engine and fixed options, the checked name written bare, and for a shell a fixed script
    /// in single quotes with no backslash and no `!`, which every shell reads alike, and the
    /// core's number for it.
    pub(crate) fn command(&self, mark: ShellMark) -> Result<String, ContainerError> {
        let name = container_name(&self.name)?;
        let program = self.engine.program();
        Ok(match self.session {
            ContainerSession::Shell => format!(
                "{program} exec -it {name} {}",
                container_shell::on_host(SHELL_BODY, mark)
            ),
            ContainerSession::Logs => {
                format!("{program} logs --follow --tail {LOG_TAIL_LINES} {name}")
            }
        })
    }

    /// The command that ends the shell marked with `mark`, built the same way.
    fn end_command(&self, mark: ShellMark) -> Result<String, ContainerError> {
        Ok(format!(
            "{} exec {} {}",
            self.engine.program(),
            container_name(&self.name)?,
            container_shell::on_host(END_BODY, mark)
        ))
    }

    /// The arguments of its session for this machine's engine (SSH-98): the same as
    /// [`ContainerTarget::command`], as a list that no shell reads. A shell's mark goes after
    /// them, one for each life of the session.
    pub(crate) fn arguments(&self) -> Result<Vec<String>, ContainerError> {
        let name = container_name(&self.name)?.to_owned();
        Ok(match self.session {
            ContainerSession::Shell => {
                let mut args = vec!["exec".into(), "-it".into(), name];
                args.extend(container_shell::as_arguments(SHELL_BODY));
                args
            }
            ContainerSession::Logs => vec![
                "logs".into(),
                "--follow".into(),
                "--tail".into(),
                LOG_TAIL_LINES.to_string(),
                name,
            ],
        })
    }

    /// What its session opens on this machine, with what ends its shell.
    pub(crate) fn local(&self) -> Result<crate::local::LocalContainer, ContainerError> {
        let name = container_name(&self.name)?.to_owned();
        Ok(match self.session {
            ContainerSession::Shell => {
                let mut ends = vec!["exec".into(), name];
                ends.extend(container_shell::as_arguments(END_BODY));
                crate::local::LocalContainer::Shell {
                    ends,
                    early_size: self.engine.early_size(),
                }
            }
            ContainerSession::Logs => crate::local::LocalContainer::Logs,
        })
    }

    /// The command that says whether the container still runs: `true` or `false`.
    pub(crate) fn running_command(&self) -> Result<String, ContainerError> {
        let name = container_name(&self.name)?;
        Ok(format!(
            "{} inspect --format '{{{{.State.Running}}}}' {name}",
            self.engine.program()
        ))
    }
}

/// Why a container or pod session could not be made of its host's connection.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InContainerError {
    /// The host is not an SSH server.
    #[error("containers and pods are reached over SSH only")]
    NotSsh,
    #[error(transparent)]
    Container(ContainerError),
    #[error(transparent)]
    Kube(crate::kube::KubeError),
}

/// Why a host's containers could not be listed or changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContainerError {
    /// The host could not be reached: what failed.
    #[error("{0}")]
    Unavailable(crate::Unreached),
    /// A pod's name or command was refused where a container's was expected.
    #[error("{0}")]
    Kube(Box<crate::kube::KubeError>),
    /// The host is not an SSH server: containers are reached over SSH only.
    #[error("containers are reached over SSH only")]
    NotSsh,
    /// This machine's engine is not on it (SSH-98).
    #[error("{} is not on this machine", engine.program())]
    NotHere { engine: ContainerEngine },
    /// This machine's engine did not answer within [`LOCAL_LIMIT`], and was stopped (SSH-284):
    /// an engine still starting, or hung, answers nothing at all.
    #[error("{} did not answer within {} s, and was stopped", engine.program(), LOCAL_LIMIT.as_secs())]
    NoAnswer { engine: ContainerEngine },
    /// The host did not answer in time when `name` was to be started, stopped or restarted. Once
    /// asked for, it may have been done.
    #[error("{name}: the server did not answer in time, and what was asked may have been done")]
    MayHaveRun { name: String },
    /// This machine's engine could not start: the system's words.
    #[error("{} could not start: {detail}", engine.program())]
    EngineDidNotStart {
        engine: ContainerEngine,
        detail: String,
    },
    /// The host does not resolve now (a folder not trusted, a value not given…).
    #[error(transparent)]
    Unresolved(spelaionssh_config::ResolveError),
    /// The server takes no more sessions on its connection (ADR-021).
    #[error("{0}")]
    NoFreeSession(String),
    /// The name is not one a container can have: refused before anything was sent.
    #[error("`{name}` is not a container's name: {reason}")]
    InvalidName {
        name: String,
        reason: ContainerNameProblem,
    },
    /// Not started, stopped or restarted: an update of the app is being installed, which would
    /// cut it (SSH-429).
    #[error(transparent)]
    UpdateInstalling(#[from] UpdateInstalling),
    /// The engine refused, or failed: its own words.
    #[error("{engine} said: {message}", engine = engine.program())]
    Failed {
        engine: ContainerEngine,
        message: String,
    },
}

/// Why a name is not one a container can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ContainerNameProblem {
    #[error("it is empty")]
    Empty,
    #[error("it is longer than 128 characters")]
    TooLong,
    #[error("it starts with a letter or a digit")]
    FirstCharacter,
    #[error("it holds only letters, digits, `_`, `.` and `-`")]
    Characters,
}

/// The longest container name accepted.
pub const MAX_CONTAINER_NAME: usize = 128;

/// `name` if it is a name or id a container can have, as Docker and Podman allow them
/// (`[a-zA-Z0-9][a-zA-Z0-9_.-]*`), at most [`MAX_CONTAINER_NAME`] characters: the allowlist of
/// ADR-022, which leaves nothing a shell would read. It never starts with `-`, so it can never
/// be read as an option.
pub fn container_name(name: &str) -> Result<&str, ContainerError> {
    let invalid = |reason| ContainerError::InvalidName {
        name: name.chars().take(MAX_CONTAINER_NAME).collect(),
        reason,
    };
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(invalid(ContainerNameProblem::Empty));
    };
    if name.len() > MAX_CONTAINER_NAME {
        return Err(invalid(ContainerNameProblem::TooLong));
    }
    if !first.is_ascii_alphanumeric() {
        return Err(invalid(ContainerNameProblem::FirstCharacter));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
        return Err(invalid(ContainerNameProblem::Characters));
    }
    Ok(name)
}

/// The output of a command run to its end.
pub(crate) struct Ran {
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
    pub(crate) status: Option<u32>,
}

/// The exit status of a command the shell did not find.
const NOT_FOUND: u32 = 127;

impl Core {
    /// The containers of `key`'s host (CONT-1): its `docker`, else its `podman`, asked on
    /// channels of the connection (asking as a session would, in `interaction`'s window, when
    /// there is none). A `docker` that is Podman is listed as `podman` (SSH-400). A host with
    /// neither, or an account not allowed to use it, is an answer, not an error.
    pub async fn host_containers(
        &self,
        key: &ConnectionKey,
        interaction: std::sync::Arc<dyn Interaction>,
    ) -> Result<HostContainers, ContainerError> {
        let mut docker_is_podman = false;
        for engine in ContainerEngine::ALL {
            let ran = self
                .run_on_host(
                    key,
                    interaction.clone(),
                    engine.list_command(),
                    HostCommand::Lists,
                )
                .await?;
            match ran.status {
                Some(0) => match read_listing(engine, &ran.stdout)? {
                    Listing::Containers(containers) => {
                        return Ok(HostContainers::Listed { engine, containers });
                    }
                    Listing::DockerIsPodman => docker_is_podman = true,
                },
                Some(NOT_FOUND) => continue,
                Some(_) | None => {
                    let message = first_line(&ran.stderr);
                    if message.to_ascii_lowercase().contains("permission denied") {
                        return Ok(HostContainers::NotAllowed { engine, message });
                    }
                    return Err(ContainerError::Failed { engine, message });
                }
            }
        }
        none_listed(docker_is_podman)
    }

    /// Starts, stops or restarts the container `name` of `key`'s host with `engine` (CONT-4).
    /// The name is checked before anything is sent; the window has asked the person first.
    pub async fn container_action(
        &self,
        key: &ConnectionKey,
        engine: ContainerEngine,
        name: &str,
        action: ContainerAction,
        interaction: std::sync::Arc<dyn Interaction>,
    ) -> Result<(), ContainerError> {
        let name = container_name(name)?;
        let _going = self.changes(Change::Container)?;
        // ADR-022: a fixed program, a fixed verb, and the checked name, bare.
        let command = format!("{} {} {name}", engine.program(), action.verb());
        let ran = self
            .run_on_host(key, interaction, &command, HostCommand::Changes(name))
            .await?;
        match ran.status {
            Some(0) => Ok(()),
            Some(_) | None => Err(ContainerError::Failed {
                engine,
                message: first_line(&ran.stderr),
            }),
        }
    }

    /// The containers of this machine's own Docker, else its Podman (SSH-98, CONT-13), run
    /// from a list of arguments with no shell. A machine with neither has nothing to show,
    /// which is an answer, not an error. An engine that does not answer within [`LOCAL_LIMIT`]
    /// is stopped, and that is the answer (SSH-284): the window says why it shows none.
    pub async fn local_containers(
        &self,
        engines: &LocalEngines,
    ) -> Result<HostContainers, ContainerError> {
        list_locally(engines, LOCAL_LIMIT).await
    }

    /// Starts, stops or restarts the container `name` of this machine's `engine` (SSH-98). The
    /// name is checked first; the window has asked the person.
    pub async fn local_container_action(
        &self,
        engines: &LocalEngines,
        engine: ContainerEngine,
        name: &str,
        action: ContainerAction,
    ) -> Result<(), ContainerError> {
        let name = container_name(name)?;
        let _going = self.changes(Change::Container)?;
        let ran = run_locally(engines, engine, &[action.verb(), name], None)
            .await?
            .ok_or_else(|| not_here(engine))?;
        match ran.status {
            Some(0) => Ok(()),
            Some(_) | None => Err(ContainerError::Failed {
                engine,
                message: first_line(&ran.stderr),
            }),
        }
    }

    /// Opens a shell in a container of this machine's engine, or its followed logs, as a local
    /// session behind a pseudo-terminal (SSH-98, SSH-92): the engine found here and run from
    /// its arguments, the name checked first. Reconnecting runs it again.
    pub fn open_local_container(
        &self,
        engines: &LocalEngines,
        target: ContainerTarget,
        size: crate::session::TerminalSize,
    ) -> Result<crate::session::SessionId, ContainerError> {
        let args = target.arguments()?;
        let program =
            crate::tools::find_program_on(target.engine.program(), engines.path.as_deref())
                .map_err(|_| not_here(target.engine))?;
        self.open_local(
            crate::local::LocalProgram {
                name: target.name.clone(),
                program: program.display().to_string(),
                args,
                env: engines.env.clone(),
                container: Some(target.local()?),
            },
            size,
        )
        .map_err(|_| not_here(target.engine))
    }

    /// Runs `command`, built by this module or `kube` (ADR-022), on `key`'s host to its end: its
    /// own channel of the host's connection, no PTY, no input. Its start has the server's
    /// `connect_timeout`, and `kind` says what else is limited.
    pub(crate) async fn run_on_host(
        &self,
        key: &ConnectionKey,
        interaction: std::sync::Arc<dyn Interaction>,
        command: &str,
        kind: HostCommand<'_>,
    ) -> Result<Ran, ContainerError> {
        let (mut channel, lease) = self.host_channel(key, interaction).await?;
        let unavailable = |error: spelaion_transport::TransportError| {
            ContainerError::Unavailable(crate::Unreached::transport(&error))
        };
        channel
            .exec_answered(command)
            .await
            .map_err(|error| match kind {
                HostCommand::Changes(name)
                    if matches!(error, spelaion_transport::TransportError::Timeout { .. }) =>
                {
                    ContainerError::MayHaveRun {
                        name: name.to_owned(),
                    }
                }
                HostCommand::Changes(_) | HostCommand::Lists | HostCommand::Limited => {
                    unavailable(error)
                }
            })?;
        // No input: the engine reads end of file at once.
        let _ = channel.eof().await;
        let mut ran = Ran {
            stdout: Vec::new(),
            stderr: Vec::new(),
            status: None,
        };
        loop {
            let event = match kind {
                HostCommand::Lists => channel.next_answered().await.map_err(unavailable)?,
                HostCommand::Changes(_) | HostCommand::Limited => channel.next().await,
            };
            let Some(event) = event else {
                break;
            };
            match event {
                ChannelEvent::Data(bytes) => ran.stdout.extend(bytes),
                ChannelEvent::Stderr(bytes) => ran.stderr.extend(bytes),
                ChannelEvent::ExitStatus(code) => ran.status = Some(code),
                ChannelEvent::Eof | ChannelEvent::ExitSignal { .. } => {}
            }
        }
        channel.close().await;
        drop(lease);
        Ok(ran)
    }

    /// A session channel on `key`'s host, on its shared connection (ADR-021).
    async fn host_channel(
        &self,
        key: &ConnectionKey,
        interaction: std::sync::Arc<dyn Interaction>,
    ) -> Result<(SessionChannel, Lease), ContainerError> {
        let (connection, route) = self
            .shell_connection_and_route(key)
            .await
            .map_err(|error| match error {
                crate::core::Unopened::NotSsh => ContainerError::NotSsh,
                crate::core::Unopened::Unresolved(error) => ContainerError::Unresolved(error),
                crate::core::Unopened::Unreached(unreached) => {
                    ContainerError::Unavailable(unreached)
                }
            })?;
        let opened = self
            .routes()
            .session(
                &connection,
                route,
                Asker::Person,
                self.person_before(),
                interaction,
                crate::routes::Watch::default(),
            )
            .await
            .map_err(
                |unavailable| match crate::Unreached::unavailable(unavailable) {
                    Ok(unreached) => ContainerError::Unavailable(unreached),
                    Err(refused) => ContainerError::NoFreeSession(refused.message),
                },
            )?;
        Ok((opened.channel, opened.lease))
    }
}

impl From<spelaionssh_config::ContainerEngineName> for ContainerEngine {
    fn from(engine: spelaionssh_config::ContainerEngineName) -> Self {
        match engine {
            spelaionssh_config::ContainerEngineName::Docker => ContainerEngine::Docker,
            spelaionssh_config::ContainerEngineName::Podman => ContainerEngine::Podman,
        }
    }
}

impl From<spelaionssh_config::ContainerSessionKind> for ContainerSession {
    fn from(session: spelaionssh_config::ContainerSessionKind) -> Self {
        match session {
            spelaionssh_config::ContainerSessionKind::Shell => ContainerSession::Shell,
            spelaionssh_config::ContainerSessionKind::Logs => ContainerSession::Logs,
        }
    }
}

/// What a command of [`Core::run_on_host`] does: how long it is waited for once it started
/// (SSH-341).
#[derive(Clone, Copy)]
pub(crate) enum HostCommand<'a> {
    /// It lists containers, which is short: its silence has the server's `connect_timeout`.
    Lists,
    /// It starts, stops or restarts this container: never cut (a stop waits for the container to
    /// end), and one the server did not answer may have been done.
    Changes(&'a str),
    /// Whoever runs it limits the whole of it.
    Limited,
}

/// How long a saved container's lookup may take on its host.
const LOOKUP_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Runs `command`, built by this module, to its end on its own channel of `connection`, no
/// PTY, no input; `None` when the channel could not be had or it did not end in time.
async fn exec_to_end(connection: &crate::routes::OwnConnection, command: &str) -> Option<Ran> {
    exec_within(connection, command, LOOKUP_LIMIT).await
}

/// Runs `command` (built as ADR-022 says) to its end on its own channel of `connection`, no PTY,
/// no input, within `limit`; `None` when the channel could not be had or it did not end in time.
/// The channel is not leased: it is for a caller whose own channel holds the connection.
pub(crate) async fn exec_within(
    connection: &crate::routes::OwnConnection,
    command: &str,
    limit: std::time::Duration,
) -> Option<Ran> {
    let mut channel = connection.session().await.ok()?;
    let mut ran = Ran {
        stdout: Vec::new(),
        stderr: Vec::new(),
        status: None,
    };
    // The server's answer to the start counts too: it may never come.
    let done = tokio::time::timeout(limit, async {
        channel.exec(command).await.ok()?;
        let _ = channel.eof().await;
        while let Some(event) = channel.next().await {
            match event {
                ChannelEvent::Data(bytes) => ran.stdout.extend(bytes),
                ChannelEvent::Stderr(bytes) => ran.stderr.extend(bytes),
                ChannelEvent::ExitStatus(code) => ran.status = Some(code),
                ChannelEvent::Eof | ChannelEvent::ExitSignal { .. } => {}
            }
        }
        Some(())
    })
    .await;
    channel.close().await;
    done.ok().flatten().map(|()| ran)
}

/// The container a saved container names (SSH-96, CONT-6), found among its host's with the
/// fixed listing (no name or label ever reaches a command line: they are compared here). None,
/// or more than one, is a problem that says so and names what there is. Where the `docker` it
/// names is Podman, it is looked for in `podman` (SSH-400).
pub(crate) async fn find_saved(
    connection: &crate::routes::OwnConnection,
    saved: &spelaionssh_config::SavedContainer,
) -> Result<ContainerTarget, SavedContainerProblem> {
    let named = saved.engine.map(ContainerEngine::from);
    let mut docker_is_podman = false;
    for engine in ContainerEngine::ALL {
        if !docker_is_podman && named.is_some_and(|named| named != engine) {
            continue;
        }
        let program = engine.program().to_owned();
        let ran = exec_to_end(connection, engine.list_command())
            .await
            .ok_or_else(|| SavedContainerProblem::NoAnswer {
                engine: program.clone(),
            })?;
        match ran.status {
            Some(0) => {
                let listing = read_listing(engine, &ran.stdout).map_err(|error| {
                    SavedContainerProblem::EngineSaid {
                        engine: program,
                        detail: error.to_string(),
                    }
                })?;
                match listing {
                    Listing::Containers(containers) => return pick(engine, &containers, saved),
                    Listing::DockerIsPodman => docker_is_podman = true,
                }
            }
            Some(NOT_FOUND) if named.is_none() || docker_is_podman => continue,
            Some(NOT_FOUND) => return Err(SavedContainerProblem::NoEngine { engine: program }),
            Some(_) | None => {
                return Err(SavedContainerProblem::EngineSaid {
                    engine: program,
                    detail: first_line(&ran.stderr),
                });
            }
        }
    }
    Err(if docker_is_podman {
        SavedContainerProblem::EngineSaid {
            engine: ContainerEngine::Docker.program().to_owned(),
            detail: NO_PODMAN_BESIDE.to_owned(),
        }
    } else {
        SavedContainerProblem::NoEngines
    })
}

/// The one container of `containers` that `saved` names, as a session's target.
fn pick(
    engine: ContainerEngine,
    containers: &[Container],
    saved: &spelaionssh_config::SavedContainer,
) -> Result<ContainerTarget, SavedContainerProblem> {
    use spelaionssh_config::ContainerFind;
    let (matches, by): (Vec<&Container>, SavedContainerBy) = match &saved.find {
        ContainerFind::Name(name) => (
            containers.iter().filter(|c| &c.name == name).collect(),
            SavedContainerBy::Name { name: name.clone() },
        ),
        ContainerFind::Label { key, value } => (
            containers
                .iter()
                .filter(|c| c.labels.get(key) == Some(value))
                .collect(),
            SavedContainerBy::Label {
                label: format!("{key}={value}"),
            },
        ),
    };
    let names = |list: &[&Container]| list.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    match matches.as_slice() {
        [one] => Ok(ContainerTarget {
            engine,
            name: one.name.clone(),
            session: saved.session.into(),
        }),
        [] => Err(SavedContainerProblem::NotFound {
            engine: engine.program().to_owned(),
            by,
            containers: containers.iter().map(|c| c.name.clone()).collect(),
        }),
        several => Err(SavedContainerProblem::Several {
            by,
            containers: names(several),
        }),
    }
}

/// How long this machine's engine may take to list its containers (SSH-284). Docker on a GitHub
/// Windows runner answers its first listing in 2 to 5 s and the next ones in well under one,
/// but now and then gave the smoke test nothing in 30 s, and the panel said it was asking for
/// ever. Shorter than the smoke test's wait, so an engine that does not answer shows why.
pub const LOCAL_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

/// [`Core::local_containers`], each engine given `limit` to answer.
async fn list_locally(
    engines: &LocalEngines,
    limit: std::time::Duration,
) -> Result<HostContainers, ContainerError> {
    let mut docker_is_podman = false;
    for engine in ContainerEngine::ALL {
        let Some(ran) = run_locally(engines, engine, engine.list_arguments(), Some(limit)).await?
        else {
            continue;
        };
        match ran.status {
            Some(0) => match read_listing(engine, &ran.stdout)? {
                Listing::Containers(containers) => {
                    return Ok(HostContainers::Listed { engine, containers });
                }
                Listing::DockerIsPodman => docker_is_podman = true,
            },
            Some(_) | None => {
                let message = first_line(&ran.stderr);
                if message.to_ascii_lowercase().contains("permission denied") {
                    return Ok(HostContainers::NotAllowed { engine, message });
                }
                return Err(ContainerError::Failed { engine, message });
            }
        }
    }
    none_listed(docker_is_podman)
}

/// What a host is told to have when neither engine listed its containers.
pub(crate) fn none_listed(docker_is_podman: bool) -> Result<HostContainers, ContainerError> {
    if docker_is_podman {
        Err(ContainerError::Failed {
            engine: ContainerEngine::Docker,
            message: NO_PODMAN_BESIDE.to_owned(),
        })
    } else {
        Ok(HostContainers::NoEngine)
    }
}

/// Why nothing is listed where `docker` is Podman and `podman` is not found.
const NO_PODMAN_BESIDE: &str = "it is Podman here, and `podman` is not on the PATH";

/// The engine is not on this machine.
fn not_here(engine: ContainerEngine) -> ContainerError {
    ContainerError::NotHere { engine }
}

/// Runs this machine's `engine` with `args` to its end, no input, with `engines`' `PATH` and
/// variables: `None` when it is not on this machine. Never a shell: the program by its full
/// path, each argument one. Given a `limit`, an engine still running at it is stopped.
async fn run_locally(
    engines: &LocalEngines,
    engine: ContainerEngine,
    args: &[&str],
    limit: Option<std::time::Duration>,
) -> Result<Option<Ran>, ContainerError> {
    let Ok(program) = crate::tools::find_program_on(engine.program(), engines.path.as_deref())
    else {
        return Ok(None);
    };
    let mut command = tokio::process::Command::new(&program);
    command
        .args(args)
        .envs(engines.env.iter().map(|(name, value)| (name, value)))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        // Dropped at the limit: the engine is stopped, not left running.
        .kill_on_drop(true);
    // On Windows, the engine runs without a console window of its own flashing up.
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let running = command.output();
    let output = match limit {
        Some(limit) => tokio::time::timeout(limit, running)
            .await
            .map_err(|_| ContainerError::NoAnswer { engine })?,
        None => running.await,
    }
    .map_err(|error| ContainerError::EngineDidNotStart {
        engine,
        detail: error.to_string(),
    })?;
    Ok(Some(Ran {
        stdout: output.stdout,
        stderr: output.stderr,
        status: output
            .status
            .code()
            .and_then(|code| u32::try_from(code).ok()),
    }))
}

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("it gave no reason")
        .to_owned()
}

/// Docker's `{{json .}}` of one container.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DockerLine {
    #[serde(rename = "ID")]
    id: String,
    names: String,
    image: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    status: String,
    /// `a=b,c=d`.
    #[serde(default)]
    labels: String,
}

/// One container of Podman's `--format json`.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PodmanEntry {
    id: String,
    #[serde(default)]
    names: Vec<String>,
    image: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    labels: Option<BTreeMap<String, String>>,
}

/// What an engine's listing says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Listing {
    /// Its containers, sorted by name.
    Containers(Vec<Container>),
    /// The listing was asked of `docker`, and Podman wrote it: the `podman-docker` package of
    /// Fedora and RHEL gives Podman that name (SSH-400). `podman` is asked next, so that all
    /// that is done with these containers is Podman's: its name, its listing and what its
    /// shells need as they open (SSH-396).
    DockerIsPodman,
}

/// Reads an engine's listing, whoever wrote it. One with no container says nothing of who did.
pub(crate) fn read_listing(
    engine: ContainerEngine,
    output: &[u8],
) -> Result<Listing, ContainerError> {
    match engine {
        ContainerEngine::Docker if written_by_podman(output) => Ok(Listing::DockerIsPodman),
        ContainerEngine::Docker | ContainerEngine::Podman => {
            parse_list(engine, output).map(Listing::Containers)
        }
    }
}

/// Whether the first line of what `docker` listed is a container as Podman writes it, whose id is
/// `Id`: Docker's is `ID`.
fn written_by_podman(output: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Line {
        #[serde(rename = "ID")]
        docker: Option<serde::de::IgnoredAny>,
        #[serde(rename = "Id")]
        podman: Option<serde::de::IgnoredAny>,
    }
    String::from_utf8_lossy(output)
        .lines()
        .find(|line| !line.trim().is_empty())
        .and_then(|line| serde_json::from_str::<Line>(line).ok())
        .is_some_and(|line| line.docker.is_none() && line.podman.is_some())
}

/// The containers in an engine's listing, sorted by name.
fn parse_list(engine: ContainerEngine, output: &[u8]) -> Result<Vec<Container>, ContainerError> {
    let text = String::from_utf8_lossy(output);
    let unreadable = |error: serde_json::Error| ContainerError::Failed {
        engine,
        message: format!("its listing could not be read: {error}"),
    };
    let mut containers = match engine {
        ContainerEngine::Docker => text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let line: DockerLine = serde_json::from_str(line).map_err(unreadable)?;
                Ok(Container {
                    name: line
                        .names
                        .split(',')
                        .next()
                        .unwrap_or_default()
                        .trim_start_matches('/')
                        .to_owned(),
                    state: ContainerState::of(&line.state),
                    labels: line
                        .labels
                        .split(',')
                        .filter(|pair| !pair.is_empty())
                        .map(|pair| match pair.split_once('=') {
                            Some((name, value)) => (name.to_owned(), value.to_owned()),
                            None => (pair.to_owned(), String::new()),
                        })
                        .collect(),
                    id: line.id,
                    image: line.image,
                    status: line.status,
                })
            })
            .collect::<Result<Vec<_>, ContainerError>>()?,
        ContainerEngine::Podman => {
            let entries: Vec<PodmanEntry> = if text.trim().is_empty() {
                Vec::new()
            } else {
                serde_json::from_str(&text).map_err(unreadable)?
            };
            entries
                .into_iter()
                .map(|entry| Container {
                    name: entry
                        .names
                        .first()
                        .map(|name| name.trim_start_matches('/').to_owned())
                        .unwrap_or_default(),
                    state: ContainerState::of(&entry.state),
                    labels: entry.labels.unwrap_or_default(),
                    id: entry.id,
                    image: entry.image,
                    status: entry.status,
                })
                .collect()
        }
    };
    containers.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(containers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_with_no_engine_has_none_installed() {
        let empty = spelaionssh_testing::folder();
        let engines = LocalEngines {
            path: Some(empty.path().as_os_str().to_owned()),
            env: Vec::new(),
        };
        assert_eq!(engines.installed(), None);
    }

    #[test]
    fn podman_is_installed_where_docker_is_not() {
        let dir = spelaionssh_testing::folder();
        let name = if cfg!(windows) {
            "podman.exe"
        } else {
            "podman"
        };
        let program = dir.path().join(name);
        std::fs::write(&program, b"").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let engines = LocalEngines {
            path: Some(dir.path().as_os_str().to_owned()),
            env: Vec::new(),
        };
        assert_eq!(engines.installed(), Some(ContainerEngine::Podman));
    }

    /// A stand-in `docker`, alone on a `PATH` of its own, that answers nothing for 2 s and then
    /// leaves a `docker.late` file beside itself.
    fn slow_engine(dir: &std::path::Path) -> LocalEngines {
        let (name, text) = if cfg!(windows) {
            (
                "docker.cmd",
                "@ping -n 3 127.0.0.1 > nul\r\n@echo late> \"%~dp0docker.late\"\r\n",
            )
        } else {
            ("docker", "#!/bin/sh\nsleep 2\necho late > \"$0.late\"\n")
        };
        crate::stand_in::write_program(&dir.join(name), text);
        LocalEngines {
            path: Some(dir.as_os_str().to_owned()),
            env: Vec::new(),
        }
    }

    /// SSH-284: an engine that does not answer is stopped at the limit, and says so, rather
    /// than leaving the window asking for ever.
    #[tokio::test]
    async fn an_engine_that_does_not_answer_is_stopped_and_says_so() {
        let dir = spelaionssh_testing::folder();
        let engines = slow_engine(dir.path());
        let started = std::time::Instant::now();
        let listed = list_locally(&engines, std::time::Duration::from_millis(500)).await;
        assert!(
            matches!(
                &listed,
                Err(error @ ContainerError::NoAnswer { engine: ContainerEngine::Docker })
                    if error.to_string() == "docker did not answer within 20 s, and was stopped"
            ),
            "{listed:?}"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        // Stopped, not left running: it never got to its last line.
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
        assert!(!dir.path().join("docker.late").exists());
    }

    /// The same engine, given the time it takes, is waited for: the limit stops only an engine
    /// still running at it.
    #[tokio::test]
    async fn an_engine_that_answers_within_the_limit_is_waited_for() {
        let dir = spelaionssh_testing::folder();
        let engines = slow_engine(dir.path());
        let listed = list_locally(&engines, std::time::Duration::from_secs(15)).await;
        // It prints nothing and ends well: an empty listing.
        assert!(
            matches!(&listed, Ok(HostContainers::Listed { engine: ContainerEngine::Docker, containers }) if containers.is_empty()),
            "{listed:?}"
        );
        assert!(dir.path().join("docker.late").exists());
    }

    /// A `PATH` whose `docker` runs Podman, as the `podman-docker` package leaves it: its line on
    /// the error output, and Podman's words for what is asked; and `podman` itself, if asked for.
    fn podman_as_docker(dir: &std::path::Path, with_podman: bool) -> LocalEngines {
        let line = r#"{"Id":"c3d4","Image":"localhost/app:1","Labels":{"tier":"web"},"Names":["web"],"State":"running","Status":"Up 5 seconds"}"#;
        let (docker, podman) = if cfg!(windows) {
            (
                format!("@echo Emulate Docker CLI using podman. 1>&2\r\n@echo {line}\r\n"),
                format!("@echo [{line}]\r\n"),
            )
        } else {
            (
                format!("#!/bin/sh\necho 'Emulate Docker CLI using podman.' >&2\necho '{line}'\n"),
                format!("#!/bin/sh\necho '[{line}]'\n"),
            )
        };
        let name = |program: &str| {
            if cfg!(windows) {
                format!("{program}.cmd")
            } else {
                program.to_owned()
            }
        };
        crate::stand_in::write_program(&dir.join(name("docker")), &docker);
        if with_podman {
            crate::stand_in::write_program(&dir.join(name("podman")), &podman);
        }
        LocalEngines {
            path: Some(dir.as_os_str().to_owned()),
            env: Vec::new(),
        }
    }

    /// SSH-400: what is listed is `podman`'s, so its shells are Podman's too, and get no size
    /// while they open (SSH-396).
    #[tokio::test]
    async fn a_docker_that_is_podman_counts_as_podman() {
        let dir = spelaionssh_testing::folder();
        let engines = podman_as_docker(dir.path(), true);
        let listed = list_locally(&engines, LOCAL_LIMIT).await;
        let Ok(HostContainers::Listed { engine, containers }) = &listed else {
            panic!("{listed:?}");
        };
        assert_eq!(*engine, ContainerEngine::Podman);
        assert_eq!(containers.len(), 1);
        assert_eq!(containers[0].name, "web");
        assert_eq!(
            containers[0].labels.get("tier").map(String::as_str),
            Some("web")
        );
        assert_eq!(engine.early_size(), EarlySize::Held);
    }

    #[tokio::test]
    async fn a_docker_that_is_podman_with_no_podman_beside_it_says_so() {
        let dir = spelaionssh_testing::folder();
        let engines = podman_as_docker(dir.path(), false);
        let listed = list_locally(&engines, LOCAL_LIMIT).await;
        assert_eq!(
            listed.unwrap_err().to_string(),
            "docker said: it is Podman here, and `podman` is not on the PATH"
        );
    }

    #[test]
    fn a_name_is_checked_before_it_reaches_a_command() {
        for good in ["web", "web-1", "app_2.blue", "a", "0123456789abcdef"] {
            assert_eq!(container_name(good), Ok(good));
        }
        for hostile in [
            "",
            "-rm",
            "--all",
            "web; touch pwned",
            "a'b; touch pwned-$(id -u) #",
            "$(id)",
            "`id`",
            "a b",
            "web\nid",
            "/web",
            ".web",
            "wéb",
            &"a".repeat(129),
        ] {
            assert!(
                matches!(
                    container_name(hostile),
                    Err(ContainerError::InvalidName { .. })
                ),
                "{hostile:?}"
            );
        }
    }

    #[test]
    fn a_local_session_s_arguments_are_the_same_fixed_parts_as_a_list() {
        let shell = ContainerTarget {
            engine: ContainerEngine::Podman,
            name: "app".into(),
            session: ContainerSession::Shell,
        };
        assert_eq!(
            shell.arguments().unwrap(),
            ["exec", "-it", "app", "sh", "-c", SHELL_BODY, "sh"]
        );
        // The shell's mark goes after each list, when a life of the session starts.
        let crate::local::LocalContainer::Shell { ends, early_size } = shell.local().unwrap()
        else {
            panic!("a shell has to be ended");
        };
        assert_eq!(ends, ["exec", "app", "sh", "-c", END_BODY, "sh"]);
        assert_eq!(early_size, EarlySize::Held);
        let logs = ContainerTarget {
            session: ContainerSession::Logs,
            ..shell.clone()
        };
        assert_eq!(
            logs.arguments().unwrap(),
            ["logs", "--follow", "--tail", "500", "app"]
        );
        // A hostile name never reaches the list.
        let hostile = ContainerTarget {
            name: "--privileged".into(),
            ..shell
        };
        assert!(matches!(
            hostile.arguments(),
            Err(ContainerError::InvalidName { .. })
        ));
    }

    #[test]
    fn a_session_s_command_is_fixed_parts_and_the_checked_name() {
        let target = |engine, name: &str, session| ContainerTarget {
            engine,
            name: name.into(),
            session,
        };
        assert_eq!(
            target(ContainerEngine::Docker, "web", ContainerSession::Shell).command(ShellMark::of(7)),
            Ok("docker exec -it web sh -c 'export SPELAION_SESSION=$1.$$.; if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi' sh 7".into())
        );
        assert_eq!(
            target(ContainerEngine::Podman, "web", ContainerSession::Logs)
                .command(ShellMark::of(7)),
            Ok("podman logs --follow --tail 500 web".into())
        );
        assert_eq!(
            target(ContainerEngine::Docker, "web", ContainerSession::Logs).running_command(),
            Ok("docker inspect --format '{{.State.Running}}' web".into())
        );
        // The script holds no backslash and no `!`: every shell reads it alike (ADR-022).
        let shell = target(ContainerEngine::Docker, "web", ContainerSession::Shell)
            .command(ShellMark::of(7))
            .unwrap();
        assert!(!shell.contains('\\') && !shell.contains('!'), "{shell}");
        for hostile in ["web; id", "-it", "$(id)"] {
            assert!(
                target(ContainerEngine::Docker, hostile, ContainerSession::Shell)
                    .command(ShellMark::of(7))
                    .is_err()
            );
        }
    }

    #[test]
    fn docker_s_listing_is_read_line_by_line() {
        let output = br#"{"Command":"\"sh\"","ID":"b1c2","Image":"alpine:3","Labels":"tier=web,team=ops","Names":"web","State":"running","Status":"Up 3 minutes"}
{"ID":"a0f1","Image":"redis","Labels":"","Names":"cache,cache-alias","State":"exited","Status":"Exited (0) 2 hours ago"}
"#;
        let containers = parse_list(ContainerEngine::Docker, output).unwrap();
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "cache");
        assert_eq!(containers[0].state, ContainerState::Exited);
        assert!(containers[0].labels.is_empty());
        assert_eq!(containers[1].name, "web");
        assert_eq!(containers[1].state, ContainerState::Running);
        assert_eq!(
            containers[1].labels.get("tier").map(String::as_str),
            Some("web")
        );
        assert_eq!(containers[1].status, "Up 3 minutes");
    }

    #[test]
    fn podman_s_listing_is_one_array() {
        let output = br#"[{"Id":"c3d4","Names":["db"],"Image":"docker.io/library/postgres:16","State":"running","Status":"Up 5 seconds","Labels":{"app":"db"}},
            {"Id":"e5f6","Names":["job"],"Image":"busybox","State":"created","Labels":null}]"#;
        let containers = parse_list(ContainerEngine::Podman, output).unwrap();
        assert_eq!(
            containers
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["db", "job"]
        );
        assert_eq!(
            containers[0].labels.get("app").map(String::as_str),
            Some("db")
        );
        assert_eq!(containers[1].state, ContainerState::Created);
        assert_eq!(
            parse_list(ContainerEngine::Podman, b"").unwrap(),
            Vec::new()
        );
        assert!(parse_list(ContainerEngine::Podman, b"not json").is_err());
    }
}
