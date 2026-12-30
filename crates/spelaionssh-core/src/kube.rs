//! Kubernetes through the person's own `kubectl` (CONT-7, ADR-015, SSH-99): contexts,
//! namespaces, workloads (deployments, stateful sets, daemon sets, jobs), their pods and
//! containers, read from `kubectl`'s JSON.
//!
//! - **`kubectl` runs from a list of arguments, never a shell line.** It is found as every
//!   program is ([`crate::tools::find_program`]): on Windows by its `.exe`, with `PATHEXT`.
//! - **Only the personal layer names the program and the kubeconfig** (the settings'
//!   `[kubernetes]`). The kubeconfig named is passed both as `--kubeconfig` and as
//!   `KUBECONFIG`, so a `KUBECONFIG` of the app's own environment is never read in its place;
//!   with none named, `kubectl` reads its own default, as in the person's terminal.
//! - **Every call names its context** (`--context=`), and nothing ever changes the current
//!   context or writes a kubeconfig: listings are `get` and `config get-contexts`, and
//!   besides them only `port-forward`, and on a host `exec` and `logs`, run.
//! - **Names are checked, then passed as `--flag=value` arguments.** A context, a namespace or a
//!   label that could be read as something else is refused before anything runs.
//! - **Listings are asked for, never polled:** each call runs `kubectl` once, within
//!   [`LIMIT`].
//! - A missing `kubectl`, credentials the cluster refuses, a namespace the account may not read
//!   and a cluster that does not answer are states of their own, with `kubectl`'s own words.
//! - **On an SSH connection** (CONT-10, SSH-104, [`Kubectl::on_host`]), for a cluster this
//!   machine cannot reach: the host's own `kubectl` runs on an exec channel of the host's
//!   connection, through its whole route, as Docker on a host does, and the host's kubeconfig
//!   and account decide what is allowed. The command is ADR-022's: the fixed program
//!   `kubectl`, fixed options, and checked names written bare; an argument with anything a
//!   shell could read is refused before the host is asked. A pod's shell or logs open there as
//!   a session ([`PodTarget`], [`crate::Core::open_pod_on_host`]), as a container's do.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use std::sync::Arc;

use serde_json::Value;
use spelaion_transport::Interaction;
use spelaionssh_config::{
    ClusterPods, ConnectionKey, KubernetesSettings, ResolvedCluster, WorkloadKindName,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt};

use crate::container_shell::{self, END_BODY, SHELL_BODY, ShellMark};
use crate::first_size::EarlySize;
use crate::forwards::{
    Forward, ForwardId, ForwardOwner, ForwardState, Forwards, KubeTarget, StartedBy,
};

/// How long one call of `kubectl` may take before it is stopped.
pub const LIMIT: Duration = Duration::from_secs(30);

/// What `kubectl` is asked to wait for the cluster, inside [`LIMIT`].
const REQUEST_TIMEOUT: &str = "--request-timeout=20s";

/// The most of `kubectl`'s own message that is kept.
const MESSAGE_KEPT: usize = 2048;

/// Why `kubectl` could not be run (SSH-236).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KubectlMissing {
    /// The settings name something that cannot be a program.
    #[error("`{program}` is not a program")]
    NotAProgram { program: String },
    /// It is not on this machine.
    #[error(transparent)]
    Missing(crate::tools::ProgramMissing),
    /// The host that runs it has no `kubectl` on its `PATH`.
    #[error("the host has no kubectl on its PATH")]
    NotOnHost,
    /// The system did not start it: its words.
    #[error("{program} could not start: {detail}")]
    DidNotStart { program: String, detail: String },
}

/// Why a listing is not there, in the person's terms; `message` is `kubectl`'s own.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KubeError {
    #[error("kubectl is not on this machine ({why}): install it, or set its path in the settings")]
    NotInstalled { why: KubectlMissing },
    #[error("`{name}` cannot be a {what}: nothing was run")]
    BadName { what: KubeName, name: String },
    /// The host that runs `kubectl` is not an SSH server.
    #[error("containers and pods are reached over SSH only")]
    NotSsh,
    /// The host that runs `kubectl` does not resolve now.
    #[error(transparent)]
    Unresolved(spelaionssh_config::ResolveError),
    /// The cluster refused the credentials: expired, revoked, or none.
    #[error("the cluster refused the credentials: {message}")]
    Unauthorized { message: String },
    /// The account may not read this.
    #[error("not allowed: {message}")]
    Forbidden { message: String },
    #[error("the cluster does not answer: {message}")]
    Unreachable { message: String },
    #[error("kubectl did not answer within {} s, and was stopped", LIMIT.as_secs())]
    TimedOut,
    /// The host whose `kubectl` runs it was not reached.
    #[error("the host that runs kubectl was not reached: {unreached}")]
    HostUnavailable { unreached: crate::Unreached },
    /// A container's name or command was refused where a pod's was expected.
    #[error("the host that runs kubectl was not reached: {0}")]
    Container(Box<crate::containers::ContainerError>),
    /// The host whose `kubectl` runs it took no more sessions: the transport's words.
    #[error("the host that runs kubectl was not reached: {message}")]
    HostFull { message: String },
    #[error("kubectl failed: {message}")]
    Failed { message: String },
    /// A port-forward runs this machine's `kubectl`, never a host's: it would listen on the
    /// host's loopback.
    #[error("a port-forward runs this machine's kubectl, not a host's")]
    PortForwardOnHost,
    #[error(transparent)]
    UpdateInstalling(#[from] crate::under_way::UpdateInstalling),
    /// `kubectl` answered something that is not the JSON it gives.
    #[error("kubectl's answer could not be read: {why}")]
    Unreadable { why: String },
    /// The workload a cluster entry names is not in its namespace (SSH-102).
    #[error("there is no {kind} `{name}` in the namespace `{namespace}`")]
    NoWorkload {
        kind: WorkloadKindName,
        name: String,
        namespace: String,
    },
}

/// What a name refused before `kubectl` runs was to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KubeName {
    #[error("context")]
    Context,
    #[error("namespace")]
    Namespace,
    #[error("pod")]
    Pod,
    #[error("container")]
    Container,
    #[error("port")]
    Port,
    #[error("service")]
    Service,
    #[error("label")]
    Label,
    #[error("label value")]
    LabelValue,
    #[error("name to send to a host")]
    SentToHost,
}

/// A namespace and whether it is in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespace {
    pub name: String,
    pub phase: NamespacePhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamespacePhase {
    Active,
    /// Being deleted.
    Terminating,
    /// A phase this version does not know.
    Unknown,
}

/// The kinds of workload listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkloadKind {
    Deployment,
    StatefulSet,
    DaemonSet,
    Job,
}

/// A workload: how many of its pods are ready of how many it wants, and the labels that
/// select its pods. For a job, `ready` counts the pods that succeeded, and `desired` its
/// completions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workload {
    pub kind: WorkloadKind,
    pub name: String,
    pub desired: u32,
    pub ready: u32,
    pub selector: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PodPhase {
    Pending,
    Running,
    Succeeded,
    Failed,
    Unknown,
}

