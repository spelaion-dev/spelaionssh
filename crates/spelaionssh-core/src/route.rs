//! A resolved connection's route, as the transport takes it.
//!
//! The configuration and the transport do not know each other: each has its own types for a
//! hop and a proxy, and this is the one place where one becomes the other. The matches are
//! exhaustive on purpose: a method or a kind added on one side does not compile here until
//! the other side has it.
//!
//! Secrets cross here as values: the configuration gives a reference, the core reads it, and
//! only then is there a [`Secret`] to put in a [`HopSpec`].

use std::time::Duration;

use spelaion_transport::{
    AuthMethod, ConnectOptions, HopSpec, Knock, KnockProtocol, KnockSequence, KnownHosts,
    ProxyKind, ProxySpec, RouteSpec, Secret, Target, TeamFile,
};
use spelaionssh_config::{
    NetworkOptions, PortKnock, ResolvedConnection, ResolvedEndpoint, ResolvedHop, ResolvedProxy,
};

pub fn auth_method(method: spelaionssh_config::AuthMethod) -> AuthMethod {
    match method {
        spelaionssh_config::AuthMethod::Agent => AuthMethod::Agent,
        spelaionssh_config::AuthMethod::Key => AuthMethod::Key,
        spelaionssh_config::AuthMethod::Password => AuthMethod::Password,
        spelaionssh_config::AuthMethod::KeyboardInteractive => AuthMethod::KeyboardInteractive,
    }
}

pub fn proxy_kind(kind: spelaionssh_config::ProxyKind) -> ProxyKind {
    match kind {
        spelaionssh_config::ProxyKind::Socks5 => ProxyKind::Socks5,
        spelaionssh_config::ProxyKind::Socks4 => ProxyKind::Socks4,
        spelaionssh_config::ProxyKind::Http => ProxyKind::Http,
    }
}

/// A hop for the transport. `password` is the value of the hop's secret reference, already
/// read; `None` when it has none or when it is to be asked while connecting.
pub fn hop_spec(hop: &ResolvedHop, password: Option<Secret>) -> HopSpec {
    HopSpec {
        host: hop.host.clone(),
        port: hop.port,
        user: hop.user.clone(),
        auth: hop.auth.iter().copied().map(auth_method).collect(),
        identity_file: hop.identity_file.clone(),
        password,
        command: hop.command.clone(),
        certificate: hop.certificate.clone(),
    }
}

pub fn proxy_spec(proxy: &ResolvedProxy, password: Option<Secret>) -> ProxySpec {
    ProxySpec {
        kind: proxy_kind(proxy.kind),
        host: proxy.host.clone(),
        port: proxy.port,
        user: proxy.user.clone(),
        password,
    }
}

pub fn knock_protocol(protocol: spelaionssh_config::KnockProtocol) -> KnockProtocol {
    match protocol {
        spelaionssh_config::KnockProtocol::Tcp => KnockProtocol::Tcp,
        spelaionssh_config::KnockProtocol::Udp => KnockProtocol::Udp,
    }
}

/// The configuration counts the pause in milliseconds; the transport takes a duration.
pub fn knock_sequence(knock: &PortKnock) -> KnockSequence {
    KnockSequence {
        knocks: knock
            .knocks
            .iter()
            .map(|step| Knock {
                port: step.port,
                protocol: knock_protocol(step.protocol),
            })
            .collect(),
        pause: Duration::from_millis(knock.pause_ms.into()),
    }
}

/// The configuration counts in seconds; the transport takes durations.
pub fn connect_options(network: NetworkOptions) -> ConnectOptions {
    ConnectOptions {
        keepalive_interval: network
            .keepalive_interval
            .map(|seconds| Duration::from_secs(seconds.into())),
        keepalive_count: network.keepalive_count,
        connect_timeout: Duration::from_secs(network.connect_timeout.into()),
    }
}

