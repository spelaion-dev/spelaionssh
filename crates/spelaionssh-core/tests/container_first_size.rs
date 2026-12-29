//! The size of a container's shell that is resized as it opens (SSH-347): the engine's client on
//! the server can miss a size that changes while it starts, so the core sends it once more, one
//! row less and then right. Podman's, which can stop taking sizes for good, is told once it has
//! started, and not before (SSH-396). An SSH server of this file's own keeps what it is sent, so
//! these tests run everywhere; `container_sessions.rs` and `local_containers.rs` have the real
//! engine.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Pty};
use spelaionssh_config::ConnectionId;
use spelaionssh_core::containers::{ContainerEngine, ContainerSession, ContainerTarget};
use spelaionssh_core::{
    Config, ConnectionKey, Core, InputOrigin, KnownHosts, NonInteractive, OutputBatch, SessionId,
    SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};

const OPENED: TerminalSize = TerminalSize { cols: 80, rows: 24 };
/// Longer than the core waits after the first text, with its step: whatever it was going to
/// send has come.
const QUIET: Duration = Duration::from_millis(2500);
const LIMIT: Duration = Duration::from_secs(20);

/// What a session's channel was sent once its program ran.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Sent {
    Size(u32, u32),
    Typed(String),
}

struct Ssh {
    /// What the program shows as it starts.
    shows: &'static [u8],
    sent: Arc<Mutex<Vec<Sent>>>,
    /// Whether a program was asked for, which the server answers after [`STARTING`].
    asked: Arc<AtomicBool>,
    /// What it answers what is typed with, instead of its echo, when it is not empty.
    echoes: Arc<Mutex<Vec<u8>>>,
}

/// How long the server takes to answer that it starts a program.
const STARTING: Duration = Duration::from_millis(300);

impl russh::server::Handler for Ssh {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        _user: &str,
        _key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _columns: u32,
        _rows: u32,
        _width: u32,
        _height: u32,
        _modes: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        _command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.asked.store(true, Ordering::SeqCst);
        tokio::time::sleep(STARTING).await;
        session.channel_success(channel)?;
        session.data(channel, self.shows.to_vec())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        session.data(channel, self.shows.to_vec())
    }

    async fn window_change_request(
        &mut self,
        _channel: ChannelId,
        columns: u32,
        rows: u32,
        _width: u32,
        _height: u32,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.sent.lock().unwrap().push(Sent::Size(columns, rows));
        Ok(())
    }

    /// Keeps what is typed, and echoes it as the server's own terminal does until the program
    /// it runs takes it over.
    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let typed = String::from_utf8_lossy(data).into_owned();
        self.sent.lock().unwrap().push(Sent::Typed(typed));
        let echoes = self.echoes.lock().unwrap().clone();
        session.data(
            channel,
            if echoes.is_empty() {
                data.to_vec()
            } else {
                echoes
            },
        )
    }
}

/// A core whose server `web` runs a program that shows `shows`.
struct Fixture {
    core: Core,
    sent: Arc<Mutex<Vec<Sent>>>,
    asked: Arc<AtomicBool>,
    echoes: Arc<Mutex<Vec<u8>>>,
    _dir: spelaionssh_testing::Folder,
}

async fn fixture(shows: &'static [u8]) -> Fixture {
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        ..Default::default()
    });
    let sent: Arc<Mutex<Vec<Sent>>> = Arc::default();
    let kept = sent.clone();
    let asked: Arc<AtomicBool> = Arc::default();
    let was_asked = asked.clone();
    let echoes: Arc<Mutex<Vec<u8>>> = Arc::default();
    let echo = echoes.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let handler = Ssh {
                shows,
                sent: kept.clone(),
                asked: was_asked.clone(),
                echoes: echo.clone(),
            };
            let config = config.clone();
            tokio::spawn(async move {
                if let Ok(session) = russh::server::run_stream(config, socket, handler).await {
                    let _ = session.await;
                }
            });
        }
    });

    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let identity = root.join("id_ed25519");
    let client_key = PrivateKey::from(Ed25519Keypair::from_seed(&[9; 32]));
    std::fs::write(
        &identity,
        client_key.to_openssh(LineEnding::LF).unwrap().as_bytes(),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&identity, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    std::fs::create_dir_all(root.join("servers")).unwrap();
    std::fs::write(
        root.join("servers/web.toml"),
        format!(
            "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n",
            identity.display()
        ),
    )
    .unwrap();
    let public = host_key.public_key().to_openssh().unwrap();
    let public: Vec<&str> = public.split_whitespace().take(2).collect();
    let known = root.join("known_hosts");
    std::fs::write(&known, format!("[127.0.0.1]:{port} {}\n", public.join(" "))).unwrap();
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known,
        },
    );
    Fixture {
        core,
        sent,
        asked,
        echoes,
        _dir: dir,
    }
}

