//! A server's CPU, memory and disk for its sessions' status line (ADR-041, TERM-13), against
//! testing/docker (its README): the target, the server without SFTP and the one allowing one
//! session per connection. Without their variables a test says it was skipped, and skipped is
//! not tested. When the reader asks, pauses and lets go is tested in `src/server_figures/reader.rs`
//! on a paused clock, and what a hostile server may answer in `src/server_figures/sftp.rs`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::{ConnectionId, FiguresTarget, TreeFolder, set_server_figures};
use spelaionssh_core::{
    AnotherConnection, Config, ConnectionKey, Core, CoreEvent, HostInfo, InputOrigin, Interaction,
    KnownHosts, NoFigures, Secret, SecretRequest, ServerFigures, SessionId, SessionState,
    Subscription, TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// Says yes to a second connection, and counts how often it was asked.
#[derive(Default)]
struct Person {
    asked: AtomicUsize,
}

#[async_trait]
impl Interaction for Person {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("every host key is pinned: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        panic!("the person's key logs in: {request:?}");
    }

    async fn confirm_another_connection(&self, _request: &AnotherConnection) -> bool {
        self.asked.fetch_add(1, Ordering::SeqCst);
        true
    }
}

struct Fixture {
    dir: spelaionssh_testing::Folder,
    core: Core,
    person: Arc<Person>,
    /// Every session a window shows.
    shown: Mutex<Vec<SessionId>>,
}

impl Fixture {
    /// A core with the server of `variable`, whose file ends with `more`.
    fn new(variable: &str, more: &str) -> Option<Self> {
        let address = env::address(variable)?;
        let keys = env::keys()?;
        let (host, port) = address.rsplit_once(':').unwrap();
        let dir = spelaionssh_testing::folder();
        std::fs::create_dir_all(dir.path().join("servers")).unwrap();
        let server = format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n{more}",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        );
        std::fs::write(dir.path().join("servers/web.toml"), server).unwrap();
        let server_keys = match variable {
            env::SSH_NOSFTP => "target-nosftp",
            _ => "target",
        };
        let key = keys.join(format!("hostkeys/{server_keys}/ssh_host_ed25519_key.pub"));
        let key = std::fs::read_to_string(key).unwrap();
        let mut fields = key.split_whitespace();
        let line = format!(
            "[{host}]:{port} {} {}\n",
            fields.next().unwrap(),
            fields.next().unwrap()
        );
        let known_hosts = dir.path().join("known_hosts");
        std::fs::write(&known_hosts, line).unwrap();
        let core = Core::new(
            Config::load(dir.path(), &[]),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: known_hosts,
            },
        );
        Some(Self {
            dir,
            core,
            person: Arc::default(),
            shown: Mutex::default(),
        })
    }

    /// The person turns the figures on or off for every server of theirs.
    fn turn(&self, on: bool) {
        let all = FiguresTarget::Folder(TreeFolder {
            layer: None,
            path: String::new(),
        });
        set_server_figures(self.dir.path(), &all, on).unwrap();
        self.core.reload(Config::load(self.dir.path(), &[]));
    }

    /// One more terminal, in view as the window shows it.
    async fn open(&self) -> SessionId {
        let web = ConnectionKey::personal(ConnectionId::new("web"));
        let session = self
            .core
            .open(&web, SIZE, self.person.clone())
            .await
            .expect("it resolves");
        let mut shown = self.shown.lock().unwrap().clone();
        shown.push(session);
        self.show(&shown);
        self.until(session, "connected", |_, state| {
            assert!(!matches!(state, SessionState::Failed { .. }), "{state:?}");
            *state == SessionState::Connected
        })
        .await;
        session
    }

    fn show(&self, sessions: &[SessionId]) {
        *self.shown.lock().unwrap() = sessions.to_vec();
        self.core.window_shows("main", sessions.iter().copied());
    }

    async fn close(&self, session: SessionId) {
        self.core.close(session);
        let gone = || {
            self.core
                .sessions()
                .iter()
                .all(|one| one.session != session)
        };
        tokio::time::timeout(LIMIT, async {
            while !gone() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("it closes");
    }

    fn asked(&self) -> usize {
        self.person.asked.load(Ordering::SeqCst)
    }

    fn figures(&self, session: SessionId) -> Option<ServerFigures> {
        let sessions = self.core.sessions();
        let one = sessions.iter().find(|one| one.session == session);
        one.expect("the session").server_figures
    }

    async fn until(
        &self,
        session: SessionId,
        what: &str,
        right: impl Fn(Option<ServerFigures>, &SessionState) -> bool,
    ) {
        let wait = async {
            loop {
                let sessions = self.core.sessions();
                let one = sessions.iter().find(|one| one.session == session);
                if one.is_some_and(|one| right(one.server_figures, &one.state)) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        if tokio::time::timeout(LIMIT, wait).await.is_err() {
            panic!("not {what}: {:?}", self.core.sessions());
        }
    }

    async fn reads(&self, session: SessionId) {
        self.until(session, "reading", |figures, _| {
            matches!(figures, Some(ServerFigures::Reading { .. }))
        })
        .await;
    }

    async fn has_none(&self, session: SessionId, why: NoFigures) {
        self.until(session, "without figures", |figures, _| {
            figures == Some(ServerFigures::NotAvailable { why })
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linux_server_shows_its_three_figures_once_turned_on() {
    let Some(fixture) = Fixture::new(env::SSH_TARGET, "") else {
        return;
    };
    let session = fixture.open().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(fixture.figures(session), None, "off by default");

    fixture.turn(true);
    fixture.reads(session).await;
    let Some(ServerFigures::Reading { figures }) = fixture.figures(session) else {
        panic!("no longer reading");
    };
    let memory = figures.memory.expect("the memory");
    assert!(0 < memory.used && memory.used < memory.total);
    assert!(memory.total > 100 << 20, "bytes: {memory:?}");
    assert!(figures.cpu_percent.expect("the CPU") <= 100);
    assert!((1..=100).contains(&figures.disk_percent.expect("the disk")));

    // Another pane of the connection has the same ones, on the same channel.
    let other = fixture.open().await;
    fixture.reads(other).await;
    assert_eq!(fixture.asked(), 0);

    fixture.turn(false);
    for session in [session, other] {
        fixture
            .until(session, "off", |figures, _| figures.is_none())
            .await;
        fixture.close(session).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pane_nobody_sees_reads_nothing() {
    let Some(fixture) = Fixture::new(env::SSH_TARGET, "") else {
        return;
    };
    fixture.turn(true);
    let session = fixture.open().await;
    fixture.reads(session).await;
    fixture.close(session).await;
    fixture.show(&[]);
    let web = ConnectionKey::personal(ConnectionId::new("web"));
    let hidden = fixture
        .core
        .open(&web, SIZE, fixture.person.clone())
        .await
        .expect("it resolves");
    fixture
        .until(hidden, "connected", |_, state| {
            *state == SessionState::Connected
        })
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(fixture.figures(hidden), Some(ServerFigures::Starting));
    fixture.show(&[hidden]);
    fixture.reads(hidden).await;
    fixture.close(hidden).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_sftp_says_so() {
    let Some(fixture) = Fixture::new(env::SSH_NOSFTP, "") else {
        return;
    };
    fixture.turn(true);
    let session = fixture.open().await;
    fixture.has_none(session, NoFigures::NoSftp).await;
    fixture.close(session).await;
}

/// The server has SFTP, and its file says to use SCP: SFTP is not tried behind it.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_file_says_scp_is_not_asked() {
    let more = "[files]\nprotocol = \"scp\"\n";
    let Some(fixture) = Fixture::new(env::SSH_TARGET, more) else {
        return;
    };
    fixture.turn(true);
    let session = fixture.open().await;
    fixture.has_none(session, NoFigures::NoSftp).await;
    fixture.close(session).await;
}

/// `MaxSessions 1`: the terminal has the session, there are no figures and nobody is asked. A
/// second terminal is the person's to answer for, as without the figures.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_of_one_session_gives_it_to_the_terminal() {
    let Some(fixture) = Fixture::new(env::SSH_ONE_SESSION, "") else {
        return;
    };
    fixture.turn(true);
    let session = fixture.open().await;
    fixture.has_none(session, NoFigures::NoFreeSession).await;
    assert_eq!(fixture.asked(), 0);
    let second = fixture.open().await;
    assert_eq!(fixture.asked(), 1);
    fixture.close(second).await;
    fixture.close(session).await;
}

/// The target allows ten sessions, one of them the figures'. The terminal that needs it opens
/// unasked and the figures go: the tenth terminal, or the ninth when its start directory is
/// checked beside it, on a session of its own.
#[tokio::test(flavor = "multi_thread")]
async fn on_a_full_connection_the_figures_go_and_a_terminal_opens_unasked() {
    for (more, before) in [("", 9), ("[session]\nstart_directory = \"/tmp\"\n", 8)] {
        let Some(fixture) = Fixture::new(env::SSH_TARGET, more) else {
            return;
        };
        fixture.turn(true);
        let mut sessions = Vec::new();
        for _ in 0..before {
            sessions.push(fixture.open().await);
        }
        fixture.reads(sessions[0]).await;
        let mut events = fixture.core.subscribe();
        let last = fixture.open().await;
        gave_theirs_up(&mut events, sessions[0]).await;
        sessions.push(last);
        // Once the directory is checked one session is free again, and they may have it.
        if more.is_empty() {
            fixture.has_none(last, NoFigures::NoFreeSession).await;
        }
        assert_eq!(fixture.asked(), 0);
        for one in fixture.core.sessions() {
            assert_eq!(one.connection_number, Some(1), "all on the one connection");
            assert_eq!(one.notices, [], "each starts in its directory");
        }
        for session in sessions {
            fixture.close(session).await;
        }
    }
}

/// The figures of `session` said that their session was wanted for something else.
async fn gave_theirs_up(events: &mut Subscription<CoreEvent>, session: SessionId) {
    let given_up = async {
        loop {
            let event = events.recv().await.expect("the core is there");
            if let CoreEvent::ServerFigures {
                session: of,
                figures: Some(ServerFigures::NotAvailable { why }),
            } = event
                && of == session
            {
                return why;
            }
        }
    };
    let why = tokio::time::timeout(LIMIT, given_up).await;
    assert_eq!(why.expect("they go"), NoFigures::NoFreeSession);
}

/// The last session typed its `exit`: the connection closes with it, whatever its figures were
/// doing, and they are no longer shown.
#[tokio::test(flavor = "multi_thread")]
async fn the_figures_end_with_the_session() {
    let Some(fixture) = Fixture::new(env::SSH_TARGET, "") else {
        return;
    };
    fixture.turn(true);
    let session = fixture.open().await;
    fixture.reads(session).await;
    fixture
        .core
        .write(session, b"exit\r".to_vec(), InputOrigin::CommandBar);
    fixture
        .until(session, "ended", |figures, state| {
            matches!(state, SessionState::Disconnected { .. }) && figures.is_none()
        })
        .await;
    fixture.close(session).await;
}
