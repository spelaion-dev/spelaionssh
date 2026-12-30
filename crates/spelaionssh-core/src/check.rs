//! "Test connection" (ROUTE-5): each part of a server's route, or of a network profile alone,
//! reached in order on a connection of its own, and each part's result. What runs before a route
//! opens runs first, and nothing of the route is tried if it fails: the server's own tool
//! (ADR-018), then the program of the person's network profile (ADR-046). Nothing is opened on the
//! server: an SSH server is logged in to and closed, a Telnet device is connected to and closed,
//! and a profile's last hop is logged in to and closed.
//!
//! The questions it raises (a team folder's first ask for a tool, an unknown host key, a password)
//! go to whoever asked, as when a session connects; a host key is checked exactly as then, and a
//! changed one fails the part. No password typed here is remembered, and no connection of the
//! core's sessions is used.

use std::path::Path;
use std::sync::{Arc, Mutex};

use spelaion_transport::{Interaction, KnownHosts, RouteSpec, RouteStage, Target, TransportError};
use spelaionssh_config::{
    NetworkOptions, ResolvedConnection, ResolvedEndpoint, ResolvedProfileProgram, ResolvedRoute,
};

use crate::actor::failure_kind;
use crate::before_connect::{ProfilePrograms, Stopped, prepare};
use crate::route::{self, Plan, RouteSecrets};
use crate::said::Said;
use crate::session::FailureKind;

/// One part of a route, in the order the test reaches them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckPart {
    /// The person's tool that the server runs before connecting, by its name (ADR-018).
    Tool {
        name: String,
    },
    /// The program the network profile runs before its route opens, as its file writes it.
    Program {
        profile: String,
        program: String,
    },
    Proxy {
        host: String,
        port: u16,
    },
    /// A jump server, counted from 1.
    Hop {
        number: usize,
        host: String,
        port: u16,
    },
    /// The server itself: the SSH login at the end of the route, or the Telnet device.
    Server {
        host: String,
        port: u16,
    },
}

/// How one part went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    Reached,
    /// Why, as a kind with its values (the hop counted from 1, its host), worded by whoever
    /// shows it, exactly as a session that did not connect; `message` is the transport's own
    /// sentence, in English, for a log.
    Failed {
        kind: FailureKind,
        message: String,
    },
    /// A part before it failed, so it was not tried.
    NotTried,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckStep {
    pub part: CheckPart,
    pub outcome: CheckOutcome,
    /// The last of what the server's tool or the profile's program wrote, when it stopped the test:
    /// its own words, for the person who tests and to be kept nowhere.
    pub said: Option<Said>,
}

/// The result of a connection test: every part of the route, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionCheck {
    pub steps: Vec<CheckStep>,
}

impl ConnectionCheck {
    /// Whether every part was reached.
    pub fn passed(&self) -> bool {
        self.steps
            .iter()
            .all(|step| step.outcome == CheckOutcome::Reached)
    }
}

/// What a test does: what runs first, and the parts it reports.
pub(crate) struct Subject {
    /// What runs before any of `parts`, in order.
    first: Vec<First>,
    parts: Vec<CheckPart>,
}

/// A test whose first part, what runs before the route opens, ended well.
pub(crate) struct Begun {
    steps: Vec<CheckStep>,
    parts: Vec<CheckPart>,
}

/// What runs to its end before the route opens.
enum First {
    /// The tool this server names.
    Tool {
        name: String,
        server: Box<ResolvedConnection>,
    },
    Program(ResolvedProfileProgram),
}

impl First {
    fn part(&self) -> CheckPart {
        match self {
            Self::Tool { name, .. } => CheckPart::Tool { name: name.clone() },
            Self::Program(program) => CheckPart::Program {
                profile: program.profile.clone(),
                program: program.written.clone(),
            },
        }
    }

