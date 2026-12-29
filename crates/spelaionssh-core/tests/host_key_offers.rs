//! A session offers the post-quantum host key its known host proves (ADR-029, SSH-219):
//! `CoreEvent::HostKeyOffers`, the session's summary and `Core::add_host_key`, against
//! testing/docker's hybrid server (OpenSSH 10.6, its README). Without its variables a test says
//! it was skipped, and skipped is not tested. That nothing but a proof makes an offer is the
//! transport's `tests/gained_host_keys.rs`.

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::{AGENTS_FILE, ConnectionId, FolderRoot};
use spelaionssh_core::agents::CommandLimits;
use spelaionssh_core::{
    Config, ConnectionKey, Core, HostInfo, HostKeyOffer, HostKeyOfferPlace, InputOrigin,
    Interaction, KnownHosts, KnownHostsError, NonInteractive, Secret, SecretRequest, SessionId,
    SessionState, SessionSummary, TerminalSize,
};
use spelaionssh_store::{FILE_NAME, Store};
use spelaionssh_testing as env;

use passwords::Saved;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
const HYBRID: &str = "ssh-mldsa44-ed25519";

/// The person at a window, who is offered a proven key and asked nothing here.
struct Person;

#[async_trait]
impl Interaction for Person {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("every host key is pinned: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        panic!("the person's key logs in: {request:?}");
    }

    fn gains_host_keys(&self) -> bool {
        true
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The hybrid server's listener with both host keys, known by its classical one.
struct Fixture {
    dir: spelaionssh_testing::Folder,
    /// `[host]:port`.
    name: String,
    host: String,
    port: u16,
    keys: PathBuf,
}

impl Fixture {
    fn new() -> Option<Self> {
        let address = env::address(env::SSH_HYBRID_BOTH)?;
        let keys = env::keys()?;
        let (host, port) = address.rsplit_once(':').unwrap();
        let fixture = Self {
            dir: spelaionssh_testing::folder(),
            name: format!("[{host}]:{port}"),
            host: host.to_owned(),
            port: port.parse().unwrap(),
            keys,
        };
        write(fixture.dir.path(), "servers/web.toml", &fixture.server());
        Some(fixture)
    }

    fn server(&self) -> String {
        format!(
            "schema_version = 1\nhost = \"{}\"\nport = {}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n",
            self.host,
            self.port,
            env::SSH_USER,
            self.keys.join("id_ed25519").display()
        )
    }

    /// The `known_hosts` line of one of the server's host keys.
    fn line(&self, kind: &str) -> String {
        let file = format!("hostkeys/hybrid/ssh_host_{kind}_key.pub");
        let text = std::fs::read_to_string(self.keys.join(file)).unwrap();
        let mut fields = text.split_whitespace();
        format!(
            "{} {} {}\n",
            self.name,
            fields.next().unwrap(),
            fields.next().unwrap()
        )
    }

    fn app_file(&self) -> PathBuf {
        self.dir.path().join("known_hosts")
    }

    fn app(&self) -> String {
        std::fs::read_to_string(self.app_file()).unwrap_or_default()
    }

    fn core(&self, folders: &[FolderRoot]) -> Core {
        Core::new(
            Config::load(self.dir.path(), folders),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: self.app_file(),
            },
        )
    }
}

fn web() -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new("web"))
}

async fn open(core: &Core, key: &ConnectionKey, person: Arc<dyn Interaction>) -> SessionId {
    let session = core.open(key, SIZE, person).await.expect("it resolves");
    until(core, session, "connected", |summary| {
        assert!(
            !matches!(summary.state, SessionState::Failed { .. }),
            "{:?}",
            summary.state
        );
        summary.state == SessionState::Connected
    })
    .await;
    session
}

fn summary(core: &Core, session: SessionId) -> SessionSummary {
    core.sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .expect("the session is listed")
}

/// Waits until the session's summary is as `right` says.
async fn until(
    core: &Core,
    session: SessionId,
    what: &str,
    right: impl Fn(&SessionSummary) -> bool,
) -> SessionSummary {
    let mut events = core.subscribe();
    tokio::time::timeout(LIMIT, async {
        loop {
            let now = summary(core, session);
            if right(&now) {
                return now;
            }
            events.recv().await.expect("the core is there");
        }
    })
    .await
    .unwrap_or_else(|_| panic!("not {what} in time"))
}

async fn offered(core: &Core, session: SessionId) -> Vec<HostKeyOffer> {
    until(core, session, "offered a key", |summary| {
        !summary.host_key_offers.is_empty()
    })
    .await
    .host_key_offers
}

