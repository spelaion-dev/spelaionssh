//! "Test connection" (ROUTE-5): each part of a server's route, or of a network profile alone,
//! reached in order on a connection of its own, and each part's result. The program of the person's
//! network profile runs first, as before any route of it (ADR-046). Nothing is opened on the
//! server: an SSH server is logged in to and closed, a Telnet device is connected to and
//! closed, and a profile's last hop is logged in to and closed.
//!
//! The questions it raises (an unknown host key, a password) go to whoever asked, as when a
//! session connects; a host key is checked exactly as then, and a changed one fails the part.
//! No password typed here is remembered, and no connection of the core's sessions is used.

use std::sync::{Arc, Mutex};

use spelaion_transport::{Interaction, KnownHosts, RouteSpec, RouteStage, Target, TransportError};
use spelaionssh_config::{
    NetworkOptions, ResolvedConnection, ResolvedEndpoint, ResolvedProfileProgram, ResolvedRoute,
};

use crate::actor::failure_kind;
use crate::before_connect::ProfilePrograms;
use crate::route::{self, Plan, RouteSecrets};
use crate::session::FailureKind;

/// One part of a route, in the order the test reaches them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckPart {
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
    /// The last of what the profile's program wrote, when it stopped the test: its own words, for
    /// the person who tests and to be kept nowhere.
    pub said: Option<String>,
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

/// What a test connects to: what the transport is asked for, and the parts it reports.
pub(crate) struct Subject {
    /// What runs first; not among `parts`.
    program: Option<ResolvedProfileProgram>,
    parts: Vec<CheckPart>,
    kind: SubjectKind,
}

enum SubjectKind {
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

/// A server's test, with its route's secrets read.
pub(crate) fn of_connection(connection: &ResolvedConnection, secrets: RouteSecrets) -> Subject {
    let mut parts = route_parts(&connection.route);
    let (host, port) = match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => (server.host.clone(), server.port),
        ResolvedEndpoint::Telnet { host, port } => (host.clone(), *port),
    };
    parts.push(CheckPart::Server { host, port });
    let kind = match route::plan(connection, secrets) {
        Plan::Connection { route } => SubjectKind::Connection(route),
        Plan::Stream { route, target } => SubjectKind::Stream(route, target),
    };
    Subject {
        program: connection.route.before.clone(),
        parts,
        kind,
    }
}

/// A network profile's test: its program, its proxy and its hops, the last hop logged in to. A
/// profile of a proxy alone checks the proxy, and one of a program alone, the program.
pub(crate) fn of_profile(
    route: &ResolvedRoute,
    network: NetworkOptions,
    secrets: RouteSecrets,
) -> Subject {
    let parts = route_parts(route);
    let mut passwords = secrets.hops.into_iter();
    let spec = RouteSpec {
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
    };
    Subject {
        program: route.before.clone(),
        parts,
        kind: SubjectKind::Connection(spec),
    }
}

/// Runs the test: each part is reached in order, and the first that fails is the last one. Dropping
/// the future stops it, the profile's program too.
pub(crate) async fn run(
    subject: Subject,
    known_hosts: &KnownHosts,
    programs: &ProfilePrograms,
    interaction: Arc<dyn Interaction>,
) -> ConnectionCheck {
    let Some(program) = &subject.program else {
        return ConnectionCheck {
            steps: reach(subject, known_hosts, interaction).await,
        };
    };
    let step = |outcome, said| CheckStep {
        part: CheckPart::Program {
            profile: program.profile.clone(),
            program: program.written.clone(),
        },
        outcome,
        said,
    };
    let (first, rest) = match programs.run(program).await {
        Ok(_) => (
            step(CheckOutcome::Reached, None),
            reach(subject, known_hosts, interaction).await,
        ),
        Err(stopped) => {
            let failed = CheckOutcome::Failed {
                message: crate::before_connect::failure_message(&stopped.kind),
                kind: stopped.kind.clone(),
            };
            let not_tried = |part| CheckStep {
                part,
                outcome: CheckOutcome::NotTried,
                said: None,
            };
            (
                step(failed, stopped.output_tail()),
                subject.parts.into_iter().map(not_tried).collect(),
            )
        }
    };
    ConnectionCheck {
        steps: std::iter::once(first).chain(rest).collect(),
    }
}

/// Reaches the parts of the route, in order.
async fn reach(
    subject: Subject,
    known_hosts: &KnownHosts,
    interaction: Arc<dyn Interaction>,
) -> Vec<CheckStep> {
    if subject.parts.is_empty() {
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
    let has_proxy = matches!(subject.parts.first(), Some(CheckPart::Proxy { .. }));
    let result = match &subject.kind {
        SubjectKind::Connection(spec) if spec.hops.is_empty() => {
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
        SubjectKind::Connection(spec) => {
            match spelaion_transport::connect(spec, known_hosts, interaction, observer).await {
                Ok(connection) => {
                    connection.close().await;
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
        SubjectKind::Stream(spec, target) => {
            spelaion_transport::open_stream(spec, known_hosts, target, interaction, observer)
                .await
                .map(drop)
        }
    };
    let last = subject.parts.len().saturating_sub(1);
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
    subject
        .parts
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
