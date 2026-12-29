//! Agents in containers and pods (SSH-106, CONT-12, ADR-011, ADR-015): the capabilities of a
//! server (running commands, reading files, writing files) for the containers of a host's
//! Docker or Podman, and for the pods of a cluster entry. Each is turned on alone in the
//! person's `ssh/agents.toml` ([`spelaionssh_config::AgentTarget`]): access to a server never
//! reaches its containers, nor theirs the server, and a cluster entry gives only the pods it
//! means.
//!
//! Every call is checked and audited as a server's is ([`crate::Core::agent_audited`]), the
//! entry naming the container or the pod it ran in. The host is reached on an agent's channel,
//! which asks nothing, and a host that runs one of the person's tools before connecting is
//! refused. Where the person approves every agent's write (ADR-039) a command and a file written
//! wait for them, as a server's do ([`crate::Core::agent_approved`]).
//!
//! **How a call runs inside.** Everything runs the container's own `sh`:
//! - a command is written to that `sh`'s input, never to a command line, so the line the host's
//!   shell reads is ADR-022's: a fixed program (`docker`, `podman`, `kubectl`), fixed options
//!   and checked names written bare (`docker exec -i web-1 sh`);
//! - a file is read or written by a fixed script (in single quotes, with no quote, backslash
//!   or `!`), its path a quoted word after the script, sent only to a host whose login shell
//!   answered ADR-022's probe as a POSIX shell does; the content written goes on the input;
//! - for a cluster reached by the person's own `kubectl`, the same words are its list of
//!   arguments, which no shell reads.
//!
//! Results are bounded in size and time, like a server's. What the container's programs print
//! goes to the agent as data, never to the audit: a failure is audited in the core's words.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use spelaionssh_config::{
    ClusterKey, Config, ConnectionKey, KubernetesSettings, ResolvedCluster, ResolvedConnection,
};
use spelaionssh_store::ConnectionRef;

use crate::Core;
use crate::agents::{
    Admitted, AgentError, AuditAction, AuditLog, Audited, Capability, CommandExit, CommandLimits,
    CommandOutput, Failure, FileContent, FileLimits, Record, Written, connection_ref, every_agent,
    same_server,
};
use crate::approval::{ApprovalCall, ApprovalTarget, Asking, NotApproved, Withdrawal};
use crate::containers::{
    ContainerEngine, HostContainers, Listing, container_name, none_listed, read_listing,
};
use crate::files::{RemotePath, SHELL_PROBE, quote, reads_quotes_as_posix};
use crate::kube::{Kubectl, Pod, PodTarget};

/// How long reading or writing a file in a container or a pod may take.
const FILE_TIME: Duration = Duration::from_secs(60);

/// Reads the regular file `$1`: 3 when there is nothing there, 4 when it is not a regular
/// file, 5 when it cannot be read. A constant with no single quote, no backslash and no `!`.
const READ: &str = "[ -e \"$1\" ] || exit 3; [ -f \"$1\" ] || exit 4; [ -r \"$1\" ] || exit 5; \
                    exec cat -- \"$1\"";

/// Writes its input to `$1` under a name beside it, then renames it over `$1`: 6 when it could
/// not be written there, 7 when it could not be put in place. Nothing partial is left under
/// either name. A constant like [`READ`].
const WRITE: &str = "cat > \"$1.spelaion-part\" || { rm -f -- \"$1.spelaion-part\"; exit 6; }; \
                     mv -f -- \"$1.spelaion-part\" \"$1\" || \
                     { rm -f -- \"$1.spelaion-part\"; exit 7; }";

