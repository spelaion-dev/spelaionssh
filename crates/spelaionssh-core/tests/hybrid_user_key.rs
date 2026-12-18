//! A post-quantum hybrid user key (ADR-029, SSH-220): made by the key generator, with and
//! without a passphrase, installed with "Install on a server" and logging in to testing/docker's
//! hybrid server (OpenSSH 10.6), which reads the account's `~/.ssh/authorized_keys` besides the
//! shared one. The route names the hybrid key alone, so a login is that key's. Without
//! testing/docker's variables the test says it was skipped, and skipped is not tested.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use spelaion_transport::{
    AuthMethod, ChannelEvent, HopSpec, KeyFormats, KeyKind, KeyType, NewKey, OpensshKdf, PpkKdf,
    RouteSpec, connect, generate, load_key,
};
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::{
    Config, Core, HostInfo, Interaction, KnownHosts, NonInteractive, Secret, SecretRequest,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);

/// The hybrid server, as its `known_hosts` pins it: by its post-quantum hybrid host key alone.
struct Hybrid {
    host: String,
    port: u16,
    keys: PathBuf,
    dir: tempfile::TempDir,
}

impl Hybrid {
    fn new() -> Option<Self> {
        let address = env::address(env::SSH_HYBRID)?;
        let keys = env::keys()?;
        let (host, port) = address.rsplit_once(':').expect("host:port");
        let hybrid = Self {
            host: host.into(),
            port: port.parse().expect("port"),
            keys,
            dir: tempfile::tempdir().unwrap(),
        };
        let file = hybrid
            .keys
            .join("hostkeys/hybrid/ssh_host_mldsa44_ed25519_key.pub");
        let text = std::fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("{}: {e} (has hybrid-keys run?)", file.display()));
        let key: Vec<&str> = text.split_whitespace().take(2).collect();
        std::fs::write(
            hybrid.user_known_hosts(),
            format!("[{}]:{} {}\n", hybrid.host, hybrid.port, key.join(" ")),
        )
        .unwrap();
        Some(hybrid)
    }

    fn user_known_hosts(&self) -> PathBuf {
        self.dir.path().join("known_hosts")
    }

    fn known(&self) -> KnownHosts {
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(self.user_known_hosts()),
            app_file: self.dir.path().join("app_known_hosts"),
        }
    }

    /// A route to the server that logs in with `key` alone.
    fn route(&self, key: &Path) -> RouteSpec {
        RouteSpec {
            hops: vec![HopSpec {
                host: self.host.clone(),
                port: self.port,
                user: env::SSH_USER.into(),
                auth: vec![AuthMethod::Key],
                identity_file: Some(key.to_path_buf()),
                password: None,
                command: None,
                certificate: None,
            }],
            ..Default::default()
        }
    }

    /// Whether `key` logs in, its passphrase answered with `passphrase`.
    async fn logs_in_with(&self, key: &Path, passphrase: Option<&'static str>) -> bool {
        match tokio::time::timeout(
            LIMIT,
            connect(
                &self.route(key),
                &self.known(),
                Arc::new(Passphrase(passphrase)),
                |_| {},
            ),
        )
        .await
        .expect("in time")
        {
            Ok(connection) => {
                connection.close().await;
                true
            }
            Err(_) => false,
        }
    }

    /// Runs `command` on the server, logged in with the shared classical key: the account's own
    /// `~/.ssh` is the test's to clear.
    async fn run(&self, command: &str) {
        let connection = tokio::time::timeout(
            LIMIT,
            connect(
                &self.route(&self.keys.join("id_ed25519")),
                &self.known(),
                Arc::new(NonInteractive),
                |_| {},
            ),
        )
        .await
        .expect("in time")
        .unwrap_or_else(|e| panic!("the shared key logs in: {e}"));
        let mut channel = connection.open_session().await.unwrap();
        channel.exec(command).await.unwrap();
        let mut status = None;
        while let Some(event) = tokio::time::timeout(LIMIT, channel.next())
            .await
            .expect("in time")
        {
            if let ChannelEvent::ExitStatus(code) = event {
                status = Some(code);
            }
        }
        assert_eq!(status, Some(0), "{command}");
        connection.close().await;
    }
}

/// Answers a key's passphrase with the one given, and asks nothing else.
struct Passphrase(Option<&'static str>);

#[async_trait]
impl Interaction for Passphrase {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("the host is pinned: {host:?}");
    }
    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        match (request, self.0) {
            (SecretRequest::KeyPassphrase { .. }, Some(passphrase)) => {
                Some(Secret::new(passphrase))
            }
            (other, _) => panic!("nothing else is asked: {other:?}"),
        }
    }
}

/// A new hybrid key at `path`, with its `.pub`, as "Generate a key…" makes one.
fn generate_hybrid(path: &Path, passphrase: Option<&'static str>) -> String {
    let request = NewKey {
        kind: KeyKind::MlDsa44Ed25519,
        comment: "hybrid@test".into(),
        formats: KeyFormats::default(),
        openssh_kdf: OpensshKdf::default(),
        ppk_kdf: PpkKdf::default(),
    };
    let secret = passphrase.map(Secret::new);
    let made = generate(path, secret.as_ref(), &request).expect("made");
    assert_eq!(made.description.key_type, KeyType::MlDsa44Ed25519);
    let loaded = load_key(path, secret.as_ref()).expect("read back");
    assert_eq!(loaded.description, made.description);
    made.description.public_line
}

#[tokio::test(flavor = "multi_thread")]
async fn a_generated_hybrid_key_logs_in_to_openssh_10_6() {
    let Some(hybrid) = Hybrid::new() else {
        return;
    };
    // From no ~/.ssh: only the shared authorized_keys, which holds no hybrid key.
    hybrid.run("rm -rf .ssh").await;

    let config = tempfile::tempdir().unwrap();
    let servers = config.path().join("servers");
    std::fs::create_dir_all(&servers).unwrap();
    std::fs::write(
        servers.join("hybrid.toml"),
        format!(
            "schema_version = 1\nhost = \"{}\"\nport = {}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n",
            hybrid.host,
            hybrid.port,
            env::SSH_USER,
            hybrid.keys.join("id_ed25519").display()
        ),
    )
    .unwrap();
    let core = Core::new(Config::load(config.path(), &[]), hybrid.known());
    let server = ConnectionKey::personal(ConnectionId::new("hybrid"));

    let local = tempfile::tempdir().unwrap();
    for passphrase in [None, Some("hybrid-pass")] {
        let key = local.path().join(match passphrase {
            None => "id_mldsa44_ed25519",
            Some(_) => "id_mldsa44_ed25519_pass",
        });
        let line = generate_hybrid(&key, passphrase);
        assert!(
            line.starts_with("ssh-mldsa44-ed25519 "),
            "a hybrid key: {line}"
        );
        assert!(
            !hybrid.logs_in_with(&key, passphrase).await,
            "{passphrase:?}: not installed yet"
        );
        assert!(
            core.install_public_key(&server, &line, Arc::new(NonInteractive))
                .await
                .expect("installed"),
            "{passphrase:?}: added"
        );
        assert!(
            hybrid.logs_in_with(&key, passphrase).await,
            "{passphrase:?}: the generated hybrid key logs in"
        );
    }

    // Leave the account as the other tests expect it: no ~/.ssh.
    hybrid.run("rm -rf .ssh").await;
}
