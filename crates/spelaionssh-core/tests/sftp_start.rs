//! What a person is told when SFTP does not start, against an SSH server of this test's own that
//! answers the request for it in every way: it refuses it, closes the channel or the connection
//! before or after answering, or answers with something that is not SFTP. SCP is tried only for a
//! server that may have no SFTP: it refused it, or closed the channel without an answer, as some
//! do. A lost connection is said as one, nothing connects again, and nothing is asked twice.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::StatusCode;
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::files::{Files, FilesError, RemotePath};
use spelaionssh_core::transfers::{Job, TransferFailure, TransferState, WhenExists};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};

const LIMIT: Duration = Duration::from_secs(30);

/// What the server does when it is asked for its SFTP subsystem.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    /// It has it.
    Serves,
    /// It answers that it has not, as OpenSSH does.
    Refuses,
    /// It closes the channel and answers nothing.
    ClosesUnanswered,
    /// It ends the connection and answers nothing.
    LeavesUnanswered,
    /// It agrees, then closes the channel: a server whose SFTP program is missing, or stopped.
    AgreesThenCloses,
    /// It agrees, then ends the connection.
    AgreesThenLeaves,
    /// It agrees, and what it sends is a greeting from the account's startup files.
    AgreesThenGreets,
}

/// How often the server was asked for anything.
#[derive(Default)]
struct Seen {
    connections: AtomicUsize,
    sftp: AtomicUsize,
    commands: AtomicUsize,
}

impl Seen {
    fn counts(&self) -> (usize, usize, usize) {
        (
            self.connections.load(Ordering::SeqCst),
            self.sftp.load(Ordering::SeqCst),
            self.commands.load(Ordering::SeqCst),
        )
    }
}

/// An SFTP server with no file: it starts, and that is all these tests ask of it.
struct NoFiles;

impl russh_sftp::server::Handler for NoFiles {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::NoSuchFile
    }
}

struct Ssh {
    asked: Arc<Mutex<Asked>>,
    seen: Arc<Seen>,
    channel: Option<Channel<Msg>>,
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
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channel = Some(channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        _name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.seen.sftp.fetch_add(1, Ordering::SeqCst);
        let opened = self.channel.take().expect("a channel was opened");
        let asked = *self.asked.lock().unwrap();
        match asked {
            Asked::Serves => {
                session.channel_success(channel)?;
                russh_sftp::server::run(opened.into_stream(), NoFiles).await;
            }
            Asked::Refuses => session.channel_failure(channel)?,
            Asked::ClosesUnanswered => session.close(channel)?,
            Asked::LeavesUnanswered => return Err(russh::Error::Disconnect),
            Asked::AgreesThenCloses => {
                session.channel_success(channel)?;
                session.close(channel)?;
            }
            Asked::AgreesThenLeaves => {
                session.channel_success(channel)?;
                let handle = session.handle();
                tokio::spawn(async move {
                    // Once its answer has arrived.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let _ = handle
                        .disconnect(russh::Disconnect::ByApplication, String::new(), "".into())
                        .await;
                });
            }
            Asked::AgreesThenGreets => {
                session.channel_success(channel)?;
                session.data(channel, b"Welcome to this server\n".to_vec())?;
            }
        }
        Ok(())
    }

    /// A POSIX shell that has `scp`: a server that may have no SFTP is then used through it.
    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.seen.commands.fetch_add(1, Ordering::SeqCst);
        session.channel_success(channel)?;
        if command.starts_with(b"printf ") {
            session.data(channel, br"a\'b!c".to_vec())?;
        }
        session.exit_status_request(channel, 0)?;
        session.eof(channel)?;
        session.close(channel)
    }
}

/// A core whose one server is this test's own, `odd`.
struct Setup {
    core: Core,
    key: ConnectionKey,
    asked: Arc<Mutex<Asked>>,
    seen: Arc<Seen>,
    dir: tempfile::TempDir,
}

async fn setup(first: Asked) -> Setup {
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        auth_rejection_time: Duration::from_millis(10),
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..Default::default()
    });
    let asked = Arc::new(Mutex::new(first));
    let seen = Arc::new(Seen::default());
    let (served, counted) = (asked.clone(), seen.clone());
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            counted.connections.fetch_add(1, Ordering::SeqCst);
            let config = config.clone();
            let handler = Ssh {
                asked: served.clone(),
                seen: counted.clone(),
                channel: None,
            };
            tokio::spawn(async move {
                if let Ok(session) = russh::server::run_stream(config, socket, handler).await {
                    let _ = session.await;
                }
            });
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let identity = dir.path().join("id_ed25519");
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
    let public = host_key.public_key().to_openssh().unwrap();
    let public: Vec<&str> = public.split_whitespace().take(2).collect();
    let known = dir.path().join("known_hosts");
    std::fs::write(&known, format!("[127.0.0.1]:{port} {}\n", public.join(" "))).unwrap();
    std::fs::create_dir_all(dir.path().join("servers")).unwrap();
    std::fs::write(
        dir.path().join("servers/odd.toml"),
        format!(
            "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"spelaion\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n",
            identity.display()
        ),
    )
    .unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    Setup {
        core,
        key: ConnectionKey::personal(ConnectionId::new("odd")),
        asked,
        seen,
        dir,
    }
}