/// One word of what runs inside: written in the code, or a path the agent named.
enum Word {
    Fixed(&'static str),
    Path(String),
}

/// Where a call runs: through a host's engine or `kubectl` on an agent's channel, or through
/// the person's own `kubectl` on this machine.
enum Within {
    /// `prefix` is the fixed start of the host's command line, every name in it checked and
    /// written bare (`docker exec -i web-1`); the words follow it.
    Host {
        connection: Box<ResolvedConnection>,
        prefix: String,
    },
    /// `args` go to the person's `kubectl`, then `--`, then the words, as a list.
    Local {
        program: PathBuf,
        kubeconfig: Option<PathBuf>,
        args: Vec<String>,
    },
}

/// Whether `word` may be written bare to a POSIX shell: only letters, digits and `_ . / : @ = ,
/// -`, none of which it interprets there.
fn bare(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./:@=,-".contains(c))
}

impl Within {
    /// Runs `words` inside, `input` written to them, within `limits`.
    async fn run(
        &self,
        core: &Core,
        words: &[Word],
        input: Vec<u8>,
        limits: CommandLimits,
    ) -> Result<CommandOutput, Failure> {
        match self {
            Within::Local {
                program,
                kubeconfig,
                args,
            } => {
                let mut all = args.clone();
                all.push("--".into());
                all.extend(words.iter().map(|word| match word {
                    Word::Fixed(fixed) => (*fixed).to_owned(),
                    Word::Path(path) => path.clone(),
                }));
                crate::kube::exec_here(program, kubeconfig.as_deref(), &all, input, limits)
                    .await
                    .map_err(Failure::from)
            }
            Within::Host { connection, prefix } => {
                let mut line = prefix.clone();
                let mut quoted = false;
                for word in words {
                    line.push(' ');
                    match word {
                        Word::Fixed(fixed) if bare(fixed) => line.push_str(fixed),
                        Word::Fixed(fixed) => {
                            debug_assert!(!fixed.contains(['\'', '\\', '!']));
                            quoted = true;
                            line.push('\'');
                            line.push_str(fixed);
                            line.push('\'');
                        }
                        Word::Path(path) => {
                            quoted = true;
                            let written = quote(&RemotePath::new(path.as_bytes().to_vec()))
                                .map_err(|error| Failure::from(error.to_string()))?;
                            line.push_str(&written);
                        }
                    }
                }
                if quoted {
                    // ADR-022: a quoted word goes only to a login shell that reads it as a
                    // POSIX shell does.
                    let probe = core
                        .agent_ran(connection, SHELL_PROBE, Vec::new(), PROBE_LIMITS)
                        .await
                        .map_err(Failure::from)?;
                    let status = match probe.exit {
                        CommandExit::Status(status) => status,
                        CommandExit::Signal(_) | CommandExit::Unknown => u32::MAX,
                    };
                    if !reads_quotes_as_posix(status, &probe.stdout) {
                        return Err(Failure::from(
                            "the host's login shell does not read commands as a POSIX shell \
                             does, so files in its containers are not reached"
                                .to_owned(),
                        ));
                    }
                }
                core.agent_ran(connection, &line, input, limits)
                    .await
                    .map_err(Failure::from)
            }
        }
    }
}

/// The probe's bounds: it says six bytes at once.
const PROBE_LIMITS: CommandLimits = CommandLimits {
    output_bytes: 64,
    timeout: Duration::from_secs(20),
};

/// The bounds of a fixed question to a host (an engine's version).
const QUESTION_LIMITS: CommandLimits = CommandLimits {
    output_bytes: 4096,
    timeout: Duration::from_secs(20),
};

/// The bounds of a listing.
const LISTING_LIMITS: CommandLimits = CommandLimits {
    output_bytes: 16 * 1024 * 1024,
    timeout: Duration::from_secs(30),
};

/// The exit status of a program the host's shell did not find.
const NOT_FOUND: u32 = 127;

/// The pods of a cluster entry, as an agent reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodListing {
    pub pods: Vec<Pod>,
}

impl Audited for PodListing {
    fn audit_message(&self) -> String {
        format!("{} pods", self.pods.len())
    }
}

impl Audited for HostContainers {
    fn audit_message(&self) -> String {
        match self {
            HostContainers::Listed { engine, containers } => {
                format!("{} containers of {}", containers.len(), engine.program())
            }
            HostContainers::NoEngine => "neither docker nor podman is on the host".to_owned(),
            HostContainers::NotAllowed { engine, .. } => {
                format!("the account may not use {}", engine.program())
            }
        }
    }
}

/// A container named by an agent, in the audit's words; the name as given, cut to the longest a
/// container's can be.
pub(crate) fn container_place(name: &str) -> String {
    let name: String = name
        .chars()
        .take(crate::containers::MAX_CONTAINER_NAME)
        .collect();
    format!("container {name}")
}

/// A pod named by an agent, in the audit's words.
pub(crate) fn pod_place(pod: &str, container: Option<&str>) -> String {
    let pod: String = pod.chars().take(253).collect();
    match container {
        Some(container) => {
            let container: String = container.chars().take(63).collect();
            format!("pod {pod} (container {container})")
        }
        None => format!("pod {pod}"),
    }
}

pub(crate) fn cluster_ref(key: &ClusterKey) -> ConnectionRef {
    ConnectionRef {
        folder: key.folder.as_ref().map(|root| root.as_path().to_path_buf()),
        id: key.id.clone(),
    }
}

/// How a host's containers are named in a refusal.
pub(crate) fn containers_of(key: &ConnectionKey) -> String {
    format!("the containers of {}", key.id)
}

/// How a cluster entry's pods are named in a refusal.
pub(crate) fn pods_of(key: &ClusterKey) -> String {
    format!("the pods of the cluster {}", key.id)
}

