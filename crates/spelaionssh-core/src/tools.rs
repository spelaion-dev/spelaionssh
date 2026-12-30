//! External tools (ADR-018, CONN-8, SSH-127): a server opened in another program.
//!
//! A tool runs from a list of arguments, never a shell line; each placeholder's value stays
//! inside the argument it is written in, and a value that would turn an argument into an option
//! is refused. There is no placeholder for a secret. When the server is behind hops or a proxy,
//! a forward on `127.0.0.1`, on a free port, carries the tool to the server's port through the
//! route; it is listed with the other forwards, and closes when the tool ends or the person
//! closes it. Only the person starts a tool ([`crate::Core::start_tool`]): never an agent, the
//! MCP server or a reconnect.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use spelaion_transport::{Route, Target};
use spelaionssh_config::{ConnectionKey, ResolvedConnection, ResolvedTool, ToolDefinition};
use tokio::sync::mpsc;

use crate::forwards::{Forward, ForwardId, ForwardState, Forwards, StartedBy};
use crate::route::RouteSecrets;
use crate::said::Said;
use crate::secrets::SecretsReader;

/// A started tool, for as long as the app runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ToolId(pub u64);

/// A started tool's one lifecycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolState {
    /// Its route and its forward are being opened.
    Starting,
    /// The program runs; `forward` is the forward that carries it, when there is one.
    Running {
        forward: Option<ForwardId>,
    },
    /// The program ended with this exit code (`None`: killed, or a code the system has not).
    Ended {
        code: Option<i32>,
    },
    Failed {
        message: Said,
    },
}

/// A started tool, as [`Tools::list`] gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSummary {
    pub id: ToolId,
    pub connection: ConnectionKey,
    pub tool: String,
    pub state: ToolState,
}

/// A change of a started tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolEvent {
    pub id: ToolId,
    pub state: ToolState,
}

/// The values a tool's placeholders take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolValues {
    pub name: String,
    pub host: String,
    pub port: Option<u16>,
    pub user: String,
    pub tags: Vec<String>,
    /// `{scheme}`: `http` or `https`.
    pub scheme: spelaionssh_config::ToolScheme,
    /// `{path}`: a page's path the configuration checked (`web_path_problem`).
    pub path: String,
}

/// A tool's arguments with its placeholders filled in (ADR-018). Each argument stays one: a
/// value with a space, a quote or a `;` is part of its argument and nothing more, since no
/// shell ever reads them. Refused: a value with a control character, and an argument that a
/// value would turn into an option (it starts with `-` only because of what was put in it).
pub fn tool_arguments(
    template: &[String],
    values: &ToolValues,
) -> Result<Vec<String>, ArgumentProblem> {
    let port = values.port.map(|port| port.to_string()).unwrap_or_default();
    let tags = values.tags.join(",");
    let value_of = |name: &str| -> Option<&str> {
        Some(match name {
            "name" => &values.name,
            "host" => &values.host,
            "port" => &port,
            "user" => &values.user,
            "tags" => &tags,
            "scheme" => values.scheme.as_str(),
            "path" => &values.path,
            _ => return None,
        })
    };
    template
        .iter()
        .map(|argument| {
            let mut out = String::new();
            let mut rest = argument.as_str();
            while let Some(open) = rest.find('{') {
                out.push_str(&rest[..open]);
                let after = &rest[open + 1..];
                let close = after
                    .find('}')
                    .ok_or_else(|| ArgumentProblem::BraceNotClosed {
                        argument: argument.clone(),
                    })?;
                let name = &after[..close];
                let value = value_of(name).ok_or_else(|| ArgumentProblem::NotAPlaceholder {
                    name: name.to_owned(),
                })?;
                if value.chars().any(char::is_control) {
                    return Err(ArgumentProblem::ControlCharacter {
                        name: name.to_owned(),
                    });
                }
                out.push_str(value);
                rest = &after[close + 1..];
            }
            out.push_str(rest);
            if out.starts_with('-') && !argument.starts_with('-') {
                return Err(ArgumentProblem::BecomesOption { argument: out });
            }
            Ok(out)
        })
        .collect()
}

