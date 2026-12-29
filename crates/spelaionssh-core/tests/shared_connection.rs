//! What a server's shared connection may and may not do to the requests that share it, against
//! an SSH server of this file's own, so these tests run everywhere.
//!
//! A server that leaves the opening of a channel unanswered (SSH-335): whoever asked gets an
//! error that says so, the route's other requests are served, and nothing logs in again.
//!
//! A server that leaves what a channel asks unanswered (SSH-337): a server that does not say
//! whether it has SFTP is not taken for one without it, and a session opens in the home
//! directory when the question about its start directory gets no answer.
//!
//! A server whose legacy algorithms the person turned off (SSH-336): the connection made with
//! them serves nothing new.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Pty};
use spelaionssh_config::{AGENTS_FILE, ConnectionId};
use spelaionssh_core::agents::{CommandLimits, CommandOutput};
use spelaionssh_core::approval::Withdrawal;
use spelaionssh_core::files::FilesError;
use spelaionssh_core::{
    Config, ConnectionKey, Core, CoreEvent, KnownHosts, NonInteractive, SessionNotice,
    SessionState, StartDirectoryProblem, TerminalSize,
};
use spelaionssh_store::{FILE_NAME, Store};
use tokio::sync::watch;

/// How long a wait that must end may take: far longer than the server's `connect_timeout`.
const LIMIT: Duration = Duration::from_secs(30);

/// What the server did, and what it must do next. One for every connection to it.
#[derive(Default)]
struct Seen {
    logins: AtomicUsize,
    /// How many more openings it leaves unanswered.
    silent: AtomicUsize,
    /// The openings it left unanswered.
    unanswered: Mutex<Vec<(Channel<Msg>, ChannelOpenHandle)>>,
    /// Whether it leaves the commands it is asked for unanswered.
    silent_commands: AtomicBool,
    /// The commands it was asked for.
    ran: Mutex<Vec<String>>,
    /// How many channels the client closed, and how many connections ended.
    closed: watch::Sender<usize>,
    ended: watch::Sender<usize>,
}

struct Ssh(Arc<Seen>);

impl russh::server::Handler for Ssh {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        _user: &str,
        _key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.0.logins.fetch_add(1, Ordering::SeqCst);
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let silent = self
            .0
            .silent
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        if silent {
            self.0.unanswered.lock().unwrap().push((channel, reply));
        } else {
            reply.accept().await;
        }
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(command).into_owned();
        self.0.ran.lock().unwrap().push(command);
        if self.0.silent_commands.load(Ordering::SeqCst) {
            return Ok(());
        }
        session.channel_success(channel)?;
        session.exit_status_request(channel, 0)?;
        session.close(channel)
    }

    /// Never answered.
    async fn subsystem_request(
        &mut self,
        _channel: ChannelId,
        _name: &str,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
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

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)
    }

    async fn channel_close(
        &mut self,
        _channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.0.closed.send_modify(|closed| *closed += 1);
        Ok(())
    }
}