/// Where a pod call goes, once its gate let it through: the entry resolved, and what reaches it.
/// Two of them equal but for their host's agent access are the same place ([`same_pods`]).
struct PodGate {
    cluster: ResolvedCluster,
    way: PodWay,
}

/// The `kubectl` that reaches a cluster entry.
enum PodWay {
    /// The one of its host, resolved under its own trust.
    Host(Box<ResolvedConnection>),
    /// This machine's, as the person's settings name it.
    Local(KubernetesSettings),
}

impl PodGate {
    /// The `kubectl` to run; refused when this machine has none.
    fn kubectl(&self, core: &Core) -> Result<Kubectl, AgentError> {
        match &self.way {
            PodWay::Host(host) => Ok(Kubectl::for_agent_on_host(core, (**host).clone())),
            PodWay::Local(settings) => {
                Kubectl::from_settings(settings).map_err(|error| AgentError::Failed {
                    message: error.to_string(),
                })
            }
        }
    }
}

/// Whether `now` is the place the person was `asked` about.
fn same_pods(asked: &PodGate, now: &PodGate) -> bool {
    let same_way = match (&asked.way, &now.way) {
        (PodWay::Host(asked), PodWay::Host(now)) => same_server(asked, now),
        (PodWay::Local(asked), PodWay::Local(now)) => asked == now,
        (PodWay::Host(_), PodWay::Local(_)) | (PodWay::Local(_), PodWay::Host(_)) => false,
    };
    same_way && asked.cluster == now.cluster
}

/// Whether agents may use `capability` in `host`'s containers (with `None`, whether they see
/// them at all), and the host resolved.
fn container_gate(
    config: &Config,
    host: &ConnectionKey,
    action: AuditAction,
    capability: Option<Capability>,
) -> Result<Admitted<ResolvedConnection>, AgentError> {
    let every = every_agent(config, action, capability)?;
    let id = host.id.to_string();
    let access = config.agent_container_access(host);
    if !access.any() {
        return Err(AgentError::ContainersNotVisible { id });
    }
    if let Some(capability) = capability
        && !capability.granted(access)
    {
        return Err(AgentError::NotGranted {
            id: containers_of(host),
            capability: capability.name(),
        });
    }
    let connection = config.resolve(host).map_err(AgentError::NotResolved)?;
    // A tool of the person's runs only for a connection they asked for (ADR-018).
    if let Some(before) = &connection.before_connect {
        return Err(AgentError::RunsBeforeConnecting {
            id,
            tool: before.name.clone(),
        });
    }
    // Containers have no approval of their own: only every agent's write is asked.
    Ok(every.admit(connection, false))
}

/// Whether agents may use `capability` in `key`'s pods, and how they are reached: with
/// `settings` when it is by this machine's `kubectl`.
fn pod_gate(
    config: &Config,
    key: &ClusterKey,
    action: AuditAction,
    capability: Option<Capability>,
    settings: &KubernetesSettings,
) -> Result<Admitted<PodGate>, AgentError> {
    let every = every_agent(config, action, capability)?;
    let access = config.agent_cluster_access(key);
    if !access.any() {
        return Err(AgentError::ClusterNotVisible { id: key.id.clone() });
    }
    if let Some(capability) = capability
        && !capability.granted(access)
    {
        return Err(AgentError::NotGranted {
            id: pods_of(key),
            capability: capability.name(),
        });
    }
    let cluster = config
        .resolve_cluster(key)
        .map_err(AgentError::ClusterNotResolved)?;
    let way = match &cluster.server {
        Some(server) => {
            let host = config.resolve(server).map_err(AgentError::NotResolved)?;
            if let Some(before) = &host.before_connect {
                return Err(AgentError::RunsBeforeConnecting {
                    id: server.id.to_string(),
                    tool: before.name.clone(),
                });
            }
            PodWay::Host(Box::new(host))
        }
        None => PodWay::Local(settings.clone()),
    };
    // Pods have no approval of their own: only every agent's write is asked.
    Ok(every.admit(PodGate { cluster, way }, false))
}

/// What a call inside is, whichever container or pod it is for.
struct Inside {
    client: String,
    capability: Capability,
    action: AuditAction,
    /// What the audit says of it.
    request: String,
    /// What the person approves, when they must; `None` for reading.
    asked: Option<ApprovalCall>,
    withdrawal: Withdrawal,
}

impl Inside {
    fn runs(client: &str, command: &str, withdrawal: Withdrawal) -> Self {
        Self {
            client: client.to_owned(),
            capability: Capability::RunCommands,
            action: AuditAction::RunCommand,
            request: command.to_owned(),
            asked: Some(ApprovalCall::RunCommand {
                command: command.to_owned(),
            }),
            withdrawal,
        }
    }