    async fn run(&self, person: &Person<'_>) -> Result<(), Box<Stopped>> {
        match self {
            Self::Tool { server, .. } => {
                prepare(server, person.folder, person.interaction.as_ref()).await?;
            }
            Self::Program(program) => {
                person.programs.run(program).await?;
            }
        }
        Ok(())
    }
}

/// Who tests.
pub(crate) struct Person<'a> {
    /// Their own folder, where their yes to a team folder's tool is kept.
    pub(crate) folder: &'a Path,
    pub(crate) programs: &'a ProfilePrograms,
    pub(crate) interaction: Arc<dyn Interaction>,
}

/// What the transport is asked for, with its passwords read.
pub(crate) enum Reached {
    /// An SSH connection whose last hop is the last part.
    Connection(RouteSpec),
    /// A byte stream to a Telnet device, the last part.
    Stream(RouteSpec, Target),
}

/// The parts of `route` up to its jump servers, before the server.
fn route_parts(route: &ResolvedRoute) -> Vec<CheckPart> {
    let mut parts = Vec::new();
    if let Some(proxy) = &route.proxy {
        parts.push(CheckPart::Proxy {
            host: proxy.host.clone(),
            port: proxy.port,
        });
    }
    parts.extend(
        route
            .hops
            .iter()
            .enumerate()
            .map(|(index, hop)| CheckPart::Hop {
                number: index + 1,
                host: hop.host.clone(),
                port: hop.port,
            }),
    );
    parts
}

/// A server's test.
pub(crate) fn of_connection(connection: &ResolvedConnection) -> Subject {
    let mut parts = route_parts(&connection.route);
    let (host, port) = match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => (server.host.clone(), server.port),
        ResolvedEndpoint::Telnet { host, port } => (host.clone(), *port),
    };
    parts.push(CheckPart::Server { host, port });
    let tool = connection.before_connect.as_ref().map(|tool| First::Tool {
        name: tool.name.clone(),
        server: Box::new(connection.clone()),
    });
    let program = connection.route.before.clone().map(First::Program);
    Subject {
        first: tool.into_iter().chain(program).collect(),
        parts,
    }
}

/// What a server's test reaches.
pub(crate) fn connection_reached(
    connection: &ResolvedConnection,
    secrets: RouteSecrets,
) -> Reached {
    match route::plan(connection, secrets) {
        Plan::Connection { route } => Reached::Connection(route),
        Plan::Stream { route, target } => Reached::Stream(route, target),
    }
}

/// A network profile's test: its program, its proxy and its hops, the last hop logged in to. A
/// profile of a proxy alone checks the proxy, and one of a program alone, the program.
pub(crate) fn of_profile(route: &ResolvedRoute) -> Subject {
    let program = route.before.clone().map(First::Program);
    Subject {
        first: program.into_iter().collect(),
        parts: route_parts(route),
    }
}

/// What a network profile's test reaches.
pub(crate) fn profile_reached(
    route: &ResolvedRoute,
    network: NetworkOptions,
    secrets: RouteSecrets,
) -> Reached {
    let mut passwords = secrets.hops.into_iter();
    Reached::Connection(RouteSpec {
        proxy: route
            .proxy
            .as_ref()
            .map(|proxy| route::proxy_spec(proxy, secrets.proxy)),
        hops: route
            .hops
            .iter()
            .map(|hop| route::hop_spec(hop, passwords.next().flatten()))
            .collect(),
        options: route::connect_options(network),
        knock: None,
        // The hops of a profile are never offered a legacy algorithm (ADR-019).
        legacy_algorithms: false,
    })
}