/// A pod, its containers, and the workload it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pod {
    pub name: String,
    pub phase: PodPhase,
    pub containers: Vec<Container>,
    /// The workload that controls it, as its controller reference says; `None` for a pod of
    /// none, or of a kind not listed.
    pub owner: Option<PodOwner>,
}

/// The workload a pod belongs to: its kind and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodOwner {
    pub kind: WorkloadKind,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub name: String,
    pub image: String,
    pub ready: bool,
    pub restarts: u32,
    pub state: ContainerState,
}

/// A container's state, as the cluster reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerState {
    Waiting {
        reason: String,
    },
    Running,
    Terminated {
        exit_code: i32,
        reason: String,
    },
    /// Not reported yet.
    Unknown,
}

/// The program a host runs: ADR-022's fixed program, found on the host's `PATH`.
pub(crate) const HOST_KUBECTL: &str = "kubectl";

/// The exit status of a command the host's shell did not find.
const NOT_FOUND: u32 = 127;

/// A `kubectl`: the person's, with the kubeconfig it reads, or a host's.
#[derive(Clone)]
pub struct Kubectl {
    way: Way,
}

#[derive(Clone)]
enum Way {
    Local {
        program: PathBuf,
        kubeconfig: Option<PathBuf>,
    },
    /// On `key`'s host, over its connection, asking as a session would in `interaction`'s
    /// window when there is none.
    Host {
        core: crate::Core,
        key: ConnectionKey,
        interaction: Arc<dyn Interaction>,
    },
    /// On a host, for an agent (SSH-106): the host resolved and checked by the agents' gate,
    /// on an agent's channel, which asks nothing and runs no tool before connecting.
    AgentHost {
        core: crate::Core,
        connection: Box<spelaionssh_config::ResolvedConnection>,
    },
}

impl std::fmt::Debug for Kubectl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.way {
            Way::Local {
                program,
                kubeconfig,
            } => f
                .debug_struct("Kubectl")
                .field("program", program)
                .field("kubeconfig", kubeconfig)
                .finish(),
            Way::Host { key, .. } => f.debug_struct("Kubectl").field("host", key).finish(),
            Way::AgentHost { connection, .. } => f
                .debug_struct("Kubectl")
                .field("agent_host", &connection.key)
                .finish(),
        }
    }
}

impl Kubectl {
    /// The settings' `kubectl` and kubeconfig. `NotInstalled` when the program is not on this
    /// machine.
    pub fn from_settings(settings: &KubernetesSettings) -> Result<Self, KubeError> {
        Self::new(settings.program(), settings.kubeconfig_path())
    }

    /// `program` (a path, or a name on the `PATH`) reading `kubeconfig`, or its own default.
    pub fn new(program: &str, kubeconfig: Option<PathBuf>) -> Result<Self, KubeError> {
        if program.trim().is_empty() || program.chars().any(char::is_control) {
            return Err(KubeError::NotInstalled {
                why: KubectlMissing::NotAProgram {
                    program: program.to_owned(),
                },
            });
        }
        let program = crate::tools::find_program(program.trim()).map_err(|missing| {
            KubeError::NotInstalled {
                why: KubectlMissing::Missing(missing),
            }
        })?;
        Ok(Self {
            way: Way::Local {
                program,
                kubeconfig,
            },
        })
    }

    /// The `kubectl` of `key`'s host (CONT-10, SSH-104): run on its connection, with the host's
    /// own kubeconfig. Whether the host has one is known at the first call.
    pub fn on_host(
        core: &crate::Core,
        key: ConnectionKey,
        interaction: Arc<dyn Interaction>,
    ) -> Self {
        Self {
            way: Way::Host {
                core: core.clone(),
                key,
                interaction,
            },
        }
    }

    /// The `kubectl` a cluster entry uses (SSH-102, CONT-11): the one of the server it names, on
    /// that server's connection (which resolves it under its own trust), else the person's own,
    /// from their settings. Never a program or a kubeconfig of the entry's file: it has none.
    pub fn for_cluster(
        core: &crate::Core,
        cluster: &ResolvedCluster,
        settings: &KubernetesSettings,
        interaction: Arc<dyn Interaction>,
    ) -> Result<Self, KubeError> {
        match &cluster.server {
            Some(server) => Ok(Self::on_host(core, server.clone(), interaction)),
            None => Self::from_settings(settings),
        }
    }

    /// The pods a cluster entry means, in its context and namespace: every pod of the
    /// namespace, those its selector selects, or its workload's. A workload that is not there
    /// is [`KubeError::NoWorkload`].
    pub async fn cluster_pods(&self, cluster: &ResolvedCluster) -> Result<Vec<Pod>, KubeError> {
        let (context, namespace) = (cluster.context.as_str(), cluster.namespace.as_str());
        match &cluster.pods {
            ClusterPods::All => self.pods(context, namespace, None).await,
            ClusterPods::Selector(selector) => self.pods(context, namespace, Some(selector)).await,
            ClusterPods::Workload { kind, name } => {
                let wanted = workload_kind(*kind);
                let workloads = self.workloads(context, namespace).await?;
                match workloads
                    .iter()
                    .find(|workload| workload.kind == wanted && workload.name == *name)
                {
                    Some(workload) => self.pods_of(context, namespace, workload).await,
                    None => Err(KubeError::NoWorkload {
                        kind: *kind,
                        name: name.clone(),
                        namespace: namespace.to_owned(),
                    }),
                }
            }
        }
    }

    /// The program that runs: found on this machine, or the host's `kubectl`.
    pub fn program(&self) -> &Path {
        match &self.way {
            Way::Local { program, .. } => program,
            Way::Host { .. } | Way::AgentHost { .. } => Path::new(HOST_KUBECTL),
        }
    }