    fn reads(client: &str, path: &str) -> Self {
        Self {
            client: client.to_owned(),
            capability: Capability::ReadFiles,
            action: AuditAction::ReadFile,
            request: path.to_owned(),
            asked: None,
            withdrawal: Withdrawal::never(),
        }
    }

    fn writes(client: &str, path: &str, content: &[u8], withdrawal: Withdrawal) -> Self {
        Self {
            client: client.to_owned(),
            capability: Capability::WriteFiles,
            action: AuditAction::WriteFile,
            request: format!("{path} ({} bytes)", content.len()),
            asked: Some(ApprovalCall::WriteFile {
                path: path.to_owned(),
                bytes: content.len() as u64,
            }),
            withdrawal,
        }
    }
}

impl Core {
    /// What a call inside runs on, once the person approved it if they must
    /// ([`Core::agent_approved`]), on `target`.
    async fn inside_approved<C>(
        &self,
        audit: &dyn AuditLog,
        inside: &mut Inside,
        admitted: Admitted<C>,
        target: impl FnOnce(&C) -> ApprovalTarget,
        gate: impl FnOnce(&Config) -> Result<Admitted<C>, AgentError>,
        same: impl FnOnce(&C, &C) -> bool,
    ) -> Result<C, AgentError> {
        let call = match (inside.asked.take(), admitted.approval) {
            (Some(call), _) => call,
            // Reading: nothing to approve, wherever it is.
            (None, None) => return Ok(admitted.on),
            (None, Some(_)) => {
                return Err(NotApproved::Untrusted.refusal(&target(&admitted.on)));
            }
        };
        let asking = |on: &C| Asking {
            client: inside.client.clone(),
            target: target(on),
            action: inside.action,
            request: inside.request.clone(),
            call,
        };
        self.agent_approved(audit, admitted, asking, &mut inside.withdrawal, gate, same)
            .await
    }

    /// The containers of `host`'s Docker, else its Podman, for an agent (CONT-12): visible
    /// when any capability is on for the host's containers. Audited.
    pub async fn agent_containers(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        host: ConnectionKey,
    ) -> Result<HostContainers, AgentError> {
        // Listing needs no single capability, only that agents see the containers.
        let started = Instant::now();
        let checked = self
            .with_config(|config| container_gate(config, &host, AuditAction::ListContainers, None))
            .map(|admitted| admitted.on);
        let record = Record {
            started,
            client: client.to_owned(),
            connection: Some(connection_ref(&host)),
            cluster: None,
            inside: None,
            action: AuditAction::ListContainers,
            request: String::new(),
        };
        self.agent_audited(audit, record, checked, |connection| async move {
            let in_words =
                |error: crate::containers::ContainerError| Failure::from(error.to_string());
            let mut docker_is_podman = false;
            for engine in ContainerEngine::ALL {
                let ran = self
                    .agent_ran(
                        &connection,
                        engine.list_command(),
                        Vec::new(),
                        LISTING_LIMITS,
                    )
                    .await
                    .map_err(Failure::from)?;
                match ran.exit {
                    CommandExit::Status(0) => {
                        match read_listing(engine, &ran.stdout).map_err(in_words)? {
                            Listing::Containers(containers) => {
                                return Ok(HostContainers::Listed { engine, containers });
                            }
                            Listing::DockerIsPodman => docker_is_podman = true,
                        }
                    }
                    CommandExit::Status(NOT_FOUND) => {}
                    CommandExit::Status(_) | CommandExit::Signal(_) | CommandExit::Unknown => {
                        let message = crate::containers::first_line(&ran.stderr);
                        if message.to_ascii_lowercase().contains("permission denied") {
                            return Ok(HostContainers::NotAllowed { engine, message });
                        }
                        return Err(Failure::new(
                            format!("{} said: {message}", engine.program()),
                            format!("{} could not list the containers", engine.program()),
                        ));
                    }
                }
            }
            none_listed(docker_is_podman).map_err(in_words)
        })
        .await
    }

    /// The engine to run: the one named, else the host's `docker`, else its `podman`.
    async fn engine_of(
        &self,
        connection: &ResolvedConnection,
        named: Option<ContainerEngine>,
    ) -> Result<ContainerEngine, Failure> {
        if let Some(engine) = named {
            return Ok(engine);
        }
        for engine in ContainerEngine::ALL {
            // ADR-022: a fixed program and a fixed option.
            let asked = format!("{} --version", engine.program());
            let ran = self
                .agent_ran(connection, &asked, Vec::new(), QUESTION_LIMITS)
                .await
                .map_err(Failure::from)?;
            if ran.exit != CommandExit::Status(NOT_FOUND) {
                return Ok(engine);
            }
        }
        Err(Failure::from(
            "neither docker nor podman is on the host's PATH for this account".to_owned(),
        ))
    }

