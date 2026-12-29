//! What is sent to a container's host when its session is closed (SSH-349), and when nothing
//! is: an SSH server of this file's own keeps every command it is asked to run, so these tests
//! run everywhere. `container_shell_ends.rs` has the real engines.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Handle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Pty};
use spelaionssh_config::ConnectionId;
use spelaionssh_core::containers::{ContainerEngine, ContainerSession, ContainerTarget};
use spelaionssh_core::{
    Config, ConnectionKey, Core, KnownHosts, NonInteractive, OutputBatch, SessionId, SessionState,
    TerminalSize, ViewGone, ViewSink,
};

const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
const LIMIT: Duration = Duration::from_secs(20);
/// Long enough for whatever was going to be sent to have come.
const QUIET: Duration = Duration::from_millis(1500);

/// The shell's command, up to its number, and the one that ends it.
const SHELL: &str = "docker exec -it app sh -c 'export SPELAION_SESSION=$1.$$.; if command -v \
     bash >/dev/null 2>&1; then exec bash; else exec sh; fi' sh ";
const END: &str = "docker exec app sh -c 'for p in /proc/[0-9]*; do n=${p#/proc/}; while IFS= \
     read -r l || [ -n \"$l\" ]; do case $l in *SPELAION_SESSION=$1.$n.*) kill -HUP $n && echo \
     ended; break;; esac; done 2>/dev/null <$p/environ; done' sh ";

/// How the server treats what is run without a terminal.
#[derive(Clone, Copy, PartialEq)]
enum Host {
    /// It answers at once.
    Answers,
    /// It never says anything to it.
    Silent,
    /// Nor to the shell's own command.
    SilentToAll,
    /// Its engine starts the shell only after it has been asked this many times to end it: a
    /// busy host, whose engine has the shell's command and has not run it yet.
    StartsLate(usize),
}

#[derive(Default)]
struct Kept {
    commands: Mutex<Vec<String>>,
    connections: AtomicUsize,
    /// How many times it was asked to end a shell.
    asked: AtomicUsize,
    /// The shells open, to end one as `exit` does.
    shells: Mutex<Vec<(Handle, ChannelId)>>,
}

struct Ssh {
    host: Host,
    kept: Arc<Kept>,
}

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
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(command).into_owned();
        let shell = command.contains(" -it ") || command.contains(" logs ");
        self.kept.commands.lock().unwrap().push(command);
        match (shell, self.host) {
            (_, Host::SilentToAll) | (false, Host::Silent) => Ok(()),
            (true, Host::Answers | Host::Silent | Host::StartsLate(_)) => {
                self.kept
                    .shells
                    .lock()
                    .unwrap()
                    .push((session.handle(), channel));
                session.channel_success(channel)?;
                session.data(channel, b"~ # ".to_vec())
            }
            (false, Host::Answers | Host::StartsLate(_)) => {
                session.channel_success(channel)?;
                let late = match self.host {
                    Host::StartsLate(times) => times,
                    Host::Answers | Host::Silent | Host::SilentToAll => 0,
                };
                let asked = self.kept.asked.fetch_add(1, Ordering::SeqCst);
                if asked >= late {
                    session.data(channel, b"ended\n".to_vec())?;
                }
                session.exit_status_request(channel, 0)?;
                session.close(channel)
            }
        }
    }
}

struct Fixture {
    core: Core,
    kept: Arc<Kept>,
    _dir: spelaionssh_testing::Folder,
}

async fn fixture(host: Host) -> Fixture {
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        ..Default::default()
    });
    let kept: Arc<Kept> = Arc::default();
    let keeps = kept.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            keeps.connections.fetch_add(1, Ordering::SeqCst);
            let handler = Ssh {
                host,
                kept: keeps.clone(),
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
        kept,
        _dir: dir,
    }
}

/// A view that keeps the session's last state.
#[derive(Default)]
struct Seen(Mutex<Option<SessionState>>);

struct Sink(Arc<Seen>);