/// The person is offered the key, in each session of the server; nothing is written until they
/// add it, which they do once, from any of them. The next connection uses the key.
#[tokio::test(flavor = "multi_thread")]
async fn a_known_host_gains_the_key_when_the_person_adds_it() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let classical = fixture.line("ed25519");
    std::fs::write(fixture.app_file(), &classical).unwrap();
    let core = fixture.core(&[]);
    let first = open(&core, &web(), Arc::new(Person)).await;
    let second = open(&core, &web(), Arc::new(Person)).await;
    let offers = offered(&core, first).await;
    assert_eq!(offered(&core, second).await, offers);
    let [offer] = offers.as_slice() else {
        panic!("one hop, one offer: {offers:?}");
    };
    assert_eq!(offer.hop, 1);
    assert_eq!((&offer.host, offer.port), (&fixture.host, fixture.port));
    assert!(offer.fingerprint.starts_with("SHA256:"), "{offer:?}");
    assert_eq!(offer.place, HostKeyOfferPlace::AppFile);
    assert_eq!(fixture.app(), classical, "only offered");
    assert!(
        matches!(
            core.add_host_key(first, 2),
            Err(KnownHostsError::NotOffered)
        ),
        "no such hop"
    );

    core.add_host_key(second, 1).expect("the person adds it");
    let both = format!("{classical}{}", fixture.line("mldsa44_ed25519"));
    assert_eq!(fixture.app(), both);
    for session in [first, second] {
        assert!(summary(&core, session).host_key_offers.is_empty());
        assert!(matches!(
            core.add_host_key(session, 1),
            Err(KnownHostsError::NotOffered)
        ));
    }
    assert_eq!(fixture.app(), both);
    core.close(first);
    core.close(second);

    let later = fixture.core(&[]);
    let session = open(&later, &web(), Arc::new(Person)).await;
    let exchanges = summary(&later, session).key_exchanges;
    assert!(
        format!("{:?}", exchanges[0].host_key).contains(HYBRID),
        "{exchanges:?}"
    );
    later.close(session);
}

/// What a session offers ends with its connection.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_ended_offers_nothing() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let classical = fixture.line("ed25519");
    std::fs::write(fixture.app_file(), &classical).unwrap();
    let core = fixture.core(&[]);
    let session = open(&core, &web(), Arc::new(Person)).await;
    offered(&core, session).await;
    core.write(session, b"exit\r".to_vec(), InputOrigin::CommandBar);
    until(&core, session, "ended with no offer", |summary| {
        matches!(summary.state, SessionState::Disconnected { .. })
            && summary.host_key_offers.is_empty()
    })
    .await;
    assert!(matches!(
        core.add_host_key(session, 1),
        Err(KnownHostsError::NotOffered)
    ));
    assert_eq!(fixture.app(), classical);
}

/// A trusted team folder's file decides for the host: the session gives the line for the team
/// to pin, and adding it is refused, with nothing written anywhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_teams_host_gives_the_line_to_pin() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let classical = fixture.line("ed25519");
    let team = spelaionssh_testing::folder();
    write(team.path(), ".spelaion/servers/web.toml", &fixture.server());
    write(team.path(), ".spelaion/known_hosts", &classical);
    let root = FolderRoot::new(team.path());
    Config::load(fixture.dir.path(), std::slice::from_ref(&root))
        .trust_folder(&root, &mut Saved::default())
        .expect("trusted");
    let core = fixture.core(std::slice::from_ref(&root));
    let key = ConnectionKey::in_folder(root, ConnectionId::new("web"));
    let session = open(&core, &key, Arc::new(Person)).await;
    let offers = offered(&core, session).await;
    let HostKeyOfferPlace::TeamFile { file, line } = &offers[0].place else {
        panic!("the team's file decides: {offers:?}");
    };
    let team_file = team.path().join(".spelaion").join("known_hosts");
    assert_eq!(file, &team_file);
    assert_eq!(format!("{line}\n"), fixture.line("mldsa44_ed25519"));
    assert!(matches!(
        core.add_host_key(session, 1),
        Err(KnownHostsError::NotOffered)
    ));
    assert_eq!(std::fs::read_to_string(team_file).unwrap(), classical);
    assert!(!fixture.app_file().exists());
    core.close(session);
}

/// An agent's connection to the same server, and a session with nobody to ask, gain nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_connection_adds_nothing() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let classical = fixture.line("ed25519");
    std::fs::write(fixture.app_file(), &classical).unwrap();
    write(
        fixture.dir.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"web\"\nrun_commands = true\n",
    );
    let core = fixture.core(&[]);
    let store = Store::open(fixture.dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let output = core
        .agent_run_command(
            &store,
            "test-agent",
            web(),
            "sleep 1; echo done",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .expect("the agent may run it");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "done\n");
    assert!(core.sessions().is_empty());
    assert_eq!(fixture.app(), classical);

    let other = fixture.core(&[]);
    let session = open(&other, &web(), Arc::new(NonInteractive)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(summary(&other, session).host_key_offers.is_empty());
    assert_eq!(fixture.app(), classical);
    other.close(session);
}