/// The secrets of a connection's route, read by the core from the configuration's
/// references, in the route's own order.
#[derive(Debug, Clone, Default)]
pub struct RouteSecrets {
    pub proxy: Option<Secret>,
    /// One per jump server of the route, in order.
    pub hops: Vec<Option<Secret>>,
    /// The SSH server's own; unused for Telnet.
    pub server: Option<Secret>,
}

/// What to ask the transport for, to open a connection.
#[derive(Debug, Clone)]
pub enum Plan {
    /// The SSH connection to the route's last hop, which is the server.
    Connection { route: RouteSpec },
    /// A byte stream to `target` through the route.
    Stream { route: RouteSpec, target: Target },
}

/// The plan for a resolved connection. For SSH the server is the route's last hop; for
/// Telnet the route holds only the jump servers and the server is the stream's target.
///
/// The `known_hosts` a connection's keys are checked against (ADR-014): the team folders'
/// files as the connection resolved them (trusted, and only as trusted), first, then the
/// core's own.
pub fn known_hosts_for(base: &KnownHosts, connection: &ResolvedConnection) -> KnownHosts {
    let teams = connection.team_known_hosts.iter().map(|team| TeamFile {
        file: team.file.clone(),
        text: team.text.clone(),
    });
    KnownHosts {
        team_files: teams.chain(base.team_files.iter().cloned()).collect(),
        ..base.clone()
    }
}

/// A missing entry in `secrets.hops` is a hop with no password read.
pub fn plan(connection: &ResolvedConnection, secrets: RouteSecrets) -> Plan {
    let mut passwords = secrets.hops.into_iter();
    let mut hops: Vec<HopSpec> = connection
        .route
        .hops
        .iter()
        .map(|hop| hop_spec(hop, passwords.next().flatten()))
        .collect();
    let proxy = connection
        .route
        .proxy
        .as_ref()
        .map(|proxy| proxy_spec(proxy, secrets.proxy));
    let options = connect_options(connection.network);
    // Knocked by the transport at the route's first hop. A Telnet server with no jump server
    // is reached by a plain stream, which knocks it itself when it arrives (`open_stream`).
    let knock = connection.knock.as_ref().map(knock_sequence);

    match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => {
            hops.push(hop_spec(server, secrets.server));
            Plan::Connection {
                route: RouteSpec {
                    proxy,
                    hops,
                    options,
                    knock,
                    // The server's switch, for the server alone (ADR-019).
                    legacy_algorithms: connection.legacy_algorithms,
                },
            }
        }
        ResolvedEndpoint::Telnet { host, port } => Plan::Stream {
            route: RouteSpec {
                proxy,
                hops,
                options,
                knock,
                // The last hop is a jump server here, never the Telnet device.
                legacy_algorithms: false,
            },
            target: Target {
                host: host.clone(),
                port: *port,
            },
        },
    }
}

/// Whether something of the person's runs before a connection to `connection` opens: the server's
/// own tool (ADR-018) or the program of its network profile (ADR-046). What gives a password may
/// need it (a vault behind the VPN), so its route's passwords are read after it (ADR-047).
pub(crate) fn runs_first(connection: &ResolvedConnection) -> bool {
    connection.before_connect.is_some() || connection.route.before.is_some()
}

/// `route`, an SSH server's as [`plan`] makes it with no secrets, with those of `secrets`.
pub(crate) fn with_secrets(mut route: RouteSpec, secrets: RouteSecrets) -> RouteSpec {
    if let Some(proxy) = &mut route.proxy {
        proxy.password = secrets.proxy;
    }
    if let Some((server, hops)) = route.hops.split_last_mut() {
        server.password = secrets.server;
        for (hop, password) in hops.iter_mut().zip(secrets.hops) {
            hop.password = password;
        }
    }
    route
}

/// The jump servers of `connection`'s route, and the server's address as they reach it: what a
/// stream to one of its ports goes through, for which the server itself needs no SSH (ADR-018).
/// `None` when an SSH server's route has not even the server.
pub(crate) fn tunnel(
    connection: &ResolvedConnection,
    secrets: RouteSecrets,
) -> Option<(RouteSpec, String)> {
    match plan(connection, secrets) {
        Plan::Connection { mut route } => {
            let server = route.hops.pop()?;
            // The server's own switch is not for its jump servers (ADR-019).
            route.legacy_algorithms = false;
            Some((route, server.host))
        }
        Plan::Stream { route, target } => Some((route, target.host)),
    }
}

