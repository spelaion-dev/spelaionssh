//! Quick connect (CONN-5, SSH-38): `user@host:port`, `ssh://user@host:port` or
//! `telnet://host:port` opens a session without saving a connection. What is typed is read
//! here, never by the page, and becomes a connection with every default: no network profile,
//! no environment type, no password reference (the server asks, and the person answers).

use crate::{
    AgentAccess, AuthMethod, Config, ConnectionId, ConnectionKey, Protocol, ResolvedConnection,
    ResolvedEndpoint, ResolvedHop, ResolvedRoute, SessionOptions, TerminalOptions,
};

/// A server's protocol: what a quick connection or a server speaks, never a local shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteProtocol {
    Ssh,
    Telnet,
}

impl From<RemoteProtocol> for Protocol {
    fn from(protocol: RemoteProtocol) -> Self {
        match protocol {
            RemoteProtocol::Ssh => Protocol::Ssh,
            RemoteProtocol::Telnet => Protocol::Telnet,
        }
    }
}

/// What a quick connection reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickTarget {
    pub protocol: RemoteProtocol,
    /// Required for SSH; Telnet has none (the device asks).
    pub user: Option<String>,
    pub host: String,
    /// The protocol's own when absent.
    pub port: Option<u16>,
    /// The legacy key exchanges and ciphers are offered too, after the modern ones (ADR-019),
    /// for this session alone: never from what was typed, only when the person ticks it. SSH
    /// only.
    pub legacy_algorithms: bool,
}

/// Why what was typed is not a quick connection.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QuickError {
    #[error("write a server: user@host, user@host:port, ssh://user@host or telnet://host")]
    Empty,
    #[error("`{0}://` is not a protocol here: use ssh:// or telnet://")]
    Scheme(String),
    #[error("an SSH server needs a user: write user@{0}")]
    NoUser(String),
    #[error("a Telnet connection has no user here: the device asks for it")]
    TelnetUser,
    #[error("there is no host after the user")]
    NoHost,
    #[error("`{0}` is not a port: a whole number from 1 to 65535")]
    Port(String),
    #[error("a host cannot have spaces, `/`, `@` or control characters")]
    Host,
}

impl QuickTarget {
    /// Reads `user@host[:port]` (SSH), `ssh://user@host[:port]` or `telnet://host[:port]`. An
    /// IPv6 address goes in brackets: `user@[2001:db8::1]:22`.
    pub fn parse(text: &str) -> Result<QuickTarget, QuickError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(QuickError::Empty);
        }
        let (protocol, rest) = match text.split_once("://") {
            Some((scheme, rest)) => match scheme.to_ascii_lowercase().as_str() {
                "ssh" => (RemoteProtocol::Ssh, rest),
                "telnet" => (RemoteProtocol::Telnet, rest),
                _ => return Err(QuickError::Scheme(scheme.to_owned())),
            },
            None => (RemoteProtocol::Ssh, text),
        };
        // A trailing `/` of a URL says nothing more.
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (user, address) = match rest.rsplit_once('@') {
            Some((user, address)) => (Some(user), address),
            None => (None, rest),
        };
        let (host, port) = split_port(address)?;
        if host.is_empty() {
            return Err(QuickError::NoHost);
        }
        if host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '@'))
        {
            return Err(QuickError::Host);
        }
        let user = user.map(str::trim).filter(|user| !user.is_empty());
        if let Some(user) = user
            && user.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(QuickError::Host);
        }
        match (protocol, user) {
            (RemoteProtocol::Ssh, None) => Err(QuickError::NoUser(host.to_owned())),
            (RemoteProtocol::Telnet, Some(_)) => Err(QuickError::TelnetUser),
            (protocol, user) => Ok(QuickTarget {
                protocol,
                user: user.map(str::to_owned),
                host: host.to_owned(),
                port,
                legacy_algorithms: false,
            }),
        }
    }

    /// The port it connects to.
    pub fn port_or_default(&self) -> u16 {
        self.port.unwrap_or(match self.protocol {
            RemoteProtocol::Ssh => 22,
            RemoteProtocol::Telnet => 23,
        })
    }

    /// As it would be typed again: what names the session and reopens it.
    pub fn text(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let port = self.port.map(|port| format!(":{port}")).unwrap_or_default();
        match (&self.protocol, &self.user) {
            (RemoteProtocol::Ssh, Some(user)) => format!("{user}@{host}{port}"),
            (RemoteProtocol::Ssh, None) => format!("ssh://{host}{port}"),
            (RemoteProtocol::Telnet, _) => format!("telnet://{host}{port}"),
        }
    }

    /// A key no saved connection can have (`:` is not allowed in an id), one per target, so two
    /// quick connections to different servers never share a connection, and one to the same
    /// server as another quick one does, as saved servers do.
    pub fn key(&self) -> ConnectionKey {
        // One with legacy algorithms never shares a connection with one without.
        let legacy = if self.legacy_algorithms {
            "legacy:"
        } else {
            ""
        };
        ConnectionKey::personal(ConnectionId::new(format!(
            "{QUICK_PREFIX}{legacy}{}",
            self.text()
        )))
    }
}