    /// One call in a container of `host`: gated by its capability, approved where the person
    /// must, audited naming the container, `run` given where it runs.
    async fn in_container<T, Fut>(
        &self,
        audit: &dyn AuditLog,
        host: ConnectionKey,
        engine: Option<ContainerEngine>,
        container: &str,
        mut inside: Inside,
        run: impl FnOnce(Within) -> Fut,
    ) -> Result<T, AgentError>
    where
        T: Audited,
        Fut: std::future::Future<Output = Result<T, Failure>>,
    {
        let started = Instant::now();
        let record = Record {
            started,
            client: inside.client.clone(),
            connection: Some(connection_ref(&host)),
            cluster: None,
            inside: Some(container_place(container)),
            action: inside.action,
            request: inside.request.clone(),
        };
        let (action, capability) = (inside.action, Some(inside.capability));
        let admitted = self
            .with_config(|config| container_gate(config, &host, action, capability))
            .and_then(|admitted| {
                let name = container_name(container).map_err(|error| AgentError::Failed {
                    message: error.to_string(),
                })?;
                Ok((admitted, name.to_owned()))
            });
        let checked = match admitted {
            Ok((admitted, name)) => {
                let target = |connection: &ResolvedConnection| ApprovalTarget::Container {
                    connection: host.clone(),
                    name: connection.name.clone(),
                    engine,
                    container: name.clone(),
                };
                self.inside_approved(
                    audit,
                    &mut inside,
                    admitted,
                    target,
                    |now| container_gate(now, &host, action, capability),
                    same_server,
                )
                .await
                .map(|connection| (connection, name))
            }
            Err(refused) => Err(refused),
        };
        self.agent_audited(audit, record, checked, |(connection, name)| async move {
            let engine = self.engine_of(&connection, engine).await?;
            // ADR-022: the fixed program and option, and the checked name written bare.
            let prefix = format!("{} exec -i {name}", engine.program());
            run(Within::Host {
                connection: Box::new(connection),
                prefix,
            })
            .await
        })
        .await
    }

    /// Runs `command` in the container `container` of `host` for an agent (running commands
    /// in the host's containers): the container's `sh` reads it, without a terminal, and it
    /// reads end of file after it. `engine`: the host's `docker`, else its `podman`, when
    /// `None`. Where the person approves every agent's write (ADR-039) it runs only once they
    /// approved it in the app; `withdrawal` ends when the agent's client gives up on the call.
    #[allow(clippy::too_many_arguments)]
    pub async fn agent_run_in_container(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        host: ConnectionKey,
        engine: Option<ContainerEngine>,
        container: &str,
        command: &str,
        limits: CommandLimits,
        withdrawal: Withdrawal,
    ) -> Result<CommandOutput, AgentError> {
        let input = command_input(command);
        self.in_container(
            audit,
            host,
            engine,
            container,
            Inside::runs(client, command, withdrawal),
            |within| async move { within.run(self, &[Word::Fixed("sh")], input, limits).await },
        )
        .await
    }

    /// Reads a file in the container `container` of `host` for an agent (reading files in the
    /// host's containers): whole, up to the limit.
    #[allow(clippy::too_many_arguments)]
    pub async fn agent_read_container_file(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        host: ConnectionKey,
        engine: Option<ContainerEngine>,
        container: &str,
        path: &str,
        limits: FileLimits,
    ) -> Result<FileContent, AgentError> {
        let path = path.to_owned();
        self.in_container(
            audit,
            host,
            engine,
            container,
            Inside::reads(client, &path),
            |within| async move { read_inside(self, &within, &path, limits).await },
        )
        .await
    }

    /// Writes `content` to a file in the container `container` of `host` for an agent (writing
    /// files in the host's containers): under a name beside it, renamed over it once whole.
    /// Approved first where a command in it is.
    #[allow(clippy::too_many_arguments)]
    pub async fn agent_write_container_file(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        host: ConnectionKey,
        engine: Option<ContainerEngine>,
        container: &str,
        path: &str,
        content: Vec<u8>,
        limits: FileLimits,
        withdrawal: Withdrawal,
    ) -> Result<Written, AgentError> {
        let path = path.to_owned();
        self.in_container(
            audit,
            host,
            engine,
            container,
            Inside::writes(client, &path, &content, withdrawal),
            |within| async move { write_inside(self, &within, &path, content, limits).await },
        )
        .await
    }