    /// The kubeconfig's contexts, by name.
    pub async fn contexts(&self) -> Result<Vec<String>, KubeError> {
        let out = self
            .run(vec![
                "config".into(),
                "get-contexts".into(),
                "--output=name".into(),
            ])
            .await?;
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// The cluster's namespaces, in `context`.
    pub async fn namespaces(&self, context: &str) -> Result<Vec<Namespace>, KubeError> {
        let mut args = vec!["get".into(), "namespaces".into()];
        args.push(context_arg(context)?);
        let json = self.json(args).await?;
        items(&json)?
            .iter()
            .map(|item| {
                Ok(Namespace {
                    name: name_of(item)?,
                    phase: match item.pointer("/status/phase").and_then(Value::as_str) {
                        Some("Active") => NamespacePhase::Active,
                        Some("Terminating") => NamespacePhase::Terminating,
                        _ => NamespacePhase::Unknown,
                    },
                })
            })
            .collect()
    }

    /// The deployments, stateful sets, daemon sets and jobs of `namespace`, in `context`.
    pub async fn workloads(
        &self,
        context: &str,
        namespace: &str,
    ) -> Result<Vec<Workload>, KubeError> {
        let mut args = vec![
            "get".into(),
            "deployments.apps,statefulsets.apps,daemonsets.apps,jobs.batch".into(),
        ];
        args.push(context_arg(context)?);
        args.push(namespace_arg(namespace)?);
        let json = self.json(args).await?;
        let mut workloads: Vec<Workload> = items(&json)?
            .iter()
            .map(workload_of)
            .collect::<Result<_, _>>()?;
        workloads.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
        Ok(workloads)
    }

    /// The pods of `namespace`, in `context`; with `selector`, only those it selects.
    pub async fn pods(
        &self,
        context: &str,
        namespace: &str,
        selector: Option<&BTreeMap<String, String>>,
    ) -> Result<Vec<Pod>, KubeError> {
        let mut args = vec!["get".into(), "pods".into()];
        args.push(context_arg(context)?);
        args.push(namespace_arg(namespace)?);
        if let Some(selector) = selector {
            args.push(selector_arg(selector)?);
        }
        let json = self.json(args).await?;
        let mut pods: Vec<Pod> = items(&json)?.iter().map(pod_of).collect::<Result<_, _>>()?;
        pods.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(pods)
    }

    /// The pods of `workload`: those its selector selects.
    pub async fn pods_of(
        &self,
        context: &str,
        namespace: &str,
        workload: &Workload,
    ) -> Result<Vec<Pod>, KubeError> {
        if workload.selector.is_empty() {
            return Ok(Vec::new());
        }
        self.pods(context, namespace, Some(&workload.selector))
            .await
    }

    async fn json(&self, mut args: Vec<String>) -> Result<Value, KubeError> {
        args.push("--output=json".into());
        args.push(REQUEST_TIMEOUT.into());
        let out = self.run(args).await?;
        serde_json::from_slice(&out).map_err(|error| KubeError::Unreadable {
            why: error.to_string(),
        })
    }

    /// `kubectl port-forward` on `127.0.0.1:port` (0: a free port) to `to_port` of `target` in
    /// `namespace`, in `context` (CONT-9, SSH-103): listed in `forwards` with the others,
    /// `Opening`, then `Listening` once `kubectl` says so. When `kubectl` exits the forward is
    /// `Failed` with its message, and nothing starts it again. Stopping it kills `kubectl`.
    /// Names are refused before anything runs.
    pub fn port_forward(
        &self,
        forwards: &Forwards,
        context: &str,
        namespace: &str,
        target: KubeTarget,
        port: u16,
        to_port: u16,
    ) -> Result<ForwardId, KubeError> {
        let Way::Local {
            program,
            kubeconfig,
        } = &self.way
        else {
            // On a host it would listen on the host's loopback, not on this machine's.
            return Err(KubeError::PortForwardOnHost);
        };
        let mut args = vec!["port-forward".into(), context_arg(context)?];
        args.push(namespace_arg(namespace)?);
        args.push("--address=127.0.0.1".into());
        let (kind, name) = match &target {
            KubeTarget::Pod(name) => (KubeName::Pod, name),
            KubeTarget::Service(name) => (KubeName::Service, name),
        };
        if !dns_subdomain(name) {
            return Err(KubeError::BadName {
                what: kind,
                name: name.clone(),
            });
        }
        if to_port == 0 {
            return Err(KubeError::BadName {
                what: KubeName::Port,
                name: to_port.to_string(),
            });
        }
        args.push(format!("{kind}/{name}"));
        args.push(if port == 0 {
            format!(":{to_port}")
        } else {
            format!("{port}:{to_port}")
        });
        let id = forwards.opening(
            ForwardOwner::Cluster {
                context: context.to_owned(),
            },
            Forward::Kubernetes {
                port,
                context: context.to_owned(),
                namespace: namespace.to_owned(),
                target,
                to_port,
            },
            StartedBy::Itself,
        )?;
        let mut command = local_command(program, kubeconfig.as_deref(), &args);
        let (task_forwards, program) = (forwards.clone(), program.clone());
        let task = tokio::spawn(async move {
            let message = forward_until_it_ends(&task_forwards, id, &mut command, &program).await;
            let message = message.into();
            task_forwards.set(id, ForwardState::Failed { message });
        });
        forwards.attach(id, task.abort_handle());
        Ok(id)
    }

    /// Runs `kubectl` once with `args`: its standard output, or why it failed.
    /// The local program a session in `target` runs (SSH-101): this machine's `kubectl`, after
    /// the kubeconfig named (as an argument and as `KUBECONFIG`), with the target's checked
    /// arguments. A host's `kubectl` has none: its sessions are `Core::open_pod_on_host`'s.
    pub(crate) fn local_program(
        &self,
        target: &PodTarget,
    ) -> Result<crate::local::LocalProgram, KubeError> {
        let Way::Local {
            program,
            kubeconfig,
        } = &self.way
        else {
            return Err(KubeError::Failed {
                message: "a pod's session on this machine runs this machine's kubectl".into(),
            });
        };
        let mut args = Vec::new();
        let mut env = Vec::new();
        if let Some(kubeconfig) = kubeconfig {
            args.push(format!("--kubeconfig={}", kubeconfig.display()));
            env.push(("KUBECONFIG".to_owned(), kubeconfig.display().to_string()));
        }
        let container = target.local(&args)?;
        args.extend(target.local_arguments()?);
        let name = match &target.container {
            Some(container) => format!("{}/{container}", target.pod),
            None => target.pod.clone(),
        };
        Ok(crate::local::LocalProgram {
            name,
            program: program.display().to_string(),
            args,
            env,
            container: Some(container),
        })
    }

    async fn run(&self, args: Vec<String>) -> Result<Vec<u8>, KubeError> {
        match &self.way {
            Way::Local {
                program,
                kubeconfig,
            } => run_here(program, kubeconfig.as_deref(), &args).await,
            Way::Host {
                core,
                key,
                interaction,
            } => run_on_host(core, key, interaction.clone(), &args).await,
            Way::AgentHost { core, connection } => run_for_agent(core, connection, &args).await,
        }
    }

    /// The `kubectl` of the host `connection` names, for an agent (SSH-106): run on an agent's
    /// channel of its connection, resolved and checked by the agents' gate first.
    pub(crate) fn for_agent_on_host(
        core: &crate::Core,
        connection: spelaionssh_config::ResolvedConnection,
    ) -> Self {
        Self {
            way: Way::AgentHost {
                core: core.clone(),
                connection: Box::new(connection),
            },
        }
    }

    /// The program and kubeconfig of a `kubectl` on this machine; `None` for a host's.
    pub(crate) fn local(&self) -> Option<(&Path, Option<&Path>)> {
        match &self.way {
            Way::Local {
                program,
                kubeconfig,
            } => Some((program, kubeconfig.as_deref())),
            Way::Host { .. } | Way::AgentHost { .. } => None,
        }
    }
}

/// Runs the host's `kubectl` once with `args` for an agent, as [`run_on_host`] does on a
/// person's channel: the fixed program, then each argument written bare.
async fn run_for_agent(
    core: &crate::Core,
    connection: &spelaionssh_config::ResolvedConnection,
    args: &[String],
) -> Result<Vec<u8>, KubeError> {
    if let Some(unsafe_arg) = args.iter().find(|arg| !bare(arg)) {
        return Err(KubeError::BadName {
            what: KubeName::SentToHost,
            name: unsafe_arg.clone(),
        });
    }
    let command = format!("{HOST_KUBECTL} {}", args.join(" "));
    let limits = crate::agents::CommandLimits {
        output_bytes: 16 * 1024 * 1024,
        timeout: LIMIT,
    };
    let ran = core
        .agent_ran(connection, &command, Vec::new(), limits)
        .await
        .map_err(|message| KubeError::HostUnavailable {
            unreached: crate::Unreached::for_agent(message),
        })?;
    if ran.timed_out {
        return Err(KubeError::TimedOut);
    }
    match ran.exit {
        crate::agents::CommandExit::Status(0) => Ok(ran.stdout),
        crate::agents::CommandExit::Status(NOT_FOUND) => Err(KubeError::NotInstalled {
            why: KubectlMissing::NotOnHost,
        }),
        crate::agents::CommandExit::Status(_)
        | crate::agents::CommandExit::Signal(_)
        | crate::agents::CommandExit::Unknown => {
            Err(classify(&String::from_utf8_lossy(&ran.stderr)))
        }
    }
}

/// Runs this machine's `program` once with `args`, after the kubeconfig named, writing `input`
/// to it and then closing its input (SSH-106): what it said, kept within `limits`. It is
/// stopped when the time runs out.
pub(crate) async fn exec_here(
    program: &Path,
    kubeconfig: Option<&Path>,
    args: &[String],
    input: Vec<u8>,
    limits: crate::agents::CommandLimits,
) -> Result<crate::agents::CommandOutput, String> {
    use tokio::io::AsyncWriteExt;
    let mut command = local_command(program, kubeconfig, args);
    command.stdin(std::process::Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("{} could not start: {error}", program.display()))?;
    let (Some(mut stdin), Some(mut stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(format!("{} started without its pipes", program.display()));
    };
    let writing = tokio::spawn(async move {
        let _ = stdin.write_all(&input).await;
        let _ = stdin.shutdown().await;
    });
    let mut output = crate::agents::CommandOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit: crate::agents::CommandExit::Unknown,
        truncated: false,
        timed_out: false,
    };
    let reading = async {
        let (mut out_done, mut err_done) = (false, false);
        let (mut out_buffer, mut err_buffer) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
        while !(out_done && err_done) {
            tokio::select! {
                read = stdout.read(&mut out_buffer), if !out_done => match read {
                    Ok(0) | Err(_) => out_done = true,
                    Ok(n) => crate::agents::keep_bounded(
                        &mut output.stdout, &out_buffer[..n], limits.output_bytes,
                        &mut output.truncated,
                    ),
                },
                read = stderr.read(&mut err_buffer), if !err_done => match read {
                    Ok(0) | Err(_) => err_done = true,
                    Ok(n) => crate::agents::keep_bounded(
                        &mut output.stderr, &err_buffer[..n], limits.output_bytes,
                        &mut output.truncated,
                    ),
                },
            }
        }
        child.wait().await
    };
    match tokio::time::timeout(limits.timeout, reading).await {
        Err(_) => {
            output.timed_out = true;
            let _ = child.kill().await;
        }
        Ok(Ok(status)) => {
            if let Some(code) = status.code() {
                output.exit = crate::agents::CommandExit::Status(code.cast_unsigned());
            }
        }
        Ok(Err(error)) => {
            return Err(format!(
                "{} could not be waited for: {error}",
                program.display()
            ));
        }
    }
    writing.abort();
    Ok(output)
}

/// This machine's `program` with `args`, after the kubeconfig named.
fn local_command(
    program: &Path,
    kubeconfig: Option<&Path>,
    args: &[String],
) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    if let Some(kubeconfig) = kubeconfig {
        // Both, so neither the app's KUBECONFIG nor kubectl's default is read instead.
        command.arg(format!("--kubeconfig={}", kubeconfig.display()));
        command.env("KUBECONFIG", kubeconfig);
    }
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    command
}