#[cfg(test)]
mod tests {
    use spelaionssh_config::{
        AgentAccess, ConnectionId, ConnectionKey, ResolvedRoute, SecretRef, SessionOptions,
        TerminalOptions,
    };

    use super::*;

    fn hop(host: &str) -> ResolvedHop {
        ResolvedHop {
            host: host.into(),
            port: 22,
            user: "ops".into(),
            auth: vec![
                spelaionssh_config::AuthMethod::Agent,
                spelaionssh_config::AuthMethod::Password,
            ],
            identity_file: None,
            password: Some(SecretRef::Keychain {
                entry: format!("ssh~/{host}/password"),
            }),
            command: None,
            certificate: None,
        }
    }

    fn connection(endpoint: ResolvedEndpoint) -> ResolvedConnection {
        ResolvedConnection {
            key: ConnectionKey::personal(ConnectionId::new("prod/web-1")),
            name: "web-1".into(),
            endpoint,
            route: ResolvedRoute {
                before: None,
                proxy: Some(ResolvedProxy {
                    kind: spelaionssh_config::ProxyKind::Socks5,
                    host: "proxy.corp".into(),
                    port: 1080,
                    user: Some("ops".into()),
                    password: Some(SecretRef::Prompt),
                }),
                hops: vec![hop("bastion1"), hop("bastion2")],
            },
            environment: None,
            knock: None,
            forwards: Vec::new(),
            legacy_algorithms: false,
            terminal: TerminalOptions::default(),
            session: SessionOptions::default(),
            files: spelaionssh_config::FileOptions::default(),
            tools: Vec::new(),
            before_connect: None,
            network: NetworkOptions {
                keepalive_interval: None,
                keepalive_count: 5,
                connect_timeout: 20,
            },
            agent_access: AgentAccess::default(),
            team_known_hosts: Vec::new(),
            log: None,
            container: None,
        }
    }

    /// Read after what runs first, each password goes where [`plan`] puts it.
    #[test]
    fn passwords_read_later_go_to_their_own_hop() {
        let mut connection = connection(ResolvedEndpoint::Ssh { server: hop("web") });
        for hops in [2, 0] {
            connection.route.hops.truncate(hops);
            let Plan::Connection { route: at_once } = plan(&connection, secrets()) else {
                panic!("an SSH server");
            };
            let Plan::Connection { route } = plan(&connection, RouteSecrets::default()) else {
                panic!("an SSH server");
            };
            let later = with_secrets(route, secrets());
            let passwords = |route: &RouteSpec| {
                let of = |secret: &Option<Secret>| {
                    secret.as_ref().map(|secret| secret.expose().to_owned())
                };
                let proxy = route.proxy.as_ref().map(|proxy| of(&proxy.password));
                let hops: Vec<_> = route.hops.iter().map(|hop| of(&hop.password)).collect();
                (proxy, hops)
            };
            assert_eq!(passwords(&later), passwords(&at_once));
            let server = passwords(&later).1.pop().unwrap();
            assert_eq!(server.as_deref(), Some("server-secret"));
        }
    }

    fn secrets() -> RouteSecrets {
        RouteSecrets {
            proxy: Some(Secret::new("proxy-secret")),
            hops: vec![Some(Secret::new("first")), None],
            server: Some(Secret::new("server-secret")),
        }
    }

