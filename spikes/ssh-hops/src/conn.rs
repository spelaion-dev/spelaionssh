//! The route: every hop is an SSH connection of its own, carried by a `direct-tcpip` channel
//! of the hop before it. Throwaway code: host keys are accepted and only printed.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use russh::client::{self, Handle};
use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey};
use tokio::net::TcpStream;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum AuthKind {
    /// keys/id_ed25519, no passphrase
    Key,
    /// keys/id_rsa (rsa-sha2-512 or -256, whichever the server announces)
    Rsa,
    /// keys/id_ed25519_pass, passphrase "spelaion-test"
    Passphrase,
    /// The Windows OpenSSH agent's named pipe, holding keys/id_agent
    AgentOpenssh,
    /// Pageant, holding keys/id_agent
    AgentPageant,
    /// $SSH_AUTH_SOCK (Unix), holding keys/id_agent
    AgentEnv,
}

#[derive(Clone, Debug)]
pub struct RouteSpec {
    pub host: String,
    pub port: u16,
    /// Hops after the first, each as seen from the hop before it.
    pub via: Vec<(String, u16)>,
    pub user: String,
    pub auth: AuthKind,
    pub keys_dir: PathBuf,
    pub cipher: Option<String>,
    pub window: Option<u32>,
    pub max_packet: Option<u32>,
}

/// What a hop's handshake negotiated, filled by the handler.
#[derive(Default, Debug, Clone)]
pub struct Negotiated {
    pub host_key: String,
    pub kex: String,
    pub cipher: String,
}

pub struct Spike {
    seen: Arc<Mutex<Negotiated>>,
}

impl client::Handler for Spike {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // The experiment is not about host keys (ADR-007): any key is accepted, and recorded.
        self.seen.lock().unwrap().host_key = format!("{key:?}").chars().take(60).collect();
        Ok(true)
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &russh::Names,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let mut seen = self.seen.lock().unwrap();
        seen.kex = names.kex.as_ref().to_string();
        seen.cipher = names.cipher.as_ref().to_string();
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct HopTiming {
    pub name: String,
    /// TCP connect for the first hop; opening the `direct-tcpip` channel for the others.
    pub transport: Duration,
    /// Version exchange and key exchange.
    pub kex: Duration,
    pub auth: Duration,
    pub negotiated: Negotiated,
    pub auth_detail: String,
}

impl HopTiming {
    pub fn total(&self) -> Duration {
        self.transport + self.kex + self.auth
    }
}

pub struct Route {
    /// One handle per hop, the target last. Earlier hops must stay alive: they carry the rest.
    pub hops: Vec<Handle<Spike>>,
    pub timings: Vec<HopTiming>,
    /// Reading the key (and deriving its passphrase), once, before the first hop.
    pub key_load: Duration,
}

impl Route {
    pub fn target(&self) -> &Handle<Spike> {
        self.hops.last().expect("a route has at least one hop")
    }