/// Where `program` is on this machine: a path as written, or a name found on the `PATH`. On
/// Windows a name is found only with an extension of `PATHEXT` (`.exe`, …): a file of that name
/// with no extension is never started (ADR-015's finding).
pub fn find_program(program: &str) -> Result<PathBuf, ProgramMissing> {
    find_program_on(program, None)
}

/// [`find_program`] on `path` instead of this process's `PATH` when it is given (a test's, or
/// one with no engine on it, SSH-98).
pub fn find_program_on(
    program: &str,
    path: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, ProgramMissing> {
    let own = std::env::var_os("PATH").unwrap_or_default();
    let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE".into());
    find_program_in(program, path.unwrap_or(&own), &pathext, cfg!(windows))
}

/// [`find_program`] with the `PATH`, the `PATHEXT` and the system given.
fn find_program_in(
    program: &str,
    path: &std::ffi::OsStr,
    pathext: &str,
    windows: bool,
) -> Result<PathBuf, ProgramMissing> {
    let named = Path::new(program);
    if named.components().count() > 1 || named.is_absolute() {
        return if named.is_file() {
            Ok(named.to_path_buf())
        } else {
            Err(ProgramMissing::NoFile {
                program: program.to_owned(),
            })
        };
    }
    let extensions: Vec<String> = if windows {
        let lower = program.to_ascii_lowercase();
        let exts: Vec<String> = pathext
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        if exts.iter().any(|ext| lower.ends_with(ext.as_str())) {
            // Written with its extension already: as it is.
            vec![String::new()]
        } else {
            exts
        }
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(path) {
        for ext in &extensions {
            let candidate = dir.join(format!("{program}{ext}"));
            if candidate.is_file() && executable(&candidate) {
                return Ok(candidate);
            }
        }
    }
    Err(ProgramMissing::NotOnPath {
        program: program.to_owned(),
    })
}

/// Why a tool's arguments could not be made from a server's values (ADR-018).
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, thiserror::Error, serde::Serialize, serde::Deserialize,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArgumentProblem {
    /// A `{` of the argument as written is not closed.
    #[error("`{argument}`: a `{{` is not closed")]
    BraceNotClosed { argument: String },
    /// `{name}` names no value.
    #[error("`{{{name}}}` is not a placeholder")]
    NotAPlaceholder { name: String },
    /// The server's value for `{name}` has a control character.
    #[error("the {name} of the server has a control character: it is not handed to a program")]
    ControlCharacter { name: String },
    /// The argument, filled in, would begin with `-` because of a value.
    #[error(
        "`{argument}` would be read as an option by the program: a server's value never becomes one"
    )]
    BecomesOption { argument: String },
}

/// A program this machine was to start, and does not have: as written, a path or a name.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, thiserror::Error, serde::Serialize, serde::Deserialize,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProgramMissing {
    /// A path that is not a file.
    #[error("{program} is not on this machine")]
    NoFile { program: String },
    /// A name found in no folder of the `PATH`.
    #[error("{program} is not on this machine (it is not on the PATH)")]
    NotOnPath { program: String },
}

/// Why a tool did not start (SSH-127): refused before anything started.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StartToolError {
    /// The server does not resolve now.
    #[error(transparent)]
    Resolve(spelaionssh_config::ResolveError),
    /// The server names no tool of that name.
    #[error("{server} has no tool `{name}`")]
    NoTool { server: String, name: String },
    /// The person's machine has no tool of that name.
    #[error("the tool `{name}` is not set up on this machine: define it in your ssh/tools.toml")]
    NotSetUp { name: String },
    /// The tool's program is not on this machine.
    #[error(transparent)]
    Program(ProgramMissing),
    /// The server is behind hops or a proxy, and the tool names no port to forward.
    #[error("the tool `{name}` names no port of the server to forward")]
    NoPort { name: String },
    /// A password of the route could not be read: why, for the person (it never holds one).
    #[error("{}", .0.for_person())]
    Secrets(crate::secrets::SecretError),
    /// Reading the route's passwords stopped before it ended.
    #[error("reading the route's passwords stopped")]
    SecretsStopped,
    /// The route has no hops.
    #[error("the route has no hops")]
    NoHops,
}