/// A view that keeps the session's text and last state.
#[derive(Default)]
struct Seen {
    text: Mutex<Vec<u8>>,
    state: Mutex<Option<SessionState>>,
    core: Mutex<Option<(Core, ViewId)>>,
}

struct Sink(Arc<Seen>);

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        self.0.text.lock().unwrap().extend(batch.bytes);
        if let Some((core, view)) = self.0.core.lock().unwrap().as_ref() {
            core.acknowledge(*view, end);
        }
        Ok(())
    }
    fn screen(&self, _drawing: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
    fn state(&self, state: &SessionState) -> Result<(), ViewGone> {
        *self.0.state.lock().unwrap() = Some(state.clone());
        Ok(())
    }
}

fn web() -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new("web"))
}

async fn soon(what: &str, done: impl Fn() -> bool) {
    let since = Instant::now();
    while !done() {
        assert!(since.elapsed() < LIMIT, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

impl Fixture {
    fn container(&self, session: ContainerSession) -> SessionId {
        self.open(ContainerEngine::Docker, session)
    }

    fn podman(&self) -> SessionId {
        self.open(ContainerEngine::Podman, ContainerSession::Shell)
    }

    fn open(&self, engine: ContainerEngine, session: ContainerSession) -> SessionId {
        self.core
            .open_container(
                &web(),
                ContainerTarget {
                    engine,
                    name: "app".into(),
                    session,
                },
                OPENED,
                Arc::new(NonInteractive),
            )
            .expect("opens")
    }

    /// A view of `session`, once it is connected.
    async fn view(&self, session: SessionId) -> ViewId {
        let (view, seen) = self.attach(session);
        soon("connected", || {
            *seen.state.lock().unwrap() == Some(SessionState::Connected)
        })
        .await;
        view
    }

    fn attach(&self, session: SessionId) -> (ViewId, Arc<Seen>) {
        let seen = Arc::new(Seen::default());
        let view = self
            .core
            .attach(session, Arc::new(Sink(seen.clone())))
            .expect("the session is there");
        *seen.core.lock().unwrap() = Some((self.core.clone(), view));
        (view, seen)
    }

    fn resize(&self, view: ViewId, cols: u16, rows: u16) {
        self.core.resize(view, TerminalSize { cols, rows });
    }

    fn sent(&self) -> Vec<Sent> {
        self.sent.lock().unwrap().clone()
    }

    async fn until_sent(&self, what: &Sent) {
        soon(&format!("{what:?}"), || self.sent().contains(what)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_container_resized_as_it_opens_is_told_its_size_once_more() {
    let on = fixture(b"~ # ").await;
    let view = on.view(on.container(ContainerSession::Shell)).await;
    on.resize(view, 100, 30);
    tokio::time::sleep(QUIET).await;
    assert_eq!(
        on.sent(),
        [
            Sent::Size(100, 30),
            Sent::Size(100, 29),
            Sent::Size(100, 30)
        ]
    );
    // Once per opening: a later size is sent as it is.
    on.resize(view, 90, 20);
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.sent()[3..], [Sent::Size(90, 20)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_container_that_keeps_the_size_it_opened_with_is_told_nothing() {
    let on = fixture(b"~ # ").await;
    let view = on.view(on.container(ContainerSession::Shell)).await;
    on.resize(view, OPENED.cols, OPENED.rows);
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.sent(), []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_s_shell_and_a_container_s_logs_are_told_each_size_once() {
    let on = fixture(b"$ ").await;
    let shell = on
        .core
        .open(&web(), OPENED, Arc::new(NonInteractive))
        .await
        .expect("opens");
    for session in [shell, on.container(ContainerSession::Logs)] {
        on.sent.lock().unwrap().clear();
        let view = on.view(session).await;
        on.resize(view, 100, 30);
        tokio::time::sleep(QUIET).await;
        assert_eq!(on.sent(), [Sent::Size(100, 30)]);
    }
}

/// The last word is the size of that moment, not the one that was sent first; and what is
/// typed meanwhile goes at once.
#[tokio::test(flavor = "multi_thread")]
async fn the_size_told_again_is_the_one_the_terminal_has_then() {
    let on = fixture(b"~ # ").await;
    let session = on.container(ContainerSession::Shell);
    let view = on.view(session).await;
    on.resize(view, 100, 30);
    on.until_sent(&Sent::Size(100, 29)).await;
    on.core
        .write(session, b"ls\r".to_vec(), InputOrigin::View(view));
    on.resize(view, 110, 40);
    tokio::time::sleep(QUIET).await;
    assert_eq!(
        on.sent(),
        [
            Sent::Size(100, 30),
            Sent::Size(100, 29),
            Sent::Typed("ls\r".into()),
            Sent::Size(110, 40),
            Sent::Size(110, 40)
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_of_one_row_is_told_two_and_then_one() {
    let on = fixture(b"~ # ").await;
    let view = on.view(on.container(ContainerSession::Shell)).await;
    on.resize(view, 100, 1);
    tokio::time::sleep(QUIET).await;
    assert_eq!(
        on.sent(),
        [Sent::Size(100, 1), Sent::Size(100, 2), Sent::Size(100, 1)]
    );
}

/// Control codes are not the shell's first text: ConPTY writes its own before the program it
/// runs has started. With no text at all, the size is told again all the same, later.
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_that_shows_nothing_is_told_its_size_again_too() {
    let on = fixture(b"\x1b[?1004h\x1b[2J\x1b]0;app\x07\x1b[H").await;
    let view = on.view(on.container(ContainerSession::Shell)).await;
    on.resize(view, 100, 30);
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.sent(), [Sent::Size(100, 30)]);
    on.until_sent(&Sent::Size(100, 29)).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.sent().last(), Some(&Sent::Size(100, 30)));
    assert_eq!(on.sent().len(), 3);
}

/// What a person types before the engine's client has started is echoed by the server's
/// terminal: text, but not the program's. The opening is not over for it.
#[tokio::test(flavor = "multi_thread")]
async fn the_echo_of_what_is_typed_early_is_not_the_shell_s_first_text() {
    let on = fixture(b"").await;
    let session = on.container(ContainerSession::Shell);
    let view = on.view(session).await;
    on.core
        .write(session, b"ls\r".to_vec(), InputOrigin::View(view));
    tokio::time::sleep(QUIET).await;
    on.resize(view, 100, 30);
    on.until_sent(&Sent::Size(100, 29)).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.sent().last(), Some(&Sent::Size(100, 30)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_session_is_told_nothing_more() {
    let on = fixture(b"~ # ").await;
    let session = on.container(ContainerSession::Shell);
    let view = on.view(session).await;
    on.resize(view, 100, 30);
    on.until_sent(&Sent::Size(100, 29)).await;
    on.core.close(session);
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.sent(), [Sent::Size(100, 30), Sent::Size(100, 29)]);
}

/// SSH-396: a size that reaches `podman exec` between its first look at the terminal and the start
/// of its shell ends what passes sizes on, so none after it is taken either. It is told once, when
/// it surely runs, and nothing before.
#[tokio::test(flavor = "multi_thread")]
async fn a_podman_container_resized_as_it_opens_is_told_its_size_only_once_it_runs() {
    let on = fixture(b"~ # ").await;
    let view = on.view(on.podman()).await;
    on.resize(view, 100, 30);
    on.resize(view, 110, 40);
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.sent(), [Sent::Size(110, 40)]);
    // Once per opening: a later size is sent at once.
    on.resize(view, 90, 20);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(on.sent()[1..], [Sent::Size(90, 20)]);
}

/// The size a pane says while the server still starts the program: the terminal was asked for with
/// another, and `podman` may already be starting.
#[tokio::test(flavor = "multi_thread")]
async fn a_podman_container_resized_before_the_server_answers_is_told_its_size_once_it_runs() {
    let on = fixture(b"~ # ").await;
    let session = on.podman();
    let (view, seen) = on.attach(session);
    soon("the program asked for", || on.asked.load(Ordering::SeqCst)).await;
    on.resize(view, 100, 30);
    soon("connected", || {
        *seen.state.lock().unwrap() == Some(SessionState::Connected)
    })
    .await;
    // What is typed meanwhile goes at once, and first.
    on.core
        .write(session, b"ls\r".to_vec(), InputOrigin::View(view));
    tokio::time::sleep(QUIET).await;
    let typed = Sent::Typed("ls\r".into());
    assert_eq!(on.sent().first(), Some(&typed));
    on.until_sent(&Sent::Size(100, 30)).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.sent(), [typed, Sent::Size(100, 30)]);
}

/// On a slow server `podman` may take longer to start than any wait, and what is typed meanwhile
/// is echoed by the server's terminal, not by the shell. The size waits for the shell's own text.
#[tokio::test(flavor = "multi_thread")]
async fn a_podman_container_typed_into_before_it_starts_is_told_its_size_when_it_shows_a_prompt() {
    let on = fixture(b"").await;
    let session = on.podman();
    let view = on.view(session).await;
    on.resize(view, 100, 30);
    let type_line = |line: &str| {
        on.core.write(session, line.into(), InputOrigin::View(view));
    };
    type_line("ls /\r");
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert_eq!(on.sent(), [Sent::Typed("ls /\r".into())]);
    // The server echoes what it is sent, so this stands for the shell's prompt and its own echo.
    *on.echoes.lock().unwrap() = b"/ # ls /\r\nbin\r\n/ # ".to_vec();
    type_line("\r");
    on.until_sent(&Sent::Size(100, 30)).await;
}