/// What every quick connection's key starts with: no saved connection's id can, since `:` is
/// not allowed in one.
const QUICK_PREFIX: &str = "quick:";

impl ConnectionKey {
    /// Whether this is a quick connection's key ([`QuickTarget::key`]), not a saved entry's.
    pub fn is_quick(&self) -> bool {
        self.folder.is_none() && self.id.as_str().starts_with(QUICK_PREFIX)
    }
}

/// `host[:port]` or `[v6]:port`.
fn split_port(address: &str) -> Result<(&str, Option<u16>), QuickError> {
    let port = |text: &str| match text.parse::<u16>() {
        Ok(port) if port > 0 => Ok(Some(port)),
        _ => Err(QuickError::Port(text.to_owned())),
    };
    if let Some(inner) = address.strip_prefix('[') {
        let Some((host, after)) = inner.split_once(']') else {
            return Err(QuickError::Host);
        };
        return match after.strip_prefix(':') {
            Some(text) => Ok((host, port(text)?)),
            None if after.is_empty() => Ok((host, None)),
            None => Err(QuickError::Host),
        };
    }
    match address.rsplit_once(':') {
        // More than one `:` is an IPv6 address written without brackets: no port.
        Some((host, _)) if host.contains(':') => Ok((address, None)),
        Some((host, text)) => Ok((host, port(text)?)),
        None => Ok((address, None)),
    }
}

