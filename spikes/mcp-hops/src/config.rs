//! The spike's stand-in for the product's configuration: a TOML file of connections.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    /// PuTTY's Pageant.
    Pageant,
    /// The Windows OpenSSH agent's named pipe.
    Openssh,
}

impl AgentKind {
    pub fn label(self) -> &'static str {
        match self {
            AgentKind::Pageant => "Pageant",
            AgentKind::Openssh => "the Windows OpenSSH agent",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Hop {
    pub host: String,
    pub port: u16,
}

impl std::fmt::Display for Hop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.host, self.port)
    }
}

#[derive(Clone, Debug)]
pub struct Connection {
    pub name: String,
    pub user: String,
    pub agent: AgentKind,
    /// The public half of the only key the agent is asked to sign with.
    pub identity: PathBuf,
    /// The first is reached over TCP; each other one through a `direct-tcpip` channel of the
    /// one before it, by the name that hop resolves.
    pub hops: Vec<Hop>,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub known_hosts: PathBuf,
    pub connections: Vec<Connection>,
}

impl Config {
    pub fn connection(&self, name: &str) -> Option<&Connection> {
        self.connections.iter().find(|c| c.name == name)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    known_hosts: PathBuf,
    #[serde(default, rename = "connection")]
    connections: Vec<RawConnection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConnection {
    name: String,
    user: String,
    agent: AgentKind,
    identity: PathBuf,
    hops: Vec<String>,
}

pub fn load(path: &Path) -> Result<Config> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let raw: RawConfig =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let base = path.parent().unwrap_or(Path::new("."));
    let mut connections = Vec::new();
    for c in raw.connections {
        if c.hops.is_empty() {
            bail!("connection {:?} has no hops", c.name);
        }
        let hops = c
            .hops
            .iter()
            .map(|h| parse_hop(h).with_context(|| format!("connection {:?}, hop {h:?}", c.name)))
            .collect::<Result<Vec<_>>>()?;
        connections.push(Connection {
            name: c.name,
            user: c.user,
            agent: c.agent,
            identity: base.join(c.identity),
            hops,
        });
    }
    Ok(Config {
        known_hosts: base.join(raw.known_hosts),
        connections,
    })
}

fn parse_hop(text: &str) -> Result<Hop> {
    let Some((host, port)) = text.rsplit_once(':') else {
        bail!("expected host:port");
    };
    Ok(Hop {
        host: host.to_string(),
        port: port.parse().context("port")?,
    })
}