/// Runs this machine's `program` once with `args`, after the kubeconfig named.
async fn run_here(
    program: &Path,
    kubeconfig: Option<&Path>,
    args: &[String],
) -> Result<Vec<u8>, KubeError> {
    let mut command = local_command(program, kubeconfig, args);
    let output = match tokio::time::timeout(LIMIT, command.output()).await {
        Err(_) => return Err(KubeError::TimedOut),
        Ok(Err(error)) => {
            return Err(KubeError::NotInstalled {
                why: KubectlMissing::DidNotStart {
                    program: program.display().to_string(),
                    detail: error.to_string(),
                },
            });
        }
        Ok(Ok(output)) => output,
    };
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(classify(&String::from_utf8_lossy(&output.stderr)))
}

/// Runs the host's `kubectl` once with `args` on an exec channel of `key`'s connection
/// (ADR-022): the fixed program, then each argument written bare, every one of which must hold
/// nothing a shell could read.
async fn run_on_host(
    core: &crate::Core,
    key: &ConnectionKey,
    interaction: Arc<dyn Interaction>,
    args: &[String],
) -> Result<Vec<u8>, KubeError> {
    if let Some(unsafe_arg) = args.iter().find(|arg| !bare(arg)) {
        return Err(KubeError::BadName {
            what: KubeName::SentToHost,
            name: unsafe_arg.clone(),
        });
    }
    let command = format!("{HOST_KUBECTL} {}", args.join(" "));
    let ran = tokio::time::timeout(
        LIMIT,
        core.run_on_host(
            key,
            interaction,
            &command,
            crate::containers::HostCommand::Limited,
        ),
    )
    .await
    .map_err(|_| KubeError::TimedOut)?
    .map_err(|error| match error {
        crate::containers::ContainerError::Unavailable(unreached) => {
            KubeError::HostUnavailable { unreached }
        }
        crate::containers::ContainerError::NoFreeSession(message) => {
            KubeError::HostFull { message }
        }
        crate::containers::ContainerError::NotSsh => KubeError::NotSsh,
        crate::containers::ContainerError::Unresolved(error) => KubeError::Unresolved(error),
        crate::containers::ContainerError::Kube(error) => *error,
        crate::containers::ContainerError::UpdateInstalling(refused) => refused.into(),
        other @ (crate::containers::ContainerError::InvalidName { .. }
        | crate::containers::ContainerError::NotHere { .. }
        | crate::containers::ContainerError::NoAnswer { .. }
        | crate::containers::ContainerError::MayHaveRun { .. }
        | crate::containers::ContainerError::EngineDidNotStart { .. }
        | crate::containers::ContainerError::Failed { .. }) => KubeError::Failed {
            message: other.to_string(),
        },
    })?;
    match ran.status {
        Some(0) => Ok(ran.stdout),
        Some(NOT_FOUND) => Err(KubeError::NotInstalled {
            why: KubectlMissing::NotOnHost,
        }),
        Some(_) | None => Err(classify(&String::from_utf8_lossy(&ran.stderr))),
    }
}