#[cfg(unix)]
pub(crate) fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(_path: &Path) -> bool {
    true
}

/// Whether this machine can start a tool a server names (ADR-018): what the window shows
/// beside it, never hiding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolAvailability {
    /// Its program is on this machine.
    Ready,
    /// Neither the person's `ssh/tools.toml` nor the app defines a tool of that name.
    NotSetUp,
    /// It is defined, but its program is not on this machine.
    ProgramMissing { program: String },
}

/// Whether `definition` (`None`: no tool of that name) can start here: the same lookup
/// [`crate::Core::start_tool`] makes before anything starts.
pub fn tool_availability(definition: Option<&ToolDefinition>) -> ToolAvailability {
    match definition {
        None => ToolAvailability::NotSetUp,
        Some(definition) => match find_program(&definition.program) {
            Ok(_) => ToolAvailability::Ready,
            Err(_) => ToolAvailability::ProgramMissing {
                program: definition.program.clone(),
            },
        },
    }
}

/// The core's started tools, for every window. Cloning it shares them.
#[derive(Clone, Default)]
pub struct Tools {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    next: u64,
    entries: HashMap<ToolId, Entry>,
    listeners: Vec<mpsc::UnboundedSender<ToolEvent>>,
}

struct Entry {
    connection: ConnectionKey,
    tool: String,
    state: ToolState,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Tools {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Every change of every started tool, from now on.
    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<ToolEvent> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.lock().listeners.push(sender);
        receiver
    }

    /// Every started tool, oldest first.
    pub fn list(&self) -> Vec<ToolSummary> {
        let state = self.lock();
        let mut list: Vec<ToolSummary> = state
            .entries
            .iter()
            .map(|(id, entry)| ToolSummary {
                id: *id,
                connection: entry.connection.clone(),
                tool: entry.tool.clone(),
                state: entry.state.clone(),
            })
            .collect();
        list.sort_by_key(|summary| summary.id);
        list
    }

    pub fn state(&self, id: ToolId) -> Option<ToolState> {
        self.lock()
            .entries
            .get(&id)
            .map(|entry| entry.state.clone())
    }

    /// Forgets the tools that ended or failed; how many.
    pub fn clear_finished(&self) -> usize {
        let mut state = self.lock();
        let before = state.entries.len();
        state.entries.retain(|_, entry| {
            !matches!(
                entry.state,
                ToolState::Ended { .. } | ToolState::Failed { .. }
            )
        });
        before - state.entries.len()
    }

    /// Stops a started tool: its program is killed and its forward closed.
    pub fn stop(&self, id: ToolId) {
        let task = self
            .lock()
            .entries
            .get_mut(&id)
            .and_then(|entry| entry.task.take());
        if let Some(task) = task {
            task.abort();
        }
        if matches!(
            self.state(id),
            Some(ToolState::Starting | ToolState::Running { .. })
        ) {
            self.set(id, ToolState::Ended { code: None });
        }
    }

    fn starting(&self, connection: ConnectionKey, tool: String) -> ToolId {
        let mut state = self.lock();
        state.next += 1;
        let id = ToolId(state.next);
        state.entries.insert(
            id,
            Entry {
                connection,
                tool,
                state: ToolState::Starting,
                task: None,
            },
        );
        announce(&mut state, id, ToolState::Starting);
        id
    }

    fn set(&self, id: ToolId, next: ToolState) {
        let mut state = self.lock();
        let Some(entry) = state.entries.get_mut(&id) else {
            return;
        };
        if matches!(
            entry.state,
            ToolState::Ended { .. } | ToolState::Failed { .. }
        ) {
            return;
        }
        entry.state = next.clone();
        announce(&mut state, id, next);
    }

    fn running(&self, id: ToolId, task: tokio::task::JoinHandle<()>) {
        let mut state = self.lock();
        match state.entries.get_mut(&id) {
            Some(entry) if !matches!(entry.state, ToolState::Ended { .. }) => {
                entry.task = Some(task)
            }
            Some(_) | None => task.abort(),
        }
    }
}