    /// The pods of the cluster entry `cluster` for an agent (CONT-12): those it means, in its
    /// context and namespace; visible when any capability is on for it. Audited.
    pub async fn agent_pods(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        cluster: ClusterKey,
        settings: &KubernetesSettings,
    ) -> Result<PodListing, AgentError> {
        let started = Instant::now();
        let checked = self
            .with_config(|config| pod_gate(config, &cluster, AuditAction::ListPods, None, settings))
            .and_then(|admitted| {
                let kubectl = admitted.on.kubectl(self)?;
                Ok((admitted.on, kubectl))
            });
        let record = Record {
            started,
            client: client.to_owned(),
            connection: None,
            cluster: Some(cluster_ref(&cluster)),
            inside: None,
            action: AuditAction::ListPods,
            request: String::new(),
        };
        self.agent_audited(audit, record, checked, |(gate, kubectl)| async move {
            let pods = kubectl
                .cluster_pods(&gate.cluster)
                .await
                .map_err(kube_failure)?;
            Ok(PodListing { pods })
        })
        .await
    }

    /// One call in a pod of `cluster`: gated by its capability, approved where the person must,
    /// the pod checked to be one of those the entry means now, audited naming the pod.
    #[allow(clippy::too_many_arguments)]
    async fn in_pod<T, Fut>(
        &self,
        audit: &dyn AuditLog,
        cluster: ClusterKey,
        settings: &KubernetesSettings,
        pod: &str,
        container: Option<&str>,
        mut inside: Inside,
        run: impl FnOnce(Within) -> Fut,
    ) -> Result<T, AgentError>
    where
        T: Audited,
        Fut: std::future::Future<Output = Result<T, Failure>>,
    {
        let started = Instant::now();
        let record = Record {
            started,
            client: inside.client.clone(),
            connection: None,
            cluster: Some(cluster_ref(&cluster)),
            inside: Some(pod_place(pod, container)),
            action: inside.action,
            request: inside.request.clone(),
        };
        let (action, capability) = (inside.action, Some(inside.capability));
        // What `kubectl` is given, every name checked; refused before the person is asked when
        // one is not a name, or this machine has no `kubectl`.
        let ready = |gate: PodGate| {
            let target = PodTarget {
                context: gate.cluster.context.clone(),
                namespace: gate.cluster.namespace.clone(),
                pod: pod.to_owned(),
                container: container.map(str::to_owned),
                session: crate::containers::ContainerSession::Shell,
            };
            let args = target.args().map_err(|error| AgentError::Failed {
                message: error.to_string(),
            })?;
            let kubectl = gate.kubectl(self)?;
            Ok((gate, kubectl, args))
        };
        let admitted = self
            .with_config(|config| pod_gate(config, &cluster, action, capability, settings))
            .and_then(|admitted| admitted.and_with(ready));
        let checked = match admitted {
            Ok(admitted) => {
                let target = |ready: &(PodGate, Kubectl, Vec<String>)| ApprovalTarget::Pod {
                    cluster: cluster.clone(),
                    name: ready.0.cluster.name.clone(),
                    pod: pod.to_owned(),
                    container: container.map(str::to_owned),
                };
                self.inside_approved(
                    audit,
                    &mut inside,
                    admitted,
                    target,
                    |now| {
                        // The settings too, as their file is now.
                        let settings = spelaionssh_config::load_settings(now.personal_folder())
                            .map(|settings| settings.kubernetes)
                            .unwrap_or_default();
                        pod_gate(now, &cluster, action, capability, &settings)?.and_with(ready)
                    },
                    |asked, now| same_pods(&asked.0, &now.0),
                )
                .await
            }
            Err(refused) => Err(refused),
        };
        let id = cluster.id.clone();
        let pod = pod.to_owned();
        self.agent_audited(audit, record, checked, |(gate, kubectl, args)| async move {
            // Only the pods the entry means: one of its namespace that it does not is refused.
            let pods = kubectl
                .cluster_pods(&gate.cluster)
                .await
                .map_err(kube_failure)?;
            if !pods.iter().any(|each| each.name == pod) {
                let refusal = AgentError::NotOneOfThePods { id, pod };
                return Err(Failure::from(refusal.to_string()));
            }
            let mut exec = vec!["exec".to_owned(), "-i".to_owned()];
            exec.extend(args);
            let within = match (gate.way, kubectl.local()) {
                (PodWay::Host(connection), _) => Within::Host {
                    connection,
                    // ADR-022: the fixed program and options, every name checked and bare.
                    prefix: format!("kubectl {} --", exec.join(" ")),
                },
                (PodWay::Local(_), Some((program, kubeconfig))) => Within::Local {
                    program: program.to_path_buf(),
                    kubeconfig: kubeconfig.map(std::path::Path::to_path_buf),
                    args: exec,
                },
                (PodWay::Local(_), None) => {
                    return Err(Failure::from("no kubectl reaches this cluster".to_owned()));
                }
            };
            run(within).await
        })
        .await
    }