    pub async fn close(self) {
        for hop in self.hops.iter().rev() {
            let _ = hop
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
        }
    }
}

fn config(spec: &RouteSpec) -> Result<Arc<client::Config>> {
    let mut config = client::Config {
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    };
    if let Some(window) = spec.window {
        config.window_size = window;
    }
    if let Some(max_packet) = spec.max_packet {
        config.maximum_packet_size = max_packet;
    }
    if let Some(cipher) = &spec.cipher {
        let name = russh::cipher::Name::try_from(cipher.as_str())
            .map_err(|_| anyhow!("unknown cipher {cipher}"))?;
        config.preferred.cipher = Cow::Owned(vec![name]);
    }
    Ok(Arc::new(config))
}

pub async fn connect(spec: &RouteSpec) -> Result<Route> {
    let config = config(spec)?;
    let mut hops: Vec<Handle<Spike>> = Vec::new();
    let mut timings = Vec::new();
    let (credential, key_load) = credential(spec)?;

    let mut targets = vec![(spec.host.clone(), spec.port)];
    targets.extend(spec.via.iter().cloned());

    for (host, port) in targets {
        let seen = Arc::new(Mutex::new(Negotiated::default()));
        let handler = Spike { seen: seen.clone() };

        let started = Instant::now();
        let (mut handle, transport, kex) = match hops.last() {
            None => {
                let socket = TcpStream::connect((host.as_str(), port))
                    .await
                    .with_context(|| format!("TCP to {host}:{port}"))?;
                socket.set_nodelay(true)?;
                let transport = started.elapsed();
                let handle = client::connect_stream(config.clone(), socket, handler)
                    .await
                    .with_context(|| format!("SSH handshake with {host}:{port}"))?;
                (handle, transport, started.elapsed() - transport)
            }
            Some(previous) => {
                let channel = previous
                    .channel_open_direct_tcpip(host.clone(), u32::from(port), "127.0.0.1", 0)
                    .await
                    .with_context(|| format!("direct-tcpip to {host}:{port}"))?;
                let transport = started.elapsed();
                let handle = client::connect_stream(config.clone(), channel.into_stream(), handler)
                    .await
                    .with_context(|| format!("SSH handshake with {host}:{port} through a hop"))?;
                (handle, transport, started.elapsed() - transport)
            }
        };

        let before_auth = Instant::now();
        let auth_detail = authenticate(&mut handle, spec, &credential)
            .await
            .with_context(|| format!("authenticating at {host}:{port}"))?;
        let auth = before_auth.elapsed();

        timings.push(HopTiming {
            name: format!("{host}:{port}"),
            transport,
            kex,
            auth,
            negotiated: seen.lock().unwrap().clone(),
            auth_detail,
        });
        hops.push(handle);
    }
    Ok(Route { hops, timings, key_load })
}

/// A key read once for the whole route (every hop takes the same one here), or "ask an agent".
enum Credential {
    Key(Arc<russh::keys::PrivateKey>, &'static str),
    Agent(PublicKey),
}

/// Reads the key before the first hop. Returns how long that took: for a key with a
/// passphrase it is the key-derivation function, paid once per route and not per hop.
fn credential(spec: &RouteSpec) -> Result<(Credential, Duration)> {
    let started = Instant::now();
    let credential = match spec.auth {
        AuthKind::Key => {
            let key = russh::keys::load_secret_key(spec.keys_dir.join("id_ed25519"), None)?;
            Credential::Key(Arc::new(key), "id_ed25519")
        }
        AuthKind::Rsa => {
            let key = russh::keys::load_secret_key(spec.keys_dir.join("id_rsa"), None)?;
            Credential::Key(Arc::new(key), "id_rsa")
        }
        AuthKind::Passphrase => {
            let path = spec.keys_dir.join("id_ed25519_pass");
            // Without the passphrase the key must refuse to load: that is the prompt's cue.
            match russh::keys::load_secret_key(&path, None) {
                Err(russh::keys::Error::KeyIsEncrypted) => {}
                Err(other) => bail!("expected KeyIsEncrypted without a passphrase, got {other:?}"),
                Ok(_) => bail!("the passphrase key loaded without its passphrase"),
            }
            let key = russh::keys::load_secret_key(&path, Some("spelaion-test"))?;
            Credential::Key(Arc::new(key), "id_ed25519_pass (KeyIsEncrypted, then its passphrase)")
        }
        AuthKind::AgentOpenssh | AuthKind::AgentPageant | AuthKind::AgentEnv => {
            Credential::Agent(agent_key(&spec.keys_dir)?)
        }
    };
    Ok((credential, started.elapsed()))
}

/// A wrong passphrase must be told apart from a broken key, to ask again.
pub fn wrong_passphrase_is_refused(keys_dir: &Path) -> String {
    match russh::keys::load_secret_key(keys_dir.join("id_ed25519_pass"), Some("wrong")) {
        Ok(_) => "LOADED (wrong!)".to_string(),
        Err(error) => format!("{error:?}"),
    }
}

async fn authenticate(
    handle: &mut Handle<Spike>,
    spec: &RouteSpec,
    credential: &Credential,
) -> Result<String> {
    let user = spec.user.as_str();
    match credential {
        Credential::Key(key, label) => with_key(handle, user, key.clone(), label).await,
        Credential::Agent(only) => with_agent(handle, user, spec.auth, only).await,
    }
}

async fn with_key(
    handle: &mut Handle<Spike>,
    user: &str,
    key: Arc<russh::keys::PrivateKey>,
    label: &str,
) -> Result<String> {
    let hash = rsa_hash(handle, key.algorithm().is_rsa()).await?;
    let result = handle
        .authenticate_publickey(user, PrivateKeyWithHashAlg::new(key, hash))
        .await?;
    if !result.success() {
        bail!("the server refused {label}");
    }
    Ok(match hash {
        Some(hash) => format!("{label}, rsa-sha2 with {hash:?}"),
        None => label.to_string(),
    })
}

/// RSA keys sign with the best hash the server announced (RFC 8308); other keys need none.
async fn rsa_hash(handle: &Handle<Spike>, is_rsa: bool) -> Result<Option<HashAlg>> {
    if !is_rsa {
        return Ok(None);
    }
    Ok(handle.best_supported_rsa_hash().await?.flatten())
}

/// The only key the spike ever asks an agent to sign with: the test key, never the user's own.
pub fn agent_key(keys_dir: &Path) -> Result<PublicKey> {
    Ok(russh::keys::load_public_key(keys_dir.join("id_agent.pub"))?)
}

#[cfg(windows)]
pub const OPENSSH_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";

async fn with_agent(
    handle: &mut Handle<Spike>,
    user: &str,
    kind: AuthKind,
    only: &PublicKey,
) -> Result<String> {
    match kind {
        #[cfg(windows)]
        AuthKind::AgentOpenssh => {
            let agent = AgentClient::connect_named_pipe(OPENSSH_PIPE)
                .await
                .context("the Windows OpenSSH agent's pipe")?;
            sign_with(handle, user, agent, only, "Windows OpenSSH agent").await
        }
        #[cfg(windows)]
        AuthKind::AgentPageant => {
            let agent = AgentClient::connect_pageant().await.context("Pageant")?;
            sign_with(handle, user, agent, only, "Pageant").await
        }
        #[cfg(unix)]
        AuthKind::AgentEnv => {
            let agent = AgentClient::connect_env().await.context("$SSH_AUTH_SOCK")?;
            sign_with(handle, user, agent, only, "agent at $SSH_AUTH_SOCK").await
        }
        other => bail!("{other:?} does not exist on this system"),
    }
}

async fn sign_with<S>(
    handle: &mut Handle<Spike>,
    user: &str,
    mut agent: AgentClient<S>,
    only: &PublicKey,
    label: &str,
) -> Result<String>
where
    S: AgentStream + Send + Unpin + 'static,
{
    let identities = agent.request_identities().await.context("listing the agent's keys")?;
    let count = identities.len();
    let held = identities
        .iter()
        .any(|identity| identity.public_key().key_data() == only.key_data());
    if !held {
        bail!("{label} holds {count} keys but not the test key (run `agent add` first)");
    }
    let hash = rsa_hash(handle, only.algorithm().is_rsa()).await?;
    let result = handle
        .authenticate_publickey_with(user, only.clone(), hash, &mut agent)
        .await
        .map_err(|e| anyhow!("signing with {label}: {e:?}"))?;
    if !result.success() {
        bail!("the server refused the signature made by {label}");
    }
    Ok(format!("{label} ({count} keys held, signed with the test key)"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum AgentAction {
    /// Prints how many keys the agent holds and whether the test key is one of them.
    Status,
    /// Loads keys/id_agent into the agent, through the agent protocol.
    Add,
    /// Removes the test key from the agent (and nothing else).
    Remove,
}

/// Manages the test key in an agent through the agent protocol itself, so no `.ppk`
/// conversion or `ssh-add` is needed. Never prints or touches the user's other keys.
pub async fn agent_admin(kind: AuthKind, action: AgentAction, keys_dir: &Path) -> Result<()> {
    match kind {
        #[cfg(windows)]
        AuthKind::AgentOpenssh => {
            let agent = AgentClient::connect_named_pipe(OPENSSH_PIPE).await?;
            admin(agent, action, keys_dir).await
        }
        #[cfg(windows)]
        AuthKind::AgentPageant => {
            let agent = AgentClient::connect_pageant().await?;
            admin(agent, action, keys_dir).await
        }
        #[cfg(unix)]
        AuthKind::AgentEnv => {
            let agent = AgentClient::connect_env().await?;
            admin(agent, action, keys_dir).await
        }
        other => bail!("{other:?} is not an agent on this system"),
    }
}

async fn admin<S>(mut agent: AgentClient<S>, action: AgentAction, keys_dir: &Path) -> Result<()>
where
    S: AgentStream + Send + Unpin + 'static,
{
    let public = agent_key(keys_dir)?;
    match action {
        AgentAction::Status => {}
        AgentAction::Add => {
            let key = russh::keys::load_secret_key(keys_dir.join("id_agent"), None)?;
            agent.add_identity(&key, &[]).await.context("add_identity")?;
        }
        AgentAction::Remove => {
            agent.remove_identity(&public).await.context("remove_identity")?;
        }
    }
    let identities = agent.request_identities().await?;
    let held = identities
        .iter()
        .any(|identity| identity.public_key().key_data() == public.key_data());
    println!("agent: {} keys held, test key present: {held}", identities.len());
    Ok(())
}
