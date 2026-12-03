//! Authentication with an SSH agent against testing/docker's target (its README has the
//! servers, the variables and the keys), with the agent the transport itself reaches: on Unix
//! the one of `$SSH_AUTH_SOCK`; on Windows the OpenSSH agent's named pipe or Pageant.
//!
//! Only with `SPELAION_TEST_SSH_AGENT` set, since the test puts keys into that agent through
//! the agent protocol (and takes out what it put in): any value on Unix (CI starts an
//! `ssh-agent` for it), `openssh` or `pageant` on Windows to say which agent gets the keys.
//! Without it the test says it was skipped, and skipped is not tested.

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use russh::keys::agent::client::{AgentClient, AgentStream};
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::{PrivateKey, PublicKey};
use spelaion_transport::{
    AuthMethod, Connection, HopSpec, KnownHosts, NonInteractive, RouteSpec, TransportError, connect,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(20);

/// Keys no server accepts, put into the agent before the right one: more of them than
/// OpenSSH's `MaxAuthTries` (6), so offering every key the agent holds would be cut off first.
const DECOYS: u8 = 7;

type Agent = AgentClient<Box<dyn AgentStream + Send + Unpin + 'static>>;

/// The agent the test was told to use, reached as the transport reaches it.
async fn agent(which: &str) -> Agent {
    #[cfg(unix)]
    {
        let _ = which;
        AgentClient::connect_env()
            .await
            .expect("an agent at $SSH_AUTH_SOCK")
            .dynamic()
    }
    #[cfg(windows)]
    {
        match which {
            "openssh" => AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent")
                .await
                .expect("the OpenSSH agent's pipe (is the ssh-agent service running?)")
                .dynamic(),
            "pageant" => AgentClient::connect_pageant()
                .await
                .expect("Pageant running")
                .dynamic(),
            other => panic!("SPELAION_TEST_SSH_AGENT must be openssh or pageant, not {other:?}"),
        }
    }
}

async fn holds(agent: &mut Agent, key: &PublicKey) -> bool {
    agent
        .request_identities()
        .await
        .expect("the agent lists its keys")
        .iter()
        .any(|identity| identity.public_key().key_data() == key.key_data())
}

struct Target {
    host: String,
    port: u16,
    keys: PathBuf,
    dir: PathBuf,
}

impl Target {
    fn new() -> Option<Self> {
        let addr = env::address(env::SSH_TARGET)?;
        let keys = env::keys()?;
        let (host, port) = addr.rsplit_once(':').expect("host:port");
        let port: u16 = port.parse().expect("port");
        let dir = std::env::temp_dir().join(format!("spelaion-agent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let host_key =
            std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub"))
                .expect("target's host key");
        let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
        std::fs::write(
            dir.join("known_hosts"),
            format!("[{host}]:{port} {}\n", typed.join(" ")),
        )
        .unwrap();
        Some(Self {
            host: host.to_string(),
            port,
            keys,
            dir,
        })
    }

    /// A route of one hop that logs in with the agent, offering only `identity` if given.
    fn route(&self, identity: Option<PathBuf>) -> RouteSpec {
        RouteSpec {
            hops: vec![HopSpec {
                host: self.host.clone(),
                port: self.port,
                user: env::SSH_USER.into(),
                auth: vec![AuthMethod::Agent],
                identity_file: identity,
                password: None,
                command: None,
                certificate: None,
            }],
            ..Default::default()
        }
    }

    async fn open(&self, route: &RouteSpec) -> Result<Connection, TransportError> {
        let known = KnownHosts {
            team_files: Vec::new(),
            user_file: Some(self.dir.join("known_hosts")),
            app_file: self.dir.join("app_known_hosts"),
        };
        tokio::time::timeout(
            LIMIT,
            connect(route, &known, Arc::new(NonInteractive), |_| {}),
        )
        .await
        .expect("connects or fails in time")
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What a rejected login says the agent did.
fn agent_said(error: &TransportError) -> String {
    match error {
        TransportError::Auth { tried, .. } => {
            assert_eq!(tried.len(), 1, "{tried:?}");
            assert!(tried[0].starts_with("agent ("), "{tried:?}");
            tried[0].clone()
        }
        other => panic!("expected an authentication error, got {other:?}"),
    }
}

/// The key a connection names is the only one offered (AUTH-2): with more refused keys in the
/// agent than the server allows attempts, the named one still logs in, whether its public key
/// comes from the `.pub` beside it or from the key file itself. A named key the agent does not
/// hold, or whose public key cannot be read, offers nothing and says so. With no key named,
/// the agent's keys are offered until one logs in.
#[tokio::test]
async fn the_named_key_is_the_only_one_the_agent_offers() {
    let Some(target) = Target::new() else {
        return;
    };
    let Ok(which) = std::env::var("SPELAION_TEST_SSH_AGENT") else {
        eprintln!("SPELAION_TEST_SSH_AGENT not set: test skipped");
        return;
    };
    let mut agent = agent(&which).await;
    let id_agent_path = target.keys.join("id_agent");
    let id_agent = russh::keys::load_secret_key(&id_agent_path, None).expect("id_agent");
    let had_it = holds(&mut agent, id_agent.public_key()).await;
    let decoys: Vec<PrivateKey> = (1..=DECOYS)
        .map(|seed| PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32])))
        .collect();
    for decoy in &decoys {
        agent.add_identity(decoy, &[]).await.expect("adds a decoy");
    }
    if !had_it {
        agent
            .add_identity(&id_agent, &[])
            .await
            .expect("adds id_agent");
    }

    let result = async {
        // Named, with its .pub beside it.
        target
            .open(&target.route(Some(id_agent_path.clone())))
            .await
            .expect("the named key logs in past the decoys")
            .close()
            .await;

        // Named, with no .pub: the public key is read from the OpenSSH key itself.
        let alone = target.dir.join("id_agent_alone");
        std::fs::copy(&id_agent_path, &alone).unwrap();
        target
            .open(&target.route(Some(alone)))
            .await
            .expect("the key file alone names it")
            .close()
            .await;

        // Named, but not in the agent: nothing is offered, and the error says so.
        let absent = target.keys.join("id_ed25519");
        let said = agent_said(
            &target
                .open(&target.route(Some(absent.clone())))
                .await
                .expect_err("the agent does not hold it"),
        );
        assert!(said.contains(&format!("is {}", absent.display())), "{said}");

        // Named, but its public key cannot be read (an encrypted PKCS#8 key, no .pub).
        let unreadable = target.keys.join("id_rsa_pkcs8");
        let said = agent_said(
            &target
                .open(&target.route(Some(unreadable.clone())))
                .await
                .expect_err("no key can be told apart"),
        );
        assert!(
            said.contains("no key offered") && said.contains(&unreadable.display().to_string()),
            "{said}"
        );

        // No key named, decoys gone: the agent's keys are offered, and one logs in.
        for decoy in &decoys {
            agent
                .remove_identity(decoy.public_key())
                .await
                .expect("removes a decoy");
        }
        target
            .open(&target.route(None))
            .await
            .expect("an agent key logs in")
            .close()
            .await;
    };
    // Whatever happened, the agent is left as it was found.
    let outcome = AssertUnwindSafe(result).catch_unwind().await;
    for decoy in &decoys {
        let _ = agent.remove_identity(decoy.public_key()).await;
    }
    if !had_it {
        let _ = agent.remove_identity(id_agent.public_key()).await;
    }
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}