    /// Runs `command` in a pod of the cluster entry `cluster` for an agent (running commands
    /// in its pods): the pod's `sh` reads it, without a terminal. `container`: which of the
    /// pod's; its default one when `None`. Where the person approves every agent's write
    /// (ADR-039) it runs only once they approved it in the app; `withdrawal` ends when the
    /// agent's client gives up on the call.
    #[allow(clippy::too_many_arguments)]
    pub async fn agent_run_in_pod(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        cluster: ClusterKey,
        settings: &KubernetesSettings,
        pod: &str,
        container: Option<&str>,
        command: &str,
        limits: CommandLimits,
        withdrawal: Withdrawal,
    ) -> Result<CommandOutput, AgentError> {
        let input = command_input(command);
        self.in_pod(
            audit,
            cluster,
            settings,
            pod,
            container,
            Inside::runs(client, command, withdrawal),
            |within| async move { within.run(self, &[Word::Fixed("sh")], input, limits).await },
        )
        .await
    }

    /// Reads a file in a pod of the cluster entry `cluster` for an agent (reading files in its
    /// pods): whole, up to the limit.
    #[allow(clippy::too_many_arguments)]
    pub async fn agent_read_pod_file(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        cluster: ClusterKey,
        settings: &KubernetesSettings,
        pod: &str,
        container: Option<&str>,
        path: &str,
        limits: FileLimits,
    ) -> Result<FileContent, AgentError> {
        let path = path.to_owned();
        self.in_pod(
            audit,
            cluster,
            settings,
            pod,
            container,
            Inside::reads(client, &path),
            |within| async move { read_inside(self, &within, &path, limits).await },
        )
        .await
    }

    /// Writes `content` to a file in a pod of the cluster entry `cluster` for an agent (writing
    /// files in its pods): under a name beside it, renamed over it once whole. Approved first
    /// where a command in it is.
    #[allow(clippy::too_many_arguments)]
    pub async fn agent_write_pod_file(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        cluster: ClusterKey,
        settings: &KubernetesSettings,
        pod: &str,
        container: Option<&str>,
        path: &str,
        content: Vec<u8>,
        limits: FileLimits,
        withdrawal: Withdrawal,
    ) -> Result<Written, AgentError> {
        let path = path.to_owned();
        self.in_pod(
            audit,
            cluster,
            settings,
            pod,
            container,
            Inside::writes(client, &path, &content, withdrawal),
            |within| async move { write_inside(self, &within, &path, content, limits).await },
        )
        .await
    }
}

/// What the container's `sh` reads: the command, then a line end so its last line runs.
fn command_input(command: &str) -> Vec<u8> {
    let mut input = command.as_bytes().to_vec();
    if !input.ends_with(b"\n") {
        input.push(b'\n');
    }
    input
}

/// A failure of `kubectl` for an agent: its words to the agent, the kind of failure to the
/// audit.
fn kube_failure(error: crate::kube::KubeError) -> Failure {
    use crate::kube::KubeError;
    let audited = match &error {
        KubeError::NotInstalled { .. } => "kubectl is not there",
        KubeError::BadName { .. } => "a name was refused before anything ran",
        KubeError::Unauthorized { .. } => "the cluster refused the credentials",
        KubeError::Forbidden { .. } => "the account may not read it",
        KubeError::Unreachable { .. } => "the cluster does not answer",
        KubeError::TimedOut => "kubectl did not answer in time",
        KubeError::HostUnavailable { .. }
        | KubeError::HostFull { .. }
        | KubeError::Container(_) => "the host that runs kubectl was not reached",
        KubeError::Failed { .. } => "kubectl failed",
        KubeError::Unreadable { .. } => "kubectl's answer could not be read",
        KubeError::NoWorkload { .. } => "the entry's workload is not there",
        KubeError::NotSsh => "the host that runs kubectl is not an SSH server",
        KubeError::Unresolved(_) => "the host that runs kubectl does not resolve",
        KubeError::PortForwardOnHost => "a port-forward runs only this machine's kubectl",
        KubeError::UpdateInstalling(_) => "an update of the app is being installed",
    };
    Failure::new(error.to_string(), audited)
}

/// A file call inside that ended with `status`, other than its own codes: the engine or
/// `kubectl` refused it (no such container or pod), or the container lacks a program.
fn inside_failure(path: &str, what: &str, output: &CommandOutput) -> Failure {
    let status = match &output.exit {
        CommandExit::Status(status) => format!("exit {status}"),
        CommandExit::Signal(signal) => format!("signal {signal}"),
        CommandExit::Unknown if output.timed_out => "timed out".to_owned(),
        CommandExit::Unknown => "no exit status".to_owned(),
    };
    let audited = format!("{path} could not be {what} ({status})");
    let said = match crate::containers::first_line(&output.stderr) {
        line if line.is_empty() => audited.clone(),
        line => format!("{audited}: {line}"),
    };
    Failure::new(said, audited)
}