impl Setup {
    async fn open(&self) -> Result<Files, FilesError> {
        tokio::time::timeout(
            LIMIT,
            self.core.open_files(&self.key, Arc::new(NonInteractive)),
        )
        .await
        .expect("opened or refused in time")
    }

    /// What the person reads when the files do not open.
    async fn refused(&self) -> String {
        match self.open().await {
            Ok(files) => panic!(
                "opened, {} SFTP",
                if files.without_sftp_subsystem() {
                    "without"
                } else {
                    "with"
                }
            ),
            Err(error) => error.to_string(),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_refuses_sftp_or_closes_without_an_answer_is_used_through_scp() {
    for asked in [Asked::Refuses, Asked::ClosesUnanswered] {
        let setup = setup(asked).await;
        let files = setup
            .open()
            .await
            .unwrap_or_else(|error| panic!("{asked:?}: {error}"));
        assert!(files.without_sftp_subsystem(), "{asked:?}");
        let (_, sftp, commands) = setup.seen.counts();
        assert_eq!(sftp, 1, "{asked:?}");
        assert!(commands > 0, "{asked:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_lost_while_sftp_starts_is_said_as_one_and_scp_is_not_tried() {
    for asked in [Asked::LeavesUnanswered, Asked::AgreesThenLeaves] {
        let setup = setup(asked).await;
        assert_eq!(
            setup.refused().await,
            "the connection to odd was lost while SFTP was starting",
            "{asked:?}"
        );
        // Nothing connected again, asked again or tried commands.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(setup.seen.counts(), (1, 1, 0), "{asked:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_closed_once_sftp_was_agreed_says_so_and_scp_is_not_tried() {
    let setup = setup(Asked::AgreesThenCloses).await;
    assert_eq!(
        setup.refused().await,
        "odd closed the file channel while SFTP was starting; it may not have SFTP installed"
    );
    assert_eq!(setup.seen.counts(), (1, 1, 0));
}

/// The session ends here too, but the server closed nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_is_not_sftp_is_not_said_as_a_closed_channel() {
    let setup = setup(Asked::AgreesThenGreets).await;
    assert_eq!(
        setup.refused().await,
        "the server has no SFTP subsystem: what it answered is not SFTP"
    );
    assert_eq!(setup.seen.counts(), (1, 1, 0));
}

/// The server had SFTP when the explorer opened, so a transfer never says that it has none: it
/// says what ended, with its file.
#[tokio::test(flavor = "multi_thread")]
async fn a_transfer_whose_sftp_does_not_start_says_what_ended() {
    let path = "/srv/report.txt".to_owned();
    let server = "odd".to_owned();
    let closed = TransferFailure::ChannelClosed {
        path: path.clone(),
        server: server.clone(),
    };
    let lost = TransferFailure::ConnectionLost {
        path: path.clone(),
        server,
    };
    for (asked, expected) in [
        (Asked::ClosesUnanswered, &closed),
        (Asked::AgreesThenCloses, &closed),
        (Asked::LeavesUnanswered, &lost),
        (Asked::AgreesThenLeaves, &lost),
    ] {
        let setup = setup(Asked::Serves).await;
        let files = Arc::new(setup.open().await.unwrap_or_else(|error| panic!("{error}")));
        *setup.asked.lock().unwrap() = asked;
        let transfers = setup.core.transfers();
        let mut events = transfers.subscribe();
        let id = transfers.add(
            setup.key.clone(),
            files.clone(),
            Job::Download {
                remote: RemotePath::from(path.as_str()),
                local: setup.dir.path().join("report.txt"),
            },
            WhenExists::Replace,
        );
        let failure = tokio::time::timeout(LIMIT, async {
            loop {
                if let Some(TransferState::Failed { failure }) = transfers.state(id) {
                    return failure;
                }
                let _ = tokio::time::timeout(Duration::from_millis(200), events.recv()).await;
            }
        })
        .await
        .expect("it failed in time");
        assert_eq!(&failure, expected, "{asked:?}");
        assert_eq!(setup.seen.counts(), (1, 2, 0), "{asked:?}");
    }
}