/// Whether `arg` may be written bare in a command a POSIX shell reads (ADR-022's part 3): only
/// letters, digits and `_ . / : @ = , -`, none of which a shell interprets there.
fn bare(arg: &str) -> bool {
    !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./:@=,-".contains(c))
}

/// Why a workload's pods were not opened together (SSH-100).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenAllError {
    /// There was no pod to open.
    #[error("the workload has no pods to open")]
    NoPods,
    /// A pod's session could not open; none of the others is left open.
    #[error(transparent)]
    Kube(#[from] KubeError),
    /// The sessions could not be put in one input group (a production host the person was not
    /// asked about); none is left open.
    #[error(transparent)]
    Group(#[from] crate::groups::GroupError),
}

/// A pod's container to open a session in, on a host that has `kubectl` (CONT-10, SSH-104):
/// its shell or its followed logs, run by [`crate::Core::open_pod_on_host`]. The host's
/// kubeconfig names the context.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PodTarget {
    pub context: String,
    pub namespace: String,
    pub pod: String,
    /// Which of its containers; `None`: the pod's default one.
    pub container: Option<String>,
    pub session: crate::containers::ContainerSession,
}

/// What [`PodTarget::running_command`] prints while the pod runs and is not being deleted.
pub(crate) const POD_RUNS: &str = "Running";

impl PodTarget {
    /// The context, the namespace, the pod and its container, checked as every Kubernetes name
    /// is and then as everything written bare to a host is (ADR-022).
    pub(crate) fn args(&self) -> Result<Vec<String>, KubeError> {
        let mut args = vec![context_arg(&self.context)?, namespace_arg(&self.namespace)?];
        if !dns_subdomain(&self.pod) {
            return Err(KubeError::BadName {
                what: KubeName::Pod,
                name: self.pod.clone(),
            });
        }
        args.push(self.pod.clone());
        if let Some(container) = &self.container {
            if !dns_label(container) {
                return Err(KubeError::BadName {
                    what: KubeName::Container,
                    name: container.clone(),
                });
            }
            args.push(format!("--container={container}"));
        }
        if let Some(unsafe_arg) = args.iter().find(|arg| !bare(arg)) {
            return Err(KubeError::BadName {
                what: KubeName::SentToHost,
                name: unsafe_arg.clone(),
            });
        }
        Ok(args)
    }

    /// Its context, namespace, pod and container as `kubectl exec`'s arguments, checked (the
    /// files of a pod, SSH-105).
    pub(crate) fn exec_args(&self) -> Result<Vec<String>, KubeError> {
        self.args()
    }

    /// The command its session runs on an exec channel with a PTY of the host's connection: the
    /// fixed program and options, the checked names written bare, and for a shell the fixed
    /// script containers use, with its mark.
    pub(crate) fn host_command(&self, mark: ShellMark) -> Result<String, KubeError> {
        let args = self.args()?.join(" ");
        Ok(match self.session {
            crate::containers::ContainerSession::Shell => format!(
                "{HOST_KUBECTL} exec -it {args} -- {}",
                container_shell::on_host(SHELL_BODY, mark)
            ),
            crate::containers::ContainerSession::Logs => format!(
                "{HOST_KUBECTL} logs --follow --tail={} {args}",
                crate::containers::LOG_TAIL_LINES
            ),
        })
    }

    /// The command that ends the shell marked with `mark` (SSH-349), built the same way.
    pub(crate) fn host_end_command(&self, mark: ShellMark) -> Result<String, KubeError> {
        Ok(format!(
            "{HOST_KUBECTL} exec {} -- {}",
            self.args()?.join(" "),
            container_shell::on_host(END_BODY, mark)
        ))
    }

    /// What its session opens through this machine's `kubectl`, run with `kubeconfig`'s arguments
    /// first, with what ends its shell.
    fn local(&self, kubeconfig: &[String]) -> Result<crate::local::LocalContainer, KubeError> {
        Ok(match self.session {
            crate::containers::ContainerSession::Shell => {
                let mut ends = kubeconfig.to_vec();
                ends.push("exec".to_owned());
                ends.extend(self.args()?);
                ends.push("--".to_owned());
                ends.extend(container_shell::as_arguments(END_BODY));
                crate::local::LocalContainer::Shell {
                    ends,
                    early_size: EarlySize::SentAgain,
                }
            }
            crate::containers::ContainerSession::Logs => crate::local::LocalContainer::Logs,
        })
    }

    /// The arguments of its session for this machine's `kubectl` (SSH-101): the same as
    /// [`PodTarget::host_command`], as a list that no shell reads. A shell's mark goes after
    /// them, one for each life of the session.
    pub(crate) fn local_arguments(&self) -> Result<Vec<String>, KubeError> {
        let names = self.args()?;
        Ok(match self.session {
            crate::containers::ContainerSession::Shell => {
                let mut args = vec!["exec".to_owned(), "-it".to_owned()];
                args.extend(names);
                args.push("--".to_owned());
                args.extend(container_shell::as_arguments(SHELL_BODY));
                args
            }
            crate::containers::ContainerSession::Logs => {
                let mut args = vec![
                    "logs".to_owned(),
                    "--follow".to_owned(),
                    format!("--tail={}", crate::containers::LOG_TAIL_LINES),
                ];
                args.extend(names);
                args
            }
        })
    }

    /// The command that prints [`POD_RUNS`] while the pod runs and is not being deleted: its
    /// phase, then its deletion time if it has one. A pod that is gone fails it.
    pub(crate) fn running_command(&self) -> Result<String, KubeError> {
        let mut args = self.args()?;
        // The pod's own state, whichever container the session is in.
        args.retain(|arg| !arg.starts_with("--container="));
        Ok(format!(
            "{HOST_KUBECTL} get pod {} '--output=jsonpath={{.status.phase}}{{.metadata.deletionTimestamp}}'",
            args.join(" ")
        ))
    }
}

/// Runs `kubectl port-forward` until it exits, telling `forwards` when it listens. Returns why
/// it ended, in `kubectl`'s words when it said any.
async fn forward_until_it_ends(
    forwards: &Forwards,
    id: ForwardId,
    command: &mut tokio::process::Command,
    program: &Path,
) -> String {
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return format!("{} could not start: {error}", program.display()),
    };
    let mut stderr = child.stderr.take();
    let said = tokio::spawn(async move {
        let mut text = String::new();
        if let Some(stderr) = &mut stderr {
            let mut bytes = Vec::new();
            let _ = stderr.take(64 * 1024).read_to_end(&mut bytes).await;
            text = String::from_utf8_lossy(&bytes).into_owned();
        }
        text
    });
    if let Some(stdout) = child.stdout.take() {
        let mut lines = tokio::io::BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(port) = listening_port(&line) {
                forwards.set(id, ForwardState::Listening { port });
            }
        }
    }
    let status = child.wait().await;
    let said = said.await.unwrap_or_default();
    let said = kept(&said);
    if !said.is_empty() {
        return said;
    }
    match status.ok().and_then(|status| status.code()) {
        Some(code) => format!("kubectl port-forward ended with exit status {code}"),
        None => "kubectl port-forward ended".into(),
    }
}