async fn read_inside(
    core: &Core,
    within: &Within,
    path: &str,
    limits: FileLimits,
) -> Result<FileContent, Failure> {
    let bounds = CommandLimits {
        output_bytes: usize::try_from(limits.read_bytes)
            .unwrap_or(usize::MAX)
            .saturating_add(1),
        timeout: FILE_TIME,
    };
    let words = [
        Word::Fixed("sh"),
        Word::Fixed("-c"),
        Word::Fixed(READ),
        Word::Fixed("sh"),
        Word::Path(path.to_owned()),
    ];
    let output = within.run(core, &words, Vec::new(), bounds).await?;
    if output.stdout.len() as u64 > limits.read_bytes {
        return Err(Failure::from(format!(
            "{path} is more than the {} bytes an agent may read at once",
            limits.read_bytes
        )));
    }
    match output.exit {
        CommandExit::Status(0) if !output.timed_out => {}
        CommandExit::Status(3) => return Err(Failure::from(format!("there is no {path}"))),
        CommandExit::Status(4) => {
            return Err(Failure::from(format!("{path} is not a regular file")));
        }
        CommandExit::Status(5) => {
            return Err(Failure::from(format!(
                "{path} may not be read by this account"
            )));
        }
        CommandExit::Status(_) | CommandExit::Signal(_) | CommandExit::Unknown => {
            return Err(inside_failure(path, "read", &output));
        }
    }
    Ok(match String::from_utf8(output.stdout) {
        Ok(text) => FileContent::Text(text),
        Err(error) => FileContent::Binary(error.into_bytes()),
    })
}

async fn write_inside(
    core: &Core,
    within: &Within,
    path: &str,
    content: Vec<u8>,
    limits: FileLimits,
) -> Result<Written, Failure> {
    if content.len() > limits.write_bytes {
        return Err(Failure::from(format!(
            "{} bytes is more than the {} an agent may write at once",
            content.len(),
            limits.write_bytes
        )));
    }
    let size = content.len() as u64;
    let bounds = CommandLimits {
        output_bytes: 64 * 1024,
        timeout: FILE_TIME,
    };
    let words = [
        Word::Fixed("sh"),
        Word::Fixed("-c"),
        Word::Fixed(WRITE),
        Word::Fixed("sh"),
        Word::Path(path.to_owned()),
    ];
    let output = within.run(core, &words, content, bounds).await?;
    match output.exit {
        CommandExit::Status(0) if !output.timed_out => Ok(Written(size)),
        CommandExit::Status(6) => Err(Failure::from(format!("{path} could not be written"))),
        CommandExit::Status(7) => Err(Failure::from(format!(
            "{path} was written beside it and could not be put in its place"
        ))),
        CommandExit::Status(_) | CommandExit::Signal(_) | CommandExit::Unknown => {
            Err(inside_failure(path, "written", &output))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_read_alike_in_every_shell() {
        // ADR-022: a constant in single quotes holds no quote, no backslash and no `!`.
        for script in [READ, WRITE] {
            assert!(!script.contains(['\'', '\\', '!']), "{script}");
            assert!(!bare(script));
        }
    }

    #[test]
    fn a_command_ends_with_a_line_end() {
        assert_eq!(command_input("uptime"), b"uptime\n");
        assert_eq!(command_input("a\nb\n"), b"a\nb\n");
    }

    #[test]
    fn what_the_audit_names_is_cut_to_a_name_length() {
        assert_eq!(container_place("web-1"), "container web-1");
        assert_eq!(
            container_place(&"x".repeat(500)).len(),
            "container ".len() + 128
        );
        assert_eq!(
            pod_place("web-7d", Some("app")),
            "pod web-7d (container app)"
        );
    }

    #[test]
    fn a_failure_inside_keeps_what_the_engine_said_out_of_the_audit() {
        let output = CommandOutput {
            stdout: Vec::new(),
            stderr: b"Error response from daemon: No such container: secret-token-123\n".to_vec(),
            exit: CommandExit::Status(1),
            truncated: false,
            timed_out: false,
        };
        let failure = inside_failure("/etc/motd", "read", &output);
        assert!(failure.said.contains("No such container"), "{failure:?}");
        assert!(!failure.audited.contains("secret-token"), "{failure:?}");
        assert_eq!(failure.audited, "/etc/motd could not be read (exit 1)");
    }
}
