//! A post-quantum hybrid user key (ADR-029, SSH-220): made by the key generator, with and
//! without a passphrase, installed with "Install on a server" and logging in to testing/docker's
//! hybrid server (OpenSSH 10.6), which reads the account's `~/.ssh/authorized_keys` besides the
//! shared one. The route names the hybrid key alone, so a login is that key's. And the private
//! files (SSH-295): that server's `ssh-keygen` reads the ones the key generator writes, and the
//! app reads the ones it writes. Without testing/docker's variables the tests say they were
//! skipped, and skipped is not tested.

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

/// The account's `~/.ssh` on the hybrid server, which one test at a time writes and clears.
static ACCOUNT_SSH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The passphrases every key is made with: none, and one of these tests' own.
const PASSPHRASES: [Option<&str>; 2] = [None, Some("hybrid-pass")];

/// Reads a private key with the server's `ssh-keygen` (OpenSSH 10.6): its passphrase, a line,
/// and then the file come on the standard input, so neither is in a command line that a failure
/// prints. It writes the public key OpenSSH finds in the private file. Two things `-y` does not
/// notice are checked too: a private half that is not the public one's (OpenSSH signs with the
/// key, and checks the signature), and a file that was to be encrypted and is not.
const OPENSSH_READS: &str = r#"set -eu
umask 077
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
cd "$d"
IFS= read -r passphrase
cat > key
ssh-keygen -y -P "$passphrase" -f key
if [ -n "$passphrase" ]; then
  if ssh-keygen -y -P "" -f key > /dev/null 2>&1; then
    echo "OpenSSH read the encrypted file with no passphrase" >&2
    exit 1
  fi
  ssh-keygen -q -p -P "$passphrase" -N "" -f key > /dev/null
fi
echo signed > message
ssh-keygen -q -Y sign -f key -n spelaion message
ssh-keygen -q -Y check-novalidate -n spelaion -s message.sig < message > /dev/null || {
  echo "the signature OpenSSH made with the key does not verify" >&2
  exit 1
}
"#;

/// Makes a hybrid key with the server's `ssh-keygen`, with the passphrase on the standard
/// input, and lets it log in to the account. It writes the public line, then the private file.
const OPENSSH_MAKES: &str = r#"set -eu
umask 077
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
IFS= read -r passphrase
ssh-keygen -q -t mldsa44-ed25519 -N "$passphrase" -C openssh@test -f "$d/key"
mkdir -p "$HOME/.ssh"
cat "$d/key.pub" >> "$HOME/.ssh/authorized_keys"
cat "$d/key.pub" "$d/key"
"#;

/// The hybrid server, as its `known_hosts` pins it: by its post-quantum hybrid host key alone.
struct Hybrid {
    host: String,
    port: u16,
    keys: PathBuf,
    dir: spelaionssh_testing::Folder,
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
            dir: spelaionssh_testing::folder(),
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

    /// Runs `command` on the server, which must succeed.
    async fn run(&self, command: &str) {
        let ran = self.run_with(command, "").await;
        assert_eq!(ran.status, Some(0), "{command}: {}", ran.stderr);
    }

    /// Runs `command` on the server with `input` on its standard input, logged in with the
    /// shared classical key: the account's own `~/.ssh` is the test's to clear.
    async fn run_with(&self, command: &str, input: &str) -> Ran {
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
        channel.write(input.as_bytes()).await.unwrap();
        channel.eof().await.unwrap();
        let (mut status, mut stdout, mut stderr) = (None, Vec::new(), Vec::new());
        while let Some(event) = tokio::time::timeout(LIMIT, channel.next())
            .await
            .expect("in time")
        {
            match event {
                ChannelEvent::Data(data) => stdout.extend(data),
                ChannelEvent::Stderr(data) => stderr.extend(data),
                ChannelEvent::ExitStatus(code) => status = Some(code),
                ChannelEvent::Eof | ChannelEvent::ExitSignal { .. } => {}
            }
        }
        connection.close().await;
        Ran {
            status,
            stdout: String::from_utf8(stdout).expect("text"),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        }
    }
}

/// What a command on the server did. Its output may be a private key: not `Debug`, so no
/// assertion prints it whole.
struct Ran {
    status: Option<u32>,
    stdout: String,
    stderr: String,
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
    let _account = ACCOUNT_SSH.lock().await;
    // From no ~/.ssh: only the shared authorized_keys, which holds no hybrid key.
    hybrid.run("rm -rf .ssh").await;

    let config = spelaionssh_testing::folder();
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

    let local = spelaionssh_testing::folder();
    for passphrase in PASSPHRASES {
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

/// A public line's type and key, without its comment.
fn key_of(line: &str) -> Vec<&str> {
    line.split_whitespace().take(2).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn openssh_10_6_reads_a_generated_hybrid_private_key() {
    let Some(hybrid) = Hybrid::new() else {
        return;
    };
    let local = spelaionssh_testing::folder();
    for (n, passphrase) in PASSPHRASES.into_iter().enumerate() {
        let encrypted = passphrase.is_some();
        let key = local.path().join(format!("id_{n}"));
        let line = generate_hybrid(&key, passphrase);
        let file = std::fs::read_to_string(&key).unwrap();
        let read = hybrid
            .run_with(
                OPENSSH_READS,
                &format!("{}\n{file}", passphrase.unwrap_or("")),
            )
            .await;
        assert_eq!(
            read.status,
            Some(0),
            "OpenSSH 10.6 reads the generated file (encrypted: {encrypted}): {}",
            read.stderr
        );
        assert_eq!(
            key_of(&read.stdout),
            key_of(&line),
            "the same key (encrypted: {encrypted})"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hybrid_private_key_openssh_10_6_made_is_read_and_logs_in() {
    let Some(hybrid) = Hybrid::new() else {
        return;
    };
    let _account = ACCOUNT_SSH.lock().await;
    hybrid.run("rm -rf .ssh").await;
    let local = spelaionssh_testing::folder();
    for (n, passphrase) in PASSPHRASES.into_iter().enumerate() {
        let encrypted = passphrase.is_some();
        let made = hybrid
            .run_with(OPENSSH_MAKES, &format!("{}\n", passphrase.unwrap_or("")))
            .await;
        assert_eq!(made.status, Some(0), "ssh-keygen: {}", made.stderr);
        let (line, file) = made.stdout.split_once('\n').expect("two files");
        let key = local.path().join(format!("id_{n}"));
        std::fs::write(&key, file).unwrap();

        let loaded = load_key(&key, passphrase.map(Secret::new).as_ref())
            .unwrap_or_else(|e| panic!("the app reads it (encrypted: {encrypted}): {e}"));
        assert_eq!(loaded.description.key_type, KeyType::MlDsa44Ed25519);
        assert_eq!(loaded.encrypted, encrypted);
        assert_eq!(loaded.description.public_line, line, "the same key");
        assert!(
            hybrid.logs_in_with(&key, passphrase).await,
            "OpenSSH's key logs in from the app (encrypted: {encrypted})"
        );
    }
    hybrid.run("rm -rf .ssh").await;
}