impl Config {
    /// The connection a quick target opens: SSH logs in with the agent, then asks for a
    /// password or answers the server's questions; Telnet is a plain stream. No network
    /// profile, no environment type, no secret reference. Host keys are checked as for a
    /// personal server, against every trusted open folder's `known_hosts` too.
    pub fn resolve_quick(&self, target: &QuickTarget) -> ResolvedConnection {
        let port = target.port_or_default();
        let endpoint = match target.protocol {
            RemoteProtocol::Ssh => ResolvedEndpoint::Ssh {
                server: ResolvedHop {
                    host: target.host.clone(),
                    port,
                    user: target.user.clone().unwrap_or_default(),
                    auth: vec![
                        AuthMethod::Agent,
                        AuthMethod::Password,
                        AuthMethod::KeyboardInteractive,
                    ],
                    identity_file: None,
                    certificate: None,
                    password: None,
                    command: None,
                },
            },
            RemoteProtocol::Telnet => ResolvedEndpoint::Telnet {
                host: target.host.clone(),
                port,
            },
        };
        ResolvedConnection {
            key: target.key(),
            name: target.text(),
            endpoint,
            route: ResolvedRoute::default(),
            environment: None,
            terminal: TerminalOptions {
                term_type: self
                    .default_terminal_type()
                    .map_or_else(|| TerminalOptions::default().term_type, str::to_owned),
                ..TerminalOptions::default()
            },
            session: SessionOptions::default(),
            files: crate::FileOptions::default(),
            tools: Vec::new(),
            before_connect: None,
            network: self.network_defaults(),
            knock: None,
            forwards: Vec::new(),
            // The person's switch, for the server alone: a Telnet device has no algorithms.
            legacy_algorithms: target.protocol == RemoteProtocol::Ssh && target.legacy_algorithms,
            agent_access: AgentAccess::default(),
            team_known_hosts: self.every_trusted_known_hosts(),
            // No file to say otherwise: the settings decide.
            log: self.session_log_for(None),
            container: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ssh(user: &str, host: &str, port: Option<u16>) -> QuickTarget {
        QuickTarget {
            protocol: RemoteProtocol::Ssh,
            user: Some(user.into()),
            host: host.into(),
            port,
            legacy_algorithms: false,
        }
    }

    #[test]
    fn a_quick_key_is_told_from_every_saved_one() {
        let mut legacy = ssh("ana", "web-1", None);
        legacy.legacy_algorithms = true;
        assert!(ssh("ana", "web-1", None).key().is_quick());
        assert!(legacy.key().is_quick());
        // A saved id cannot hold `:`, so none looks like one.
        assert!(crate::folder::invalid_id_reason("quick:ana@web-1").is_some());
        assert!(!ConnectionKey::personal(ConnectionId::new("quick")).is_quick());
        assert!(!ConnectionKey::personal(ConnectionId::new("web/quick")).is_quick());
        let folder = ConnectionKey::in_folder(
            crate::FolderRoot::new("/team"),
            ConnectionId::new("quick:ana@web-1"),
        );
        assert!(!folder.is_quick(), "a team folder's entry is never quick");
    }

    #[test]
    fn every_form_reads_and_writes_back_the_same() {
        let cases = [
            ("ana@web-1", ssh("ana", "web-1", None), "ana@web-1"),
            (
                "ana@web-1:2222",
                ssh("ana", "web-1", Some(2222)),
                "ana@web-1:2222",
            ),
            (
                "  ssh://ana@10.0.0.5:22/ ",
                ssh("ana", "10.0.0.5", Some(22)),
                "ana@10.0.0.5:22",
            ),
            ("SSH://ana@db", ssh("ana", "db", None), "ana@db"),
            (
                "ana@[2001:db8::1]:2200",
                ssh("ana", "2001:db8::1", Some(2200)),
                "ana@[2001:db8::1]:2200",
            ),
            (
                "ana@2001:db8::1",
                ssh("ana", "2001:db8::1", None),
                "ana@[2001:db8::1]",
            ),
            ("me@corp@jump", ssh("me@corp", "jump", None), "me@corp@jump"),
        ];
        for (typed, target, text) in cases {
            assert_eq!(QuickTarget::parse(typed), Ok(target.clone()), "{typed}");
            assert_eq!(target.text(), text);
            assert_eq!(
                QuickTarget::parse(&target.text()),
                Ok(target),
                "{text} again"
            );
        }
        let telnet = QuickTarget::parse("telnet://switch-1:2323").unwrap();
        assert_eq!(telnet.protocol, RemoteProtocol::Telnet);
        assert_eq!(telnet.user, None);
        assert_eq!(telnet.port_or_default(), 2323);
        assert_eq!(telnet.text(), "telnet://switch-1:2323");
        assert_eq!(
            QuickTarget::parse("telnet://sw").unwrap().port_or_default(),
            23
        );
        assert_eq!(QuickTarget::parse("ana@sw").unwrap().port_or_default(), 22);
    }

    #[test]
    fn what_is_not_a_server_is_refused_saying_why() {
        assert_eq!(QuickTarget::parse("  "), Err(QuickError::Empty));
        assert_eq!(
            QuickTarget::parse("web-1"),
            Err(QuickError::NoUser("web-1".into()))
        );
        assert_eq!(
            QuickTarget::parse("ssh://web-1:22"),
            Err(QuickError::NoUser("web-1".into()))
        );
        assert_eq!(
            QuickTarget::parse("ftp://x"),
            Err(QuickError::Scheme("ftp".into()))
        );
        assert_eq!(
            QuickTarget::parse("telnet://ana@sw"),
            Err(QuickError::TelnetUser)
        );
        assert_eq!(QuickTarget::parse("ana@"), Err(QuickError::NoHost));
        assert_eq!(
            QuickTarget::parse("ana@web:0"),
            Err(QuickError::Port("0".into()))
        );
        assert_eq!(
            QuickTarget::parse("ana@web:99999"),
            Err(QuickError::Port("99999".into()))
        );
        assert_eq!(
            QuickTarget::parse("ana@web:x"),
            Err(QuickError::Port("x".into()))
        );
        assert_eq!(QuickTarget::parse("ana@we b"), Err(QuickError::Host));
        assert_eq!(QuickTarget::parse("ana@web/x"), Err(QuickError::Host));
        assert_eq!(QuickTarget::parse("ana@[::1"), Err(QuickError::Host));
    }

    #[test]
    fn a_quick_key_is_never_a_saved_servers_id() {
        let key = QuickTarget::parse("ana@web-1:2222").unwrap().key();
        assert!(crate::invalid_id_reason(key.id.as_str()).is_some());
        assert_ne!(key, QuickTarget::parse("bob@web-1:2222").unwrap().key());
    }

    #[test]
    fn a_quick_connection_has_every_default_and_no_secret_reference() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load(dir.path(), &[]);
        let ssh = config.resolve_quick(&QuickTarget::parse("ana@web-1:2222").unwrap());
        assert_eq!(ssh.name, "ana@web-1:2222");
        let ResolvedEndpoint::Ssh { server } = &ssh.endpoint else {
            panic!("SSH");
        };
        assert_eq!(
            (server.host.as_str(), server.port, server.user.as_str()),
            ("web-1", 2222, "ana")
        );
        assert_eq!(server.password, None);
        assert_eq!(server.identity_file, None);
        assert!(ssh.route.hops.is_empty() && ssh.route.proxy.is_none());
        assert!(ssh.environment.is_none());
        assert!(!ssh.agent_access.any());
        let telnet = config.resolve_quick(&QuickTarget::parse("telnet://sw").unwrap());
        assert_eq!(
            telnet.endpoint,
            ResolvedEndpoint::Telnet {
                host: "sw".into(),
                port: 23
            }
        );
    }
}

#[cfg(test)]
mod legacy_tests {
    use super::*;

    #[test]
    fn the_legacy_switch_is_the_persons_for_one_ssh_session_and_never_shares_a_connection() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load(dir.path(), &[]);
        let mut target = QuickTarget::parse("ana@old-switch").unwrap();
        assert!(!target.legacy_algorithms, "never from what was typed");
        assert!(!config.resolve_quick(&target).legacy_algorithms);
        let modern = target.key();
        target.legacy_algorithms = true;
        assert!(config.resolve_quick(&target).legacy_algorithms);
        assert_ne!(target.key(), modern, "never on the modern one's connection");
        let mut telnet = QuickTarget::parse("telnet://sw").unwrap();
        telnet.legacy_algorithms = true;
        assert!(
            !config.resolve_quick(&telnet).legacy_algorithms,
            "Telnet has no algorithms"
        );
    }
}