fn announce(state: &mut State, id: ToolId, next: ToolState) {
    state.listeners.retain(|listener| {
        listener
            .send(ToolEvent {
                id,
                state: next.clone(),
            })
            .is_ok()
    });
}

/// How the tool reaches the server: straight, or through the route to its `port`.
pub(crate) enum Way {
    Direct,
    Route {
        /// Its passwords; `None` to read them once what runs before connecting has ended well.
        secrets: Option<RouteSecrets>,
        /// The server's.
        port: u16,
        known_hosts: spelaion_transport::KnownHosts,
    },
}

/// What [`start`] needs, all checked by the caller: the tool, its program on this machine, and
/// how it reaches the server.
pub(crate) struct Launch {
    pub(crate) key: ConnectionKey,
    pub(crate) connection: ResolvedConnection,
    pub(crate) tool: ResolvedTool,
    pub(crate) definition: ToolDefinition,
    pub(crate) program: PathBuf,
    pub(crate) way: Way,
    /// The window that started it: the route's questions, and a team folder's first ask for
    /// the server's tool that runs before connecting.
    pub(crate) interaction: Arc<dyn spelaion_transport::Interaction>,
    /// The person's own folder, where a yes to that ask is kept.
    pub(crate) personal: PathBuf,
    /// What runs the program of the person's network profile (ADR-046).
    pub(crate) profile_programs: crate::before_connect::ProfilePrograms,
    pub(crate) secrets_reader: SecretsReader,
}

/// Starts a tool: its forward first when it goes through the route, then its program.
pub(crate) fn start(tools: &Tools, forwards: &Forwards, launch: Launch) -> ToolId {
    let id = tools.starting(launch.key.clone(), launch.tool.name.clone());
    let (tools_task, forwards_task) = (tools.clone(), forwards.clone());
    let task = tokio::spawn(async move {
        let result = run(&tools_task, &forwards_task, id, launch).await;
        if let Err(message) = result {
            tools_task.set(id, ToolState::Failed { message });
        }
    });
    tools.running(id, task);
    id
}

