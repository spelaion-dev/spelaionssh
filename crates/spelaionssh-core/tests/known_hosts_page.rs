//! The known hosts page's changes (SSH-132, AUTH-7, ADR-007), end to end against testing/docker's
//! target (its README has the servers, the variables and the keys): a removed key is asked for
//! again, a changed key blocks until its line is removed, a host certificate from a trusted
//! authority needs no question and one from another authority is unknown. The tests try to get
//! the core to write the person's own `known_hosts`, and fail. Without testing/docker's variables
//! each test says it was skipped, and skipped is not tested.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use spelaion_transport::{HostInfo, Interaction, Secret, SecretRequest, TransportError, connect};
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::route::{Plan, RouteSecrets, plan};
use spelaionssh_core::{Config, Core, KnownHosts, KnownHostsError, LineKind};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(20);

/// Counts the first-time questions, answering each with `yes`; asks nothing else.
struct Counting {
    asked: AtomicUsize,
    yes: bool,
}

impl Counting {
    fn new(yes: bool) -> Arc<Self> {
        Arc::new(Self {
            asked: AtomicUsize::new(0),
            yes,
        })
    }
    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Interaction for Counting {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        assert!(host.fingerprint.starts_with("SHA256:"), "{host:?}");
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.yes
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        panic!("the key logs in: nothing else is asked ({request:?})");
    }
}

/// A personal folder with the target logging in with a key, an empty `~/.ssh/known_hosts` of
/// the person's own and the app's own file; the core over them.
struct Setup {
    dir: spelaionssh_testing::Folder,
    keys: PathBuf,
    host: String,
    port: u16,
    core: Core,
    known: KnownHosts,
}

fn setup() -> Option<Setup> {
    let target = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    let (host, port) = target.rsplit_once(':').expect("host:port");
    let dir = spelaionssh_testing::folder();
    std::fs::create_dir_all(dir.path().join("servers")).unwrap();
    std::fs::write(
        dir.path().join("servers/target.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\n",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        ),
    )
    .unwrap();
    std::fs::write(dir.path().join("user_known_hosts"), "").unwrap();
    let known = KnownHosts {
        team_files: Vec::new(),
        user_file: Some(dir.path().join("user_known_hosts")),
        app_file: dir.path().join("known_hosts"),
    };
    let core = Core::new(Config::load(dir.path(), &[]), known.clone());
    Some(Setup {
        dir,
        keys,
        host: host.to_owned(),
        port: port.parse().unwrap(),
        core,
        known,
    })
}

impl Setup {
    /// The target as a `known_hosts` names it.
    fn name(&self) -> String {
        format!("[{}]:{}", self.host, self.port)
    }

    fn app_file(&self) -> PathBuf {
        self.dir.path().join("known_hosts")
    }

    /// Connects to the target with `asking`, as a session does, and closes.
    async fn connect(&self, asking: Arc<Counting>) -> Result<(), TransportError> {
        let config = Config::load(self.dir.path(), &[]);
        let connection = config
            .resolve_with(
                &ConnectionKey::personal(ConnectionId::new("target")),
                &|_| None,
            )
            .unwrap_or_else(|error| panic!("{error}"));
        let Plan::Connection { route } = plan(&connection, RouteSecrets::default()) else {
            panic!("an SSH server is a connection");
        };
        let opened = tokio::time::timeout(LIMIT, connect(&route, &self.known, asking, |_| {}))
            .await
            .expect("in time")?;
        opened.close().await;
        Ok(())
    }

    /// The app's own lines that pin a key, as the page lists them.
    fn pins(&self) -> Vec<(usize, String)> {
        self.core
            .known_hosts()
            .app
            .lines
            .into_iter()
            .filter(|line| line.kind == LineKind::Key)
            .map(|line| (line.line, line.text))
            .collect()
    }
}