    #[test]
    fn an_ssh_server_is_the_last_hop_of_its_route() {
        let plan = plan(
            &connection(ResolvedEndpoint::Ssh {
                server: hop("web-1"),
            }),
            secrets(),
        );
        let Plan::Connection { route } = plan else {
            panic!("an SSH connection asks for a connection");
        };
        let hosts: Vec<&str> = route.hops.iter().map(|hop| hop.host.as_str()).collect();
        assert_eq!(hosts, ["bastion1", "bastion2", "web-1"]);
        assert_eq!(
            route.hops[0].auth,
            [AuthMethod::Agent, AuthMethod::Password]
        );
        // Each secret goes to its own hop, and to no other.
        let passwords: Vec<Option<&str>> = route
            .hops
            .iter()
            .map(|hop| hop.password.as_ref().map(Secret::expose))
            .collect();
        assert_eq!(passwords, [Some("first"), None, Some("server-secret")]);
        let proxy = route.proxy.expect("the route has a proxy");
        assert_eq!(proxy.kind, ProxyKind::Socks5);
        assert_eq!(
            proxy.password.as_ref().map(Secret::expose),
            Some("proxy-secret")
        );
    }

    #[test]
    fn a_telnet_server_is_the_target_of_a_stream_through_the_jump_servers() {
        let plan = plan(
            &connection(ResolvedEndpoint::Telnet {
                host: "switch-7".into(),
                port: 23,
            }),
            secrets(),
        );
        let Plan::Stream { route, target } = plan else {
            panic!("a Telnet connection asks for a stream");
        };
        let hosts: Vec<&str> = route.hops.iter().map(|hop| hop.host.as_str()).collect();
        assert_eq!(hosts, ["bastion1", "bastion2"]);
        assert_eq!(
            target,
            Target {
                host: "switch-7".into(),
                port: 23
            }
        );
    }

    #[test]
    fn fewer_secrets_than_hops_leaves_the_rest_without_one() {
        let plan = plan(
            &connection(ResolvedEndpoint::Ssh {
                server: hop("web-1"),
            }),
            RouteSecrets::default(),
        );
        let Plan::Connection { route } = plan else {
            panic!("an SSH connection asks for a connection");
        };
        assert!(route.hops.iter().all(|hop| hop.password.is_none()));
        assert!(
            route
                .proxy
                .expect("the route has a proxy")
                .password
                .is_none()
        );
    }

    #[test]
    fn the_connection_s_own_network_options_reach_the_transport() {
        let plan = plan(
            &connection(ResolvedEndpoint::Ssh {
                server: hop("web-1"),
            }),
            RouteSecrets::default(),
        );
        let Plan::Connection { route } = plan else {
            panic!("an SSH connection asks for a connection");
        };
        assert_eq!(
            route.options,
            ConnectOptions {
                keepalive_interval: None,
                keepalive_count: 5,
                connect_timeout: Duration::from_secs(20),
            }
        );
        // The defaults are the same on both sides.
        assert_eq!(
            connect_options(NetworkOptions::default()),
            ConnectOptions::default()
        );
        assert_eq!(route.knock, None);
    }

    #[test]
    fn the_knock_sequence_reaches_the_transport_in_order() {
        let mut connection = connection(ResolvedEndpoint::Telnet {
            host: "10.0.0.1".into(),
            port: 23,
        });
        connection.knock = Some(PortKnock {
            knocks: vec![
                spelaionssh_config::Knock {
                    port: 7000,
                    protocol: spelaionssh_config::KnockProtocol::Tcp,
                },
                spelaionssh_config::Knock {
                    port: 8000,
                    protocol: spelaionssh_config::KnockProtocol::Udp,
                },
            ],
            pause_ms: 350,
        });
        let Plan::Stream { route, .. } = plan(&connection, RouteSecrets::default()) else {
            panic!("a Telnet server is a stream");
        };
        assert_eq!(
            route.knock,
            Some(KnockSequence {
                knocks: vec![
                    Knock {
                        port: 7000,
                        protocol: KnockProtocol::Tcp
                    },
                    Knock {
                        port: 8000,
                        protocol: KnockProtocol::Udp
                    },
                ],
                pause: Duration::from_millis(350),
            })
        );
        // The same default pause on both sides.
        assert_eq!(
            Duration::from_millis(PortKnock::DEFAULT_PAUSE_MS.into()),
            KnockSequence::DEFAULT_PAUSE
        );
    }
}