/// The local port of `kubectl port-forward`'s "Forwarding from 127.0.0.1:<port> -> …" line.
fn listening_port(line: &str) -> Option<u32> {
    let rest = line.trim().strip_prefix("Forwarding from 127.0.0.1:")?;
    let (port, _) = rest.split_once(" ->")?;
    port.trim().parse().ok()
}

/// What `kubectl`'s message on its standard error says went wrong.
fn classify(stderr: &str) -> KubeError {
    let message = kept(stderr);
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("(forbidden)") || lower.contains(" is forbidden:") {
        KubeError::Forbidden { message }
    } else if lower.contains("unauthorized")
        || lower.contains("you must be logged in")
        || lower.contains("provide credentials")
        || lower.contains("has expired")
    {
        KubeError::Unauthorized { message }
    } else if lower.contains("unable to connect to the server")
        || lower.contains("connection refused")
        || lower.contains("no such host")
        || lower.contains("i/o timeout")
        || lower.contains("deadline exceeded")
        || lower.contains("connectex")
    {
        KubeError::Unreachable { message }
    } else {
        KubeError::Failed { message }
    }
}

/// `kubectl`'s message, trimmed to what is worth showing.
fn kept(stderr: &str) -> String {
    let text = stderr.trim();
    if text.len() <= MESSAGE_KEPT {
        return text.to_owned();
    }
    let mut end = MESSAGE_KEPT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// The kind a cluster file names, as the listings give it.
fn workload_kind(kind: WorkloadKindName) -> WorkloadKind {
    match kind {
        WorkloadKindName::Deployment => WorkloadKind::Deployment,
        WorkloadKindName::StatefulSet => WorkloadKind::StatefulSet,
        WorkloadKindName::DaemonSet => WorkloadKind::DaemonSet,
        WorkloadKindName::Job => WorkloadKind::Job,
    }
}

fn context_arg(context: &str) -> Result<String, KubeError> {
    let fits = !context.is_empty()
        && context.len() <= 253
        && !context.starts_with('-')
        && !context.chars().any(char::is_control);
    if !fits {
        return Err(KubeError::BadName {
            what: KubeName::Context,
            name: context.to_owned(),
        });
    }
    Ok(format!("--context={context}"))
}

fn namespace_arg(namespace: &str) -> Result<String, KubeError> {
    if !dns_label(namespace) {
        return Err(KubeError::BadName {
            what: KubeName::Namespace,
            name: namespace.to_owned(),
        });
    }
    Ok(format!("--namespace={namespace}"))
}

fn selector_arg(selector: &BTreeMap<String, String>) -> Result<String, KubeError> {
    let mut parts = Vec::new();
    for (key, value) in selector {
        if !label_key(key) {
            return Err(KubeError::BadName {
                what: KubeName::Label,
                name: key.clone(),
            });
        }
        if !(value.is_empty() || label_name(value)) {
            return Err(KubeError::BadName {
                what: KubeName::LabelValue,
                name: value.clone(),
            });
        }
        parts.push(format!("{key}={value}"));
    }
    Ok(format!("--selector={}", parts.join(",")))
}

/// A DNS-1123 label: what a namespace's name is.
fn dns_label(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// A DNS-1123 subdomain: what a label key's prefix is.
fn dns_subdomain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 253 && name.split('.').all(dns_label)
}

/// A label's name, or a label's value when not empty.
fn label_name(name: &str) -> bool {
    let first_last = |c: char| c.is_ascii_alphanumeric();
    name.len() <= 63
        && name.chars().next().is_some_and(first_last)
        && name.chars().last().is_some_and(first_last)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// A label's key: a name, with an optional DNS-subdomain prefix and `/`.
fn label_key(key: &str) -> bool {
    match key.split_once('/') {
        Some((prefix, name)) => dns_subdomain(prefix) && label_name(name),
        None => label_name(key),
    }
}

fn items(json: &Value) -> Result<&Vec<Value>, KubeError> {
    json.get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| KubeError::Unreadable {
            why: "it has no `items`".into(),
        })
}

fn name_of(item: &Value) -> Result<String, KubeError> {
    item.pointer("/metadata/name")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| KubeError::Unreadable {
            why: "an item has no name".into(),
        })
}

fn count(item: &Value, pointer: &str) -> u32 {
    item.pointer(pointer)
        .and_then(Value::as_u64)
        .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
}