async fn run(tools: &Tools, forwards: &Forwards, id: ToolId, launch: Launch) -> Result<(), Said> {
    let Launch {
        key,
        connection,
        tool,
        definition,
        program,
        way,
        interaction,
        personal,
        profile_programs,
        secrets_reader,
    } = launch;
    // The server's tool that runs before connecting (ADR-018, SSH-180): before the route
    // opens, or before the program reaches the server straight. Stopping the tool kills it.
    crate::before_connect::prepare(&connection, &personal, interaction.as_ref())
        .await
        .map_err(|stopped| stopped.described())?;
    // Then the program of its network profile (ADR-046): this route is the tool's own, also when
    // the profile is only that program and the tool reaches the server straight.
    if let Some(program) = &connection.route.before {
        profile_programs
            .run(program)
            .await
            .map_err(|stopped| stopped.described())?;
    }
    let server_host = match &connection.endpoint {
        spelaionssh_config::ResolvedEndpoint::Ssh { server } => server.host.clone(),
        spelaionssh_config::ResolvedEndpoint::Telnet { host, .. } => host.clone(),
    };
    let user = match &connection.endpoint {
        spelaionssh_config::ResolvedEndpoint::Ssh { server } => server.user.clone(),
        spelaionssh_config::ResolvedEndpoint::Telnet { .. } => String::new(),
    };
    let mut values = ToolValues {
        name: connection.name.clone(),
        host: server_host.clone(),
        port: tool.port,
        user,
        tags: Vec::new(),
        scheme: tool.scheme,
        path: tool.path.clone(),
    };
    // The forward, when the tool goes through the route: listening before the program starts.
    let mut forward: Option<(ForwardId, tokio::task::JoinHandle<()>)> = None;
    if let Way::Route {
        secrets,
        port,
        known_hosts,
    } = way
    {
        let secrets = match secrets {
            Some(secrets) => secrets,
            None => {
                let read = secrets_reader.of(&connection).await;
                read.map_err(|why| why.for_person())?.secrets
            }
        };
        let (spec, host) = crate::route::tunnel(&connection, secrets)
            .ok_or_else(|| StartToolError::NoHops.to_string())?;
        let target = Target { host, port };
        let route = Route::connect_observed(&spec, &known_hosts, interaction, &|_| {})
            .await
            .map_err(|error| format!("the route to {server_host} could not be opened: {error}"))?;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|error| format!("no local port to listen on: {error}"))?;
        let local = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let forward_id = forwards.opening(
            crate::forwards::ForwardOwner::Connection(key.clone()),
            Forward::Local {
                port: local,
                to_host: target.host.clone(),
                to_port: target.port,
            },
            StartedBy::Itself,
        );
        let forward_id = forward_id.map_err(|refused| refused.to_string())?;
        forwards.set(
            forward_id,
            ForwardState::Listening {
                port: u32::from(local),
            },
        );
        let route = Arc::new(route);
        let task = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (route, target) = (route.clone(), target.clone());
                tokio::spawn(async move {
                    if let Ok(mut stream) = route.stream(&target).await {
                        let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                    }
                });
            }
        });
        forwards.attach(forward_id, task.abort_handle());
        values.host = "127.0.0.1".into();
        values.port = Some(local);
        forward = Some((forward_id, task));
    }
    let close_forward = |forward: &Option<(ForwardId, tokio::task::JoinHandle<()>)>| {
        if let Some((forward_id, _)) = forward {
            forwards.stop(*forward_id);
        }
    };
    let arguments = match tool_arguments(&definition.args, &values) {
        Ok(arguments) => arguments,
        Err(problem) => {
            close_forward(&forward);
            return Err(problem.to_string().into());
        }
    };
    // From a list of arguments: no shell reads them. Killed if the person stops the tool.
    let mut child = match tokio::process::Command::new(&program)
        .args(&arguments)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            close_forward(&forward);
            return Err(format!("{} could not start: {error}", program.display()).into());
        }
    };
    tools.set(
        id,
        ToolState::Running {
            forward: forward.as_ref().map(|(forward_id, _)| *forward_id),
        },
    );
    let status = child.wait().await;
    let code = status.ok().and_then(|status| status.code());
    if definition.detaches {
        // The program handed the server to another (a browser): the forward stays until the
        // person closes it, and the tool is running while it does.
        if let Some((_, task)) = forward {
            let _ = task.await;
        }
    } else {
        close_forward(&forward);
    }
    tools.set(id, ToolState::Ended { code });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(host: &str, name: &str, tags: &[&str]) -> ToolValues {
        ToolValues {
            name: name.into(),
            host: host.into(),
            port: Some(3389),
            user: "ana".into(),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            scheme: spelaionssh_config::ToolScheme::Https,
            path: "/admin?tab=1".into(),
        }
    }

    fn template(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    /// The barrier: a server's host, name and tags can add no argument, no option and nothing
    /// a shell would read; each stays inside the argument it is written in.
    #[test]
    fn a_servers_values_stay_inside_their_argument() {
        let args = template(&["/v:{host}:{port}", "--title", "{name} [{tags}]"]);
        let out = tool_arguments(&args, &values("web-1", "Web 1", &["prod", "eu"])).unwrap();
        assert_eq!(out, ["/v:web-1:3389", "--title", "Web 1 [prod,eu]"]);

        // A second argument: the space stays inside.
        let out = tool_arguments(&args, &values("a b", "x --evil y", &["t1 t2"])).unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(out[2], "x --evil y [t1 t2]");
        // A shell character: just a character.
        let out = tool_arguments(&args, &values("h;calc", "$(id) `id` | x & y", &[])).unwrap();
        assert_eq!(out[0], "/v:h;calc:3389");
        assert_eq!(out[2], "$(id) `id` | x & y []");
        // An option, through the host, the name or the tags, where the argument is the value.
        let bare = template(&["{host}", "{name}", "{tags}"]);
        for (host, name, tags) in [
            ("-oProxyCommand=calc", "n", vec!["t"]),
            ("h", "--help", vec!["t"]),
            ("h", "n", vec!["-x"]),
        ] {
            assert!(
                tool_arguments(&bare, &values(host, name, &tags)).is_err(),
                "{host} {name} {tags:?}"
            );
        }
        // An argument that is an option already stays one, with a value after it.
        let option = template(&["--host={host}"]);
        assert_eq!(
            tool_arguments(&option, &values("-x", "n", &[])).unwrap(),
            ["--host=-x"]
        );
        // A control character (a new line) is never handed over.
        assert!(tool_arguments(&bare, &values("h\nx", "n", &[])).is_err());
        assert!(tool_arguments(&template(&["{password}"]), &values("h", "n", &[])).is_err());
    }

    /// A web page's scheme and path fill their placeholders inside one argument; a path the
    /// configuration checked can never make an option, and one with a control character that
    /// slipped past it is still refused here.
    #[test]
    fn a_web_page_s_scheme_and_path_stay_inside_their_argument() {
        let web = template(&["{scheme}://{host}:{port}{path}"]);
        assert_eq!(
            tool_arguments(&web, &values("web-1", "n", &[])).unwrap(),
            ["https://web-1:3389/admin?tab=1"]
        );
        let bare = template(&["{path}"]);
        let mut odd = values("h", "n", &[]);
        odd.path = "/a\nb".into();
        assert!(tool_arguments(&bare, &odd).is_err());
    }

    #[test]
    fn availability_says_what_is_missing_and_never_hides_a_tool() {
        assert_eq!(tool_availability(None), ToolAvailability::NotSetUp);
        let mut definition = ToolDefinition {
            name: "x".into(),
            program: "spelaion-no-such-program".into(),
            args: Vec::new(),
            port: None,
            built_in: false,
            detaches: false,
            time_limit: 60,
        };
        assert_eq!(
            tool_availability(Some(&definition)),
            ToolAvailability::ProgramMissing {
                program: "spelaion-no-such-program".into()
            }
        );
        definition.program = if cfg!(windows) { "cmd" } else { "sh" }.into();
        assert_eq!(
            tool_availability(Some(&definition)),
            ToolAvailability::Ready
        );
    }

    #[test]
    fn a_program_is_found_on_the_path_or_refused() {
        let missing = find_program("spelaion-no-such-program").unwrap_err();
        assert_eq!(
            missing,
            ProgramMissing::NotOnPath {
                program: "spelaion-no-such-program".into()
            }
        );
        assert!(
            missing.to_string().contains("not on this machine"),
            "{missing}"
        );
        assert!(find_program("/no/such/dir/program").is_err());
        // A program every system has.
        let shell = if cfg!(windows) { "cmd" } else { "sh" };
        let found = find_program(shell).unwrap();
        if cfg!(windows) {
            assert!(
                found.extension().is_some(),
                "on Windows a program is started by its full name: {}",
                found.display()
            );
        }
    }

    /// A file of the program's name with no extension, first on the `PATH`, is never the one
    /// started where extensions name programs: what made `CreateProcess` fail in SSH-91.
    #[test]
    fn an_extensionless_file_on_the_path_is_never_started() {
        let dir = spelaionssh_testing::folder();
        std::fs::write(dir.path().join("spelaiontool"), b"not a program").unwrap();
        let path = std::env::join_paths([dir.path().to_path_buf()]).unwrap();
        let found = find_program_in("spelaiontool", &path, ".COM;.EXE", true);
        assert!(found.is_err(), "{found:?}");
        let exe = dir.path().join("spelaiontool.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        // Where the test runs on Unix, the stand-in must be executable to be found at all.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let found = find_program_in("spelaiontool", &path, ".COM;.EXE", true).unwrap();
        assert_eq!(found, dir.path().join("spelaiontool.exe"));
        let found = find_program_in("spelaiontool.exe", &path, ".COM;.EXE", true).unwrap();
        assert_eq!(found, dir.path().join("spelaiontool.exe"));
    }
}