struct Fixture {
    core: Core,
    store: Store,
    seen: Arc<Seen>,
    dir: spelaionssh_testing::Folder,
    port: u16,
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The server's file, `extra` added to it.
fn write_server(root: &Path, port: u16, extra: &str) {
    write(
        root,
        "servers/web.toml",
        &format!(
            "schema_version = 1\nname = \"Web\"\nhost = \"127.0.0.1\"\nport = {port}\n\
             user = \"u\"\nauth = [\"key\"]\nidentity_file = '{}'\n{extra}\n",
            root.join("id_ed25519").display()
        ),
    );
}

/// The person's server `web`, where agents may run commands: an agent's connection stays up
/// between its calls, which is what makes the next one share it.
async fn fixture(preferred: russh::Preferred, extra: &str) -> Fixture {
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        preferred,
        ..Default::default()
    });
    let seen = Arc::new(Seen::default());
    let server = seen.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (config, seen) = (config.clone(), server.clone());
            tokio::spawn(async move {
                if let Ok(session) =
                    russh::server::run_stream(config, socket, Ssh(seen.clone())).await
                {
                    let _ = session.await;
                }
                seen.ended.send_modify(|ended| *ended += 1);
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
    write_server(root, port, extra);
    write(
        root,
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"web\"\nrun_commands = true\n",
    );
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
    let store = Store::open(root.join("ssh").join(FILE_NAME)).await.unwrap();
    Fixture {
        core,
        store,
        seen,
        dir,
        port,
    }
}

impl Fixture {
    async fn run(&self, command: &str) -> Result<CommandOutput, String> {
        let call = self.core.agent_run_command(
            &self.store,
            "test-agent 1.0",
            ConnectionKey::personal(ConnectionId::new("web")),
            command,
            CommandLimits::default(),
            Withdrawal::never(),
        );
        tokio::time::timeout(LIMIT, call)
            .await
            .expect("the call is not left waiting")
            .map_err(|error| error.to_string())
    }

    fn logins(&self) -> usize {
        self.seen.logins.load(Ordering::SeqCst)
    }

    fn ran(&self) -> Vec<String> {
        self.seen.ran.lock().unwrap().clone()
    }
}

/// Waits until `counter` is `count` at least.
async fn reaches(counter: &watch::Sender<usize>, count: usize) {
    let mut counter = counter.subscribe();
    tokio::time::timeout(LIMIT, counter.wait_for(|counted| *counted >= count))
        .await
        .expect("in time")
        .expect("the server is up");
}

/// The route's time limit: the login counts against it too.
const SHORT: &str = "connect_timeout = 3";

fn not_answered(result: &Result<CommandOutput, String>) -> bool {
    matches!(result, Err(error) if error.contains("no response in 3 s"))
}

#[tokio::test]
async fn a_request_behind_an_unanswered_opening_gets_its_channel_on_the_same_connection() {
    let fixture = fixture(russh::Preferred::default(), SHORT).await;
    fixture.run("first").await.expect("the connection opens");

    fixture.seen.silent.store(1, Ordering::SeqCst);
    let (one, other) = tokio::join!(fixture.run("one"), fixture.run("other"));
    assert!(
        not_answered(&one) != not_answered(&other) && (one.is_ok() || other.is_ok()),
        "{one:?} {other:?}"
    );
    assert_eq!(fixture.ran().len(), 2, "what was not answered never ran");
    assert_eq!(fixture.logins(), 1);

    // Confirmed at last: that channel is closed, unused, and the connection goes on.
    let closed = *fixture.seen.closed.borrow();
    let (_channel, reply) = fixture.seen.unanswered.lock().unwrap().remove(0);
    reply.accept().await;
    reaches(&fixture.seen.closed, closed + 1).await;
    assert_eq!(fixture.ran().len(), 2);
    fixture.run("last").await.expect("the connection is usable");
    assert_eq!(fixture.logins(), 1);
}

#[tokio::test]
async fn every_request_to_a_server_that_never_answers_an_opening_gets_the_error() {
    let fixture = fixture(russh::Preferred::default(), SHORT).await;
    fixture.run("first").await.expect("the connection opens");

    fixture.seen.silent.store(usize::MAX, Ordering::SeqCst);
    let (one, other) = tokio::join!(fixture.run("one"), fixture.run("other"));
    assert!(
        not_answered(&one) && not_answered(&other),
        "{one:?} {other:?}"
    );
    assert_eq!(fixture.logins(), 1, "nothing connects again");
    assert_eq!(fixture.ran(), ["first"]);
}

/// Opened for that channel alone, the connection goes with it.
#[tokio::test]
async fn a_new_connection_whose_first_opening_is_unanswered_is_closed() {
    let fixture = fixture(russh::Preferred::default(), SHORT).await;
    fixture.seen.silent.store(usize::MAX, Ordering::SeqCst);
    let result = fixture.run("one").await;
    assert!(not_answered(&result), "{result:?}");
    reaches(&fixture.seen.ended, 1).await;
    assert_eq!(fixture.logins(), 1);
    assert!(fixture.ran().is_empty());
}

/// Falling back to commands and SCP is for a server that says it has no SFTP.
#[tokio::test]
async fn a_server_that_does_not_answer_for_sftp_is_not_taken_for_one_without_it() {
    let fixture = fixture(russh::Preferred::default(), SHORT).await;
    let key = ConnectionKey::personal(ConnectionId::new("web"));
    let opened = tokio::time::timeout(
        LIMIT,
        fixture.core.open_files(&key, Arc::new(NonInteractive)),
    )
    .await
    .expect("it ends at its limit");
    let Err(error) = opened else {
        panic!("nobody answered");
    };
    assert!(matches!(error, FilesError::Unavailable(_)), "{error:?}");
    assert!(error.to_string().contains("no response in 3 s"), "{error}");
    assert!(fixture.ran().is_empty(), "nothing else is tried");
}

#[tokio::test]
async fn a_session_opens_when_its_start_directory_gets_no_answer() {
    let extra = "[session]\nstart_directory = \"/srv\"";
    let fixture = fixture(russh::Preferred::default(), extra).await;
    fixture.seen.silent_commands.store(true, Ordering::SeqCst);
    let mut events = fixture.core.subscribe();
    let key = ConnectionKey::personal(ConnectionId::new("web"));
    let size = TerminalSize { cols: 80, rows: 24 };
    fixture
        .core
        .open(&key, size, Arc::new(NonInteractive))
        .await
        .expect("the server resolves");
    let mut said = Vec::new();
    tokio::time::timeout(LIMIT, async {
        loop {
            match events.recv().await.expect("the core is there") {
                CoreEvent::SessionNotices { notices, .. } => said = notices,
                CoreEvent::SessionChanged {
                    state: SessionState::Connected,
                    ..
                } => return,
                _ => {}
            }
        }
    })
    .await
    .expect("the question ends at its limit");
    assert_eq!(
        said,
        [SessionNotice::StartDirectoryNotUsed {
            directory: "/srv".into(),
            problem: StartDirectoryProblem::NoAnswer,
        }]
    );
}

/// ADR-019: a legacy algorithm is used only while the server's switch is on. The server here
/// speaks no other cipher, so whatever runs once the switch is off ran on a legacy one.
#[tokio::test]
async fn a_connection_made_with_legacy_algorithms_serves_nothing_once_they_are_turned_off() {
    let legacy_only = russh::Preferred {
        cipher: std::borrow::Cow::Borrowed(&[russh::cipher::AES_256_CBC]),
        ..Default::default()
    };
    let fixture = fixture(legacy_only, "legacy_algorithms = true").await;
    fixture.run("on").await.expect("the switch is on");

    write_server(fixture.dir.path(), fixture.port, "");
    fixture.core.reload(Config::load(fixture.dir.path(), &[]));
    let result = fixture.run("off").await;
    assert_eq!(fixture.ran(), ["on"], "{result:?}");
    let error = result.expect_err("nothing in common with the server");
    assert!(error.contains("legacy_algorithms = true"), "{error}");
}