fn workload_of(item: &Value) -> Result<Workload, KubeError> {
    let name = name_of(item)?;
    let kind = match item.get("kind").and_then(Value::as_str) {
        Some("Deployment") => WorkloadKind::Deployment,
        Some("StatefulSet") => WorkloadKind::StatefulSet,
        Some("DaemonSet") => WorkloadKind::DaemonSet,
        Some("Job") => WorkloadKind::Job,
        other => {
            return Err(KubeError::Unreadable {
                why: format!("{name} is of a kind not asked for: {other:?}"),
            });
        }
    };
    let (desired, ready) = match kind {
        WorkloadKind::Deployment | WorkloadKind::StatefulSet => (
            item.pointer("/spec/replicas")
                .and_then(Value::as_u64)
                .map_or(1, |n| u32::try_from(n).unwrap_or(u32::MAX)),
            count(item, "/status/readyReplicas"),
        ),
        WorkloadKind::DaemonSet => (
            count(item, "/status/desiredNumberScheduled"),
            count(item, "/status/numberReady"),
        ),
        WorkloadKind::Job => (
            item.pointer("/spec/completions")
                .and_then(Value::as_u64)
                .map_or(1, |n| u32::try_from(n).unwrap_or(u32::MAX)),
            count(item, "/status/succeeded"),
        ),
    };
    let selector = item
        .pointer("/spec/selector/matchLabels")
        .and_then(Value::as_object)
        .map(|labels| {
            labels
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|v| (key.clone(), v.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    Ok(Workload {
        kind,
        name,
        desired,
        ready,
        selector,
    })
}

fn pod_of(item: &Value) -> Result<Pod, KubeError> {
    let name = name_of(item)?;
    let phase = match item.pointer("/status/phase").and_then(Value::as_str) {
        Some("Pending") => PodPhase::Pending,
        Some("Running") => PodPhase::Running,
        Some("Succeeded") => PodPhase::Succeeded,
        Some("Failed") => PodPhase::Failed,
        _ => PodPhase::Unknown,
    };
    let statuses: BTreeMap<&str, &Value> = item
        .pointer("/status/containerStatuses")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|status| Some((status.get("name")?.as_str()?, status)))
                .collect()
        })
        .unwrap_or_default();
    let containers = item
        .pointer("/spec/containers")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|container| {
                    let name = container.get("name")?.as_str()?.to_owned();
                    let image = container
                        .get("image")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let status = statuses.get(name.as_str()).copied();
                    Some(Container {
                        image,
                        ready: status
                            .and_then(|s| s.get("ready"))
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        restarts: status.map_or(0, |s| count(s, "/restartCount")),
                        state: status.map_or(ContainerState::Unknown, container_state),
                        name,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Pod {
        name,
        phase,
        containers,
        owner: owner_of(item),
    })
}

/// The workload of a pod, from its controller reference. A deployment's pods are controlled by
/// a replica set the deployment named `{deployment}-{pod-template-hash}`, the hash also a label
/// of the pod: the deployment is that name less the hash. A replica set of no deployment, or any
/// other controller, gives `None`.
fn owner_of(item: &Value) -> Option<PodOwner> {
    let controller = item
        .pointer("/metadata/ownerReferences")
        .and_then(Value::as_array)?
        .iter()
        .find(|reference| reference.get("controller").and_then(Value::as_bool) == Some(true))?;
    let name = controller.get("name").and_then(Value::as_str)?;
    let (kind, name) = match controller.get("kind").and_then(Value::as_str)? {
        "ReplicaSet" => {
            let hash = item
                .pointer("/metadata/labels/pod-template-hash")
                .and_then(Value::as_str)?;
            let deployment = name.strip_suffix(hash)?.strip_suffix('-')?;
            (WorkloadKind::Deployment, deployment)
        }
        "StatefulSet" => (WorkloadKind::StatefulSet, name),
        "DaemonSet" => (WorkloadKind::DaemonSet, name),
        "Job" => (WorkloadKind::Job, name),
        _ => return None,
    };
    if name.is_empty() {
        return None;
    }
    Some(PodOwner {
        kind,
        name: name.to_owned(),
    })
}

fn container_state(status: &Value) -> ContainerState {
    let reason = |state: &Value| {
        state
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    if let Some(waiting) = status.pointer("/state/waiting") {
        ContainerState::Waiting {
            reason: reason(waiting),
        }
    } else if status.pointer("/state/running").is_some() {
        ContainerState::Running
    } else if let Some(terminated) = status.pointer("/state/terminated") {
        ContainerState::Terminated {
            exit_code: terminated
                .get("exitCode")
                .and_then(Value::as_i64)
                .and_then(|code| i32::try_from(code).ok())
                .unwrap_or(-1),
            reason: reason(terminated),
        }
    } else {
        ContainerState::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_could_be_read_as_something_else_are_refused() {
        for bad in [
            "",
            "-A",
            "--all-namespaces",
            "a b",
            "Apps",
            "a_b",
            "a/b",
            "a-",
        ] {
            assert!(namespace_arg(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            namespace_arg("spelaion-apps").unwrap(),
            "--namespace=spelaion-apps"
        );
        for bad in ["", "-o=yaml", "--kubeconfig=/etc/x", "a\nb"] {
            assert!(context_arg(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            context_arg("arn:aws:eks:eu-west-1:1:cluster/prod").unwrap(),
            "--context=arn:aws:eks:eu-west-1:1:cluster/prod"
        );
        let good = BTreeMap::from([
            ("app".to_owned(), "web".to_owned()),
            ("app.kubernetes.io/name".to_owned(), "web-1.0".to_owned()),
        ]);
        assert_eq!(
            selector_arg(&good).unwrap(),
            "--selector=app=web,app.kubernetes.io/name=web-1.0"
        );
        for (key, value) in [
            ("app", "web,tier=db"),
            ("app", "a b"),
            ("app!", "x"),
            ("app", "-x"),
            ("in (a)", "x"),
        ] {
            let selector = BTreeMap::from([(key.to_owned(), value.to_owned())]);
            assert!(selector_arg(&selector).is_err(), "{key}={value}");
        }
    }

    #[test]
    fn kubectls_messages_are_states() {
        let forbidden = "Error from server (Forbidden): deployments.apps is forbidden: User \"r\" \
                         cannot list resource \"deployments\"";
        assert!(matches!(classify(forbidden), KubeError::Forbidden { .. }));
        assert!(matches!(
            classify("error: You must be logged in to the server (Unauthorized)"),
            KubeError::Unauthorized { .. }
        ));
        assert!(matches!(
            classify(
                "Unable to connect to the server: dial tcp 127.0.0.1:1: connectex: No connection"
            ),
            KubeError::Unreachable { .. }
        ));
        assert!(matches!(
            classify("error: context \"x\" does not exist"),
            KubeError::Failed { .. }
        ));
        let long = "x".repeat(5000);
        let KubeError::Failed { message } = classify(&long) else {
            panic!();
        };
        assert!(message.len() < 2100);
    }

    #[test]
    fn a_pods_containers_and_their_states_are_read() {
        let pod: Value = serde_json::json!({
            "metadata": {"name": "web-1"},
            "spec": {"containers": [
                {"name": "main", "image": "alpine:3.20"},
                {"name": "sidecar", "image": "alpine:3.20"},
                {"name": "late", "image": "busybox"}
            ]},
            "status": {"phase": "Running", "containerStatuses": [
                {"name": "main", "ready": true, "restartCount": 2, "state": {"running": {}}},
                {"name": "sidecar", "ready": false, "restartCount": 0,
                 "state": {"waiting": {"reason": "CrashLoopBackOff"}}}
            ]}
        });
        let pod = pod_of(&pod).unwrap();
        assert_eq!(pod.phase, PodPhase::Running);
        assert_eq!(pod.containers[0].state, ContainerState::Running);
        assert_eq!(pod.containers[0].restarts, 2);
        assert!(pod.containers[0].ready);
        assert_eq!(
            pod.containers[1].state,
            ContainerState::Waiting {
                reason: "CrashLoopBackOff".into()
            }
        );
        assert_eq!(pod.containers[2].state, ContainerState::Unknown);
        assert_eq!(
            pod.owner, None,
            "a pod of no controller belongs to no workload"
        );
    }

    #[test]
    fn a_pods_workload_is_read_from_its_controller_reference() {
        let pod = |references: Value, labels: Value| {
            pod_of(&serde_json::json!({
                "metadata": {"name": "p", "labels": labels, "ownerReferences": references},
                "status": {"phase": "Running"}
            }))
            .unwrap()
            .owner
        };
        let owner = |kind, name: &str| {
            Some(PodOwner {
                kind,
                name: name.to_owned(),
            })
        };
        let hash = serde_json::json!({"app": "trio", "pod-template-hash": "5d8f7c9b4"});
        assert_eq!(
            pod(
                serde_json::json!([{"kind": "ReplicaSet", "name": "trio-5d8f7c9b4", "controller": true}]),
                hash.clone()
            ),
            owner(WorkloadKind::Deployment, "trio"),
            "a deployment's pod, through its replica set"
        );
        assert_eq!(
            pod(
                serde_json::json!([{"kind": "ReplicaSet", "name": "colombia-dashboard-1-5d8f7c9b4", "controller": true}]),
                hash.clone()
            ),
            owner(WorkloadKind::Deployment, "colombia-dashboard-1"),
        );
        assert_eq!(
            pod(
                serde_json::json!([{"kind": "ReplicaSet", "name": "alone", "controller": true}]),
                hash.clone()
            ),
            None,
            "a replica set of no deployment"
        );
        assert_eq!(
            pod(
                serde_json::json!([{"kind": "ReplicaSet", "name": "trio-5d8f7c9b4", "controller": true}]),
                serde_json::json!({"app": "trio"})
            ),
            None,
            "no hash, no deployment"
        );
        assert_eq!(
            pod(
                serde_json::json!([{"kind": "ReplicaSet", "name": "-5d8f7c9b4", "controller": true}]),
                hash.clone()
            ),
            None,
            "no name left"
        );
        for (kind, workload) in [
            ("StatefulSet", WorkloadKind::StatefulSet),
            ("DaemonSet", WorkloadKind::DaemonSet),
            ("Job", WorkloadKind::Job),
        ] {
            assert_eq!(
                pod(
                    serde_json::json!([{"kind": kind, "name": "db", "controller": true}]),
                    serde_json::json!({})
                ),
                owner(workload, "db"),
                "{kind}"
            );
        }
        assert_eq!(
            pod(
                serde_json::json!([
                    {"kind": "StatefulSet", "name": "not-the-controller"},
                    {"kind": "Job", "name": "once", "controller": true}
                ]),
                serde_json::json!({})
            ),
            owner(WorkloadKind::Job, "once"),
            "only the controller counts"
        );
        assert_eq!(
            pod(
                serde_json::json!([{"kind": "Node", "name": "k3s", "controller": true}]),
                serde_json::json!({})
            ),
            None,
            "a static pod's node is no workload"
        );
    }

    #[test]
    fn kubectls_listening_line_gives_the_local_port() {
        assert_eq!(
            listening_port("Forwarding from 127.0.0.1:41817 -> 8080"),
            Some(41817)
        );
        assert_eq!(listening_port("Forwarding from [::1]:41817 -> 8080"), None);
        assert_eq!(listening_port("Handling connection for 41817"), None);
    }

    #[tokio::test]
    async fn a_forwards_names_are_refused_before_anything_runs() {
        let forwards = Forwards::new();
        let Ok(kubectl) = Kubectl::new(
            &std::env::current_exe().unwrap().display().to_string(),
            None,
        ) else {
            return;
        };
        for (namespace, target, to_port) in [
            ("--all-namespaces", KubeTarget::Service("web".into()), 80),
            (
                "apps",
                KubeTarget::Service("web --address=0.0.0.0".into()),
                80,
            ),
            ("apps", KubeTarget::Pod("-p".into()), 80),
            ("apps", KubeTarget::Pod("web".into()), 0),
        ] {
            assert!(matches!(
                kubectl.port_forward(&forwards, "admin", namespace, target, 0, to_port),
                Err(KubeError::BadName { .. })
            ));
        }
        assert!(
            forwards.list().is_empty(),
            "nothing was listed, nothing ran"
        );
    }

    #[test]
    fn a_pod_session_s_command_is_fixed_parts_and_the_checked_names() {
        use crate::containers::ContainerSession;
        let target =
            |context: &str, namespace: &str, pod: &str, container: Option<&str>, session| {
                PodTarget {
                    context: context.into(),
                    namespace: namespace.into(),
                    pod: pod.into(),
                    container: container.map(Into::into),
                    session,
                }
            };
        let shell = target(
            "test",
            "apps",
            "web-1",
            Some("main"),
            ContainerSession::Shell,
        );
        assert_eq!(
            shell.host_command(ShellMark::of(7)).unwrap(),
            "kubectl exec -it --context=test --namespace=apps web-1 --container=main -- \
             sh -c 'export SPELAION_SESSION=$1.$$.; if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi' sh 7"
        );
        assert_eq!(
            target("test", "apps", "once-x", None, ContainerSession::Logs)
                .host_command(ShellMark::of(7))
                .unwrap(),
            "kubectl logs --follow --tail=500 --context=test --namespace=apps once-x"
        );
        assert_eq!(
            shell.running_command().unwrap(),
            "kubectl get pod --context=test --namespace=apps web-1 \
             '--output=jsonpath={.status.phase}{.metadata.deletionTimestamp}'"
        );
        for (context, namespace, pod, container) in [
            ("a b", "apps", "web", None),
            ("$(id)", "apps", "web", None),
            ("-o=yaml", "apps", "web", None),
            ("test", "--all-namespaces", "web", None),
            ("test", "apps", "web; id", None),
            ("test", "apps", "-it", None),
            ("test", "apps", "web", Some("main --privileged")),
            ("test", "apps", "web", Some("`id`")),
        ] {
            for session in [ContainerSession::Shell, ContainerSession::Logs] {
                let target = target(context, namespace, pod, container, session);
                assert!(
                    matches!(
                        target.host_command(ShellMark::of(7)),
                        Err(KubeError::BadName { .. })
                    ),
                    "{target:?}"
                );
                assert!(target.running_command().is_err(), "{target:?}");
                assert!(
                    matches!(target.local_arguments(), Err(KubeError::BadName { .. })),
                    "{target:?}"
                );
            }
        }
        // This machine's kubectl (SSH-101): the same command as a list, the script one argument.
        assert_eq!(
            shell.local_arguments().unwrap(),
            [
                "exec",
                "-it",
                "--context=test",
                "--namespace=apps",
                "web-1",
                "--container=main",
                "--",
                "sh",
                "-c",
                SHELL_BODY,
                "sh",
            ]
        );
        assert_eq!(
            target("test", "apps", "once-x", None, ContainerSession::Logs)
                .local_arguments()
                .unwrap(),
            [
                "logs",
                "--follow",
                "--tail=500",
                "--context=test",
                "--namespace=apps",
                "once-x"
            ]
        );
    }

    #[test]
    fn only_what_a_shell_reads_as_itself_is_sent_to_a_host() {
        for good in [
            "--context=arn:aws:eks:eu-west-1:1:cluster/prod",
            "--context=me@cluster",
            "--namespace=spelaion-apps",
            "--selector=app=web,app.kubernetes.io/name=web-1.0",
            "deployments.apps,statefulsets.apps",
        ] {
            assert!(bare(good), "{good}");
        }
        for bad in [
            "--context=a'b",
            "--context=a b",
            "--context=a;b",
            "--context=$(id)",
            "--context=`id`",
            r"--context=a\b",
            "--context=a\"b",
            "--context=a|b",
            "--context=a&b",
            "--context=a*",
            "--context=~root",
            "",
        ] {
            assert!(!bare(bad), "{bad}");
        }
    }

    #[test]
    fn a_missing_kubectl_is_its_own_state() {
        assert!(matches!(
            Kubectl::new("spelaion-no-such-kubectl", None),
            Err(KubeError::NotInstalled { .. })
        ));
        assert!(matches!(
            Kubectl::new("", None),
            Err(KubeError::NotInstalled { .. })
        ));
    }
}