fn host_key(keys: &Path, server: &str) -> String {
    let text =
        std::fs::read_to_string(keys.join(format!("hostkeys/{server}/ssh_host_ed25519_key.pub")))
            .unwrap();
    text.split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

fn public_key(keys: &Path, file: &str) -> String {
    std::fs::read_to_string(keys.join(file)).unwrap()
}

#[tokio::test]
async fn a_removed_key_is_asked_for_again_as_a_first_time_one() {
    let Some(setup) = setup() else {
        return;
    };
    // Accepted once: the app learns it, and the next connection asks nothing.
    let first = Counting::new(true);
    setup.connect(first.clone()).await.unwrap();
    assert_eq!(first.asked(), 1);
    let again = Counting::new(false);
    setup.connect(again.clone()).await.unwrap();
    assert_eq!(again.asked(), 0, "the accepted key is known");

    let pins = setup.pins();
    let [(line, text)] = pins.as_slice() else {
        panic!("one accepted key: {pins:?}");
    };
    setup.core.forget_host_key(*line, text).unwrap();
    assert!(setup.pins().is_empty());

    let after = Counting::new(false);
    let refused = setup.connect(after.clone()).await;
    assert_eq!(after.asked(), 1, "asked again, with its fingerprint");
    assert!(
        matches!(refused, Err(TransportError::HostKeyRejected { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_changed_key_blocks_until_its_line_is_removed_here() {
    let Some(setup) = setup() else {
        return;
    };
    // The app's file pins another server's key for the target: the target's own is a change.
    std::fs::write(
        setup.app_file(),
        format!(
            "# accepted\n{} {}\n",
            setup.name(),
            host_key(&setup.keys, "bastion1")
        ),
    )
    .unwrap();
    for _ in 0..2 {
        let asking = Counting::new(true);
        let blocked = setup.connect(asking.clone()).await;
        assert!(
            matches!(&blocked, Err(TransportError::HostKeyChanged { .. })),
            "{blocked:?}"
        );
        assert!(
            blocked.unwrap_err().to_string().contains(":2"),
            "it names the line"
        );
        assert_eq!(asking.asked(), 0, "a changed key is never offered");
    }
    let pins = setup.pins();
    let [(line, text)] = pins.as_slice() else {
        panic!("{pins:?}");
    };
    assert_eq!(*line, 2);
    setup.core.forget_host_key(*line, text).unwrap();
    assert_eq!(
        std::fs::read_to_string(setup.app_file()).unwrap(),
        "# accepted\n"
    );
    let asking = Counting::new(true);
    setup.connect(asking.clone()).await.unwrap();
    assert_eq!(asking.asked(), 1, "then it is a first-time key");
}

#[tokio::test]
async fn a_certificate_from_a_trusted_authority_needs_no_question_and_another_is_unknown() {
    let Some(setup) = setup() else {
        return;
    };
    // Another authority for the target: its certificate is not trusted, so it is unknown.
    setup
        .core
        .trust_host_authority(&setup.name(), &public_key(&setup.keys, "user_ca.pub"))
        .unwrap();
    let asking = Counting::new(false);
    let refused = setup.connect(asking.clone()).await;
    assert_eq!(asking.asked(), 1, "unknown: asked, not trusted");
    assert!(refused.is_err());

    // The authority that signed it: verified with no question.
    setup
        .core
        .trust_host_authority(&setup.name(), &public_key(&setup.keys, "host_ca.pub"))
        .unwrap();
    let asking = Counting::new(false);
    setup.connect(asking.clone()).await.unwrap();
    assert_eq!(asking.asked(), 0);
    let authorities: Vec<LineKind> = setup
        .core
        .known_hosts()
        .app
        .lines
        .iter()
        .map(|line| line.kind)
        .collect();
    assert_eq!(
        authorities,
        [LineKind::CertAuthority, LineKind::CertAuthority]
    );
    assert!(setup.pins().is_empty(), "nothing was learned");
}

#[tokio::test]
async fn the_persons_own_known_hosts_is_never_written() {
    let Some(setup) = setup() else {
        return;
    };
    let user = format!(
        "# mine\n{} {}\n",
        setup.name(),
        host_key(&setup.keys, "target")
    );
    std::fs::write(setup.dir.path().join("user_known_hosts"), &user).unwrap();
    let listing = setup.core.known_hosts();
    let user_line = &listing.user.as_ref().unwrap().lines[0];
    assert_eq!(user_line.line, 2);
    // Its line, by its number and text: the app's file has no such line.
    assert!(matches!(
        setup.core.forget_host_key(user_line.line, &user_line.text),
        Err(KnownHostsError::NotThere { .. })
    ));
    // Removing every line the app's file has, and trusting an authority, leave it alone.
    setup
        .core
        .trust_host_authority("*.lab", &public_key(&setup.keys, "host_ca.pub"))
        .unwrap();
    for line in setup.core.known_hosts().app.lines {
        setup.core.forget_host_key(line.line, &line.text).unwrap();
    }
    // A connection verified by the person's file learns nothing anywhere.
    setup.connect(Counting::new(false)).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(setup.dir.path().join("user_known_hosts")).unwrap(),
        user
    );
    // A core whose app file is the person's own refuses to write it.
    let same = KnownHosts {
        team_files: Vec::new(),
        user_file: Some(setup.dir.path().join("user_known_hosts")),
        app_file: setup.dir.path().join("user_known_hosts"),
    };
    let core = Core::new(Config::load(setup.dir.path(), &[]), same);
    assert!(matches!(
        core.forget_host_key(user_line.line, &user_line.text),
        Err(KnownHostsError::NotTheAppsFile { .. })
    ));
    assert!(matches!(
        core.trust_host_authority("*.lab", &public_key(&setup.keys, "host_ca.pub")),
        Err(KnownHostsError::NotTheAppsFile { .. })
    ));
    assert_eq!(
        std::fs::read_to_string(setup.dir.path().join("user_known_hosts")).unwrap(),
        user
    );
}