/// Runs what comes first, in order. `Err` with the whole result if one fails: nothing after it is
/// tried. Dropping the future stops what runs.
pub(crate) async fn begin(subject: Subject, person: &Person<'_>) -> Result<Begun, ConnectionCheck> {
    let mut steps = Vec::new();
    let mut first = subject.first.iter();
    while let Some(runs) = first.next() {
        let (outcome, said) = match runs.run(person).await {
            Ok(()) => (CheckOutcome::Reached, None),
            Err(stopped) => (
                CheckOutcome::Failed {
                    message: crate::before_connect::failure_message(&stopped.kind),
                    kind: stopped.kind.clone(),
                },
                stopped.output_tail(),
            ),
        };
        let went_well = outcome == CheckOutcome::Reached;
        steps.push(CheckStep {
            part: runs.part(),
            outcome,
            said,
        });
        if !went_well {
            let rest = first.map(First::part).chain(subject.parts);
            steps.extend(rest.map(|part| CheckStep {
                part,
                outcome: CheckOutcome::NotTried,
                said: None,
            }));
            return Err(ConnectionCheck { steps });
        }
    }
    Ok(Begun {
        steps,
        parts: subject.parts,
    })
}

/// Reaches each part of the route, in order; the first that fails is the last one tried.
pub(crate) async fn reach_all(
    begun: Begun,
    reached: Reached,
    known_hosts: &KnownHosts,
    interaction: Arc<dyn Interaction>,
) -> ConnectionCheck {
    let Begun { mut steps, parts } = begun;
    steps.extend(reach(parts, reached, known_hosts, interaction).await);
    ConnectionCheck { steps }
}

/// Reaches the parts of the route, in order.
async fn reach(
    parts: Vec<CheckPart>,
    kind: Reached,
    known_hosts: &KnownHosts,
    interaction: Arc<dyn Interaction>,
) -> Vec<CheckStep> {
    if parts.is_empty() {
        // A profile of a program alone: there is nothing to reach.
        return Vec::new();
    }
    // The transport counts the proxy apart and the hops from 0: the part of each stage.
    let started: Arc<Mutex<Option<RouteStage>>> = Arc::new(Mutex::new(None));
    let observer = {
        let started = started.clone();
        move |stage: RouteStage| {
            *started
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(stage);
        }
    };
    let has_proxy = matches!(parts.first(), Some(CheckPart::Proxy { .. }));
    let result = match &kind {
        Reached::Connection(spec) if spec.hops.is_empty() => {
            // A proxy alone: the transport checks it when the route opens.
            match spelaion_transport::Route::connect_observed(
                spec,
                known_hosts,
                interaction,
                &observer,
            )
            .await
            {
                Ok(route) => {
                    route.close().await;
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
        Reached::Connection(spec) => {
            match spelaion_transport::connect(spec, known_hosts, interaction, observer).await {
                Ok(connection) => {
                    connection.close().await;
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
        Reached::Stream(spec, target) => {
            spelaion_transport::open_stream(spec, known_hosts, target, interaction, observer)
                .await
                .map(drop)
        }
    };
    let last = parts.len().saturating_sub(1);
    let failed_at = match &result {
        Ok(()) => None,
        // The device behind the route did not answer: the route itself was reached.
        Err(TransportError::Target { .. }) => Some(last),
        Err(_) => Some(
            match *started
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
            {
                None | Some(RouteStage::Proxy) => 0,
                Some(RouteStage::Hop(index)) => (index + usize::from(has_proxy)).min(last),
            },
        ),
    };
    let failure = result
        .err()
        .map(|error| (failure_kind(&error), error.to_string()));
    parts
        .into_iter()
        .enumerate()
        .map(|(index, part)| {
            let outcome = match failed_at {
                None => CheckOutcome::Reached,
                Some(at) if index < at => CheckOutcome::Reached,
                Some(at) if index == at => match &failure {
                    Some((kind, message)) => CheckOutcome::Failed {
                        kind: kind.clone(),
                        message: message.clone(),
                    },
                    None => CheckOutcome::NotTried,
                },
                Some(_) => CheckOutcome::NotTried,
            };
            CheckStep {
                part,
                outcome,
                said: None,
            }
        })
        .collect()
}