impl ViewSink for Sink {
    fn output(&self, _batch: OutputBatch) -> Result<(), ViewGone> {
        Ok(())
    }
    fn screen(&self, _drawing: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
    fn state(&self, state: &SessionState) -> Result<(), ViewGone> {
        *self.0.0.lock().unwrap() = Some(state.clone());
        Ok(())
    }
}

async fn soon(what: &str, done: impl Fn() -> bool) {
    let since = Instant::now();
    while !done() {
        assert!(since.elapsed() < LIMIT, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

impl Fixture {
    fn start(&self, session: ContainerSession) -> (SessionId, Arc<Seen>) {
        let session = self
            .core
            .open_container(
                &ConnectionKey::personal(ConnectionId::new("web")),
                ContainerTarget {
                    engine: ContainerEngine::Docker,
                    name: "app".into(),
                    session,
                },
                SIZE,
                Arc::new(NonInteractive),
            )
            .expect("opens");
        let seen = Arc::new(Seen::default());
        let attached = self.core.attach(session, Arc::new(Sink(seen.clone())));
        attached.expect("the session is there");
        (session, seen)
    }

    async fn open(&self, session: ContainerSession) -> (SessionId, Arc<Seen>) {
        let (session, seen) = self.start(session);
        soon("connected", || {
            *seen.0.lock().unwrap() == Some(SessionState::Connected)
        })
        .await;
        (session, seen)
    }

    /// The numbers of the commands that start with `what`, in the order they came.
    fn numbers(&self, what: &str) -> Vec<u64> {
        let commands = self.kept.commands.lock().unwrap();
        let numbers = commands.iter().filter_map(|command| {
            let number = command.strip_prefix(what)?;
            Some(number.parse().unwrap_or_else(|_| panic!("{command}")))
        });
        numbers.collect()
    }

    fn commands(&self) -> usize {
        self.kept.commands.lock().unwrap().len()
    }

    fn connections(&self) -> usize {
        self.kept.connections.load(Ordering::SeqCst)
    }

    /// The shell that opened last ends by itself, as with `exit` or its container stopped.
    async fn ends_by_itself(&self, seen: &Seen) {
        let (handle, channel) = self.kept.shells.lock().unwrap().pop().expect("a shell");
        let _ = handle.exit_status_request(channel, 0).await;
        let _ = handle.close(channel).await;
        soon("disconnected", || {
            matches!(
                *seen.0.lock().unwrap(),
                Some(SessionState::Disconnected { .. })
            )
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_a_shell_ends_the_one_it_opened_on_its_own_connection() {
    let on = fixture(Host::Answers).await;
    let (first, _) = on.open(ContainerSession::Shell).await;
    let (_second, _) = on.open(ContainerSession::Shell).await;
    let shells = on.numbers(SHELL);
    assert_eq!(shells.len(), 2, "{:?}", on.kept.commands);
    assert_ne!(shells[0], shells[1]);
    assert_eq!(on.numbers(END), Vec::<u64>::new());

    on.core.close(first);
    soon("its ending", || !on.numbers(END).is_empty()).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.numbers(END), shells[..1], "its own, once");
    assert_eq!(on.connections(), 1);
}

/// The last session of a connection takes it along, but not before its shell was ended.
#[tokio::test(flavor = "multi_thread")]
async fn the_last_session_of_a_connection_ends_its_shell_too() {
    let on = fixture(Host::Answers).await;
    let (session, _) = on.open(ContainerSession::Shell).await;
    on.core.close(session);
    soon("its ending", || !on.numbers(END).is_empty()).await;
    assert_eq!(on.numbers(END), on.numbers(SHELL));
    assert_eq!(on.connections(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_sent_for_a_shell_that_ended_by_itself() {
    let on = fixture(Host::Answers).await;
    let (session, seen) = on.open(ContainerSession::Shell).await;
    on.ends_by_itself(&seen).await;
    let sent = on.commands();
    on.core.close(session);
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.commands(), sent, "{:?}", on.kept.commands);
    // Nor when the app quits, which has nothing to wait for.
    let since = Instant::now();
    on.core.end_container_shells(LIMIT).await;
    assert!(since.elapsed() < Duration::from_secs(1));
    assert_eq!(on.numbers(END), Vec::<u64>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_sent_for_followed_logs() {
    let on = fixture(Host::Answers).await;
    let (session, _) = on.open(ContainerSession::Logs).await;
    on.core.close(session);
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.commands(), 1, "{:?}", on.kept.commands);
}

/// What a lost shell left is not ended by closing the one that came after it.
#[tokio::test(flavor = "multi_thread")]
async fn each_life_of_a_session_has_its_own_number() {
    let on = fixture(Host::Answers).await;
    let (session, seen) = on.open(ContainerSession::Shell).await;
    on.ends_by_itself(&seen).await;
    on.core
        .reconnect(session, Arc::new(NonInteractive))
        .expect("reconnects");
    soon("two shells", || on.numbers(SHELL).len() == 2).await;
    soon("connected", || {
        *seen.0.lock().unwrap() == Some(SessionState::Connected)
    })
    .await;
    let shells = on.numbers(SHELL);
    assert_ne!(shells[0], shells[1]);
    on.core.close(session);
    soon("its ending", || !on.numbers(END).is_empty()).await;
    assert_eq!(on.numbers(END), shells[1..]);
}

/// Closed before the server has answered: the shell may have started all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_closed_as_it_opens_is_ended_too() {
    let on = fixture(Host::SilentToAll).await;
    let (session, _) = on.start(ContainerSession::Shell);
    soon("its command", || on.numbers(SHELL).len() == 1).await;
    on.core.close(session);
    soon("its ending", || !on.numbers(END).is_empty()).await;
    assert_eq!(on.numbers(END), on.numbers(SHELL));
}

/// The engine may start the shell after it was asked to end it, when the session is closed as it
/// opens: none found is no answer, and it is asked again until it ends one. Quitting waits for that.
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_the_engine_starts_late_is_asked_for_until_it_ends() {
    let on = fixture(Host::StartsLate(3)).await;
    let (session, _) = on.open(ContainerSession::Shell).await;
    on.core.close(session);
    on.core.end_container_shells(LIMIT).await;
    let shell = on.numbers(SHELL)[0];
    assert_eq!(on.numbers(END), [shell; 4]);
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.numbers(END).len(), 4, "asked again once it had ended");
    assert_eq!(on.connections(), 1);
}

/// One that never shows, whose engine never got to start it, is not asked for without end.
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_that_never_starts_is_given_up() {
    let on = fixture(Host::StartsLate(usize::MAX)).await;
    let (session, _) = on.open(ContainerSession::Shell).await;
    on.core.close(session);
    let since = Instant::now();
    on.core.end_container_shells(LIMIT).await;
    let took = since.elapsed();
    assert!(
        (Duration::from_secs(4)..Duration::from_secs(7)).contains(&took),
        "{took:?}"
    );
    let asked = on.numbers(END).len();
    assert!((5..=20).contains(&asked), "{asked}");
    tokio::time::sleep(QUIET).await;
    assert_eq!(on.numbers(END).len(), asked);
}

/// Installing an update closes every session itself, then waits: those being ended count.
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_whose_session_was_just_closed_is_waited_for_too() {
    let on = fixture(Host::Answers).await;
    for _ in 0..3 {
        on.open(ContainerSession::Shell).await;
    }
    for session in on.core.sessions() {
        on.core.close(session.session);
    }
    on.core.end_container_shells(LIMIT).await;
    assert_eq!(on.numbers(END).len(), 3, "{:?}", on.kept.commands);

    let on = fixture(Host::Silent).await;
    let (session, _) = on.open(ContainerSession::Shell).await;
    on.core.close(session);
    let limit = Duration::from_millis(700);
    let since = Instant::now();
    on.core.end_container_shells(limit).await;
    let took = since.elapsed();
    assert!(
        (limit..limit + Duration::from_millis(500)).contains(&took),
        "{took:?}"
    );
}

/// Neither closing a session nor quitting waits for a server that does not answer: quitting
/// has one limit for all its shells, whatever their number.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_does_not_answer_holds_nothing_up() {
    let on = fixture(Host::Silent).await;
    let mut sessions = Vec::new();
    for _ in 0..4 {
        sessions.push(on.open(ContainerSession::Shell).await.0);
    }
    let since = Instant::now();
    on.core.close(sessions[0]);
    soon("closed", || on.core.sessions().len() == 3).await;
    assert!(since.elapsed() < Duration::from_millis(500));

    let limit = Duration::from_millis(700);
    let since = Instant::now();
    on.core.end_container_shells(limit).await;
    let took = since.elapsed();
    assert!(
        (limit..limit + Duration::from_millis(500)).contains(&took),
        "{took:?}"
    );
    // Every one was asked for, at once.
    let (mut asked, mut shells) = (on.numbers(END), on.numbers(SHELL));
    asked.sort_unstable();
    shells.sort_unstable();
    assert_eq!(asked, shells);
}
