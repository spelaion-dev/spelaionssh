//! A server that keeps the connection up and leaves the opening of a session channel
//! unanswered (SSH-335): the opening ends at the route's time limit with an error that says so,
//! the connection stays usable, and a channel the server confirms once nobody waits for it is
//! closed. Against an SSH server of this test's own, which answers when the test says: no
//! testing/docker is needed.

use std::sync::Arc;
use std::time::Duration;

use russh::keys::PrivateKey;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId};
use spelaion_transport::{
    AuthMethod, ConnectOptions, Connection, ConnectionState, HopSpec, KnownHosts, NonInteractive,
    RouteSpec, Secret, TransportError, connect,
};
use tokio::sync::{mpsc, oneshot};

/// How long a wait that must end may take: far longer than [`SHORT`].
const LIMIT: Duration = Duration::from_secs(20);
/// The route's time limit where an opening must end at it. The login counts against it too.
const SHORT: Duration = Duration::from_secs(3);
/// The route's time limit where the test gives up on the opening itself.
const LONG: Duration = Duration::from_secs(600);

/// An opening that waits for the test to answer it.
struct Opening {
    channel: Channel<Msg>,
    reply: ChannelOpenHandle,
}

impl Opening {
    /// Confirms it. The server's side of the channel must be kept, or it would close it itself.
    async fn accept(self) -> Channel<Msg> {
        self.reply.accept().await;
        self.channel
    }
}

/// Lets anyone in, and hands every opening, and every channel the client closes, to the test.
struct Server {
    openings: mpsc::UnboundedSender<Opening>,
    closed: mpsc::UnboundedSender<ChannelId>,
}

impl russh::server::Handler for Server {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, _password: &str) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let _ = self.openings.send(Opening { channel, reply });
        Ok(())
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let _ = self.closed.send(channel);
        Ok(())
    }
}

/// A connection to a server of its own, and that server's side of it.
struct Pair {
    connection: Connection,
    openings: mpsc::UnboundedReceiver<Opening>,
    closed: mpsc::UnboundedReceiver<ChannelId>,
    /// Told when the server's side of the connection has ended.
    ended: oneshot::Receiver<()>,
    _dir: tempfile::TempDir,
}

impl Pair {
    async fn new(limit: Duration) -> Self {
        let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = tempfile::tempdir().unwrap();
        let known_hosts = dir.path().join("known_hosts");
        let public = host_key.public_key().to_openssh().unwrap();
        std::fs::write(&known_hosts, format!("[127.0.0.1]:{port} {public}\n")).unwrap();
        let config = Arc::new(russh::server::Config {
            keys: vec![host_key],
            ..Default::default()
        });
        let (opening, openings) = mpsc::unbounded_channel();
        let (close, closed) = mpsc::unbounded_channel();
        let (end, ended) = oneshot::channel();
        let handler = Server {
            openings: opening,
            closed: close,
        };
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            if let Ok(session) = russh::server::run_stream(config, socket, handler).await {
                let _ = session.await;
            }
            let _ = end.send(());
        });
        let route = RouteSpec {
            hops: vec![HopSpec {
                host: "127.0.0.1".into(),
                port,
                user: "someone".into(),
                auth: vec![AuthMethod::Password],
                identity_file: None,
                password: Some(Secret::new("anything")),
                command: None,
                certificate: None,
            }],
            options: ConnectOptions {
                connect_timeout: limit,
                ..Default::default()
            },
            ..Default::default()
        };
        let known = KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known_hosts),
            app_file: dir.path().join("app_known_hosts"),
        };
        let connection = tokio::time::timeout(
            LIMIT,
            connect(&route, &known, Arc::new(NonInteractive), |_| {}),
        )
        .await
        .expect("connects in time")
        .expect("connects");
        Self {
            connection,
            openings,
            closed,
            ended,
            _dir: dir,
        }
    }

    /// The next opening the server gets.
    async fn opening(&mut self) -> Opening {
        tokio::time::timeout(LIMIT, self.openings.recv())
            .await
            .expect("the opening reaches the server")
            .expect("the server is up")
    }

    /// Opens a session that the server leaves unanswered: the error, and the opening.
    async fn unanswered(&mut self) -> (TransportError, Opening) {
        let error = tokio::time::timeout(LIMIT, self.connection.open_session())
            .await
            .expect("the opening ends at its limit")
            .expect_err("nothing was opened");
        (error, self.opening().await)
    }

    /// The client closes `channel`, and nothing of it is left counted.
    async fn closes(&mut self, channel: &Channel<Msg>) {
        let closed = tokio::time::timeout(LIMIT, self.closed.recv())
            .await
            .expect("the late channel is closed");
        assert_eq!(closed, Some(channel.id()));
        assert_eq!(self.connection.sessions_open(), 0);
        assert_eq!(self.connection.state(), ConnectionState::Up);
    }
}

#[tokio::test]
async fn an_unanswered_opening_ends_at_the_limit_and_leaves_the_connection_usable() {
    let mut pair = Pair::new(SHORT).await;
    let (error, _held) = pair.unanswered().await;
    assert!(
        matches!(&error, TransportError::Timeout { hop: 0, host, after } if host == "127.0.0.1" && *after == SHORT),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "hop 1 (127.0.0.1): no response in 3 s");
    assert_eq!(pair.connection.state(), ConnectionState::Up);
    assert_eq!(pair.connection.sessions_open(), 0);

    // The server answers the next one: the connection carries it.
    let connection = pair.connection.clone();
    let (opened, _server_side) = tokio::join!(connection.open_session(), async {
        pair.opening().await.accept().await
    });
    let _channel = opened.expect("a channel on the same connection");
    assert_eq!(connection.sessions_open(), 1);
}

#[tokio::test]
async fn a_channel_confirmed_after_the_limit_is_closed() {
    let mut pair = Pair::new(SHORT).await;
    let (_, opening) = pair.unanswered().await;
    let late = opening.accept().await;
    pair.closes(&late).await;
}

/// The person closed what they were opening, before the server answered.
#[tokio::test]
async fn a_channel_confirmed_after_its_opening_was_abandoned_is_closed() {
    let mut pair = Pair::new(LONG).await;
    let connection = pair.connection.clone();
    let opening = tokio::select! {
        opened = connection.open_session() => panic!("nobody answered: {opened:?}"),
        opening = pair.opening() => opening,
    };
    let late = opening.accept().await;
    pair.closes(&late).await;
}

/// What waits for a late answer does not hold the connection.
#[tokio::test]
async fn a_dropped_connection_ends_with_an_opening_still_unanswered() {
    let mut pair = Pair::new(SHORT).await;
    let (_, _held) = pair.unanswered().await;
    let state = pair.connection.when_ended();
    drop(pair.connection);
    let ended = tokio::time::timeout(LIMIT, state)
        .await
        .expect("the connection ends");
    assert_eq!(ended, ConnectionState::Closed);
    tokio::time::timeout(LIMIT, pair.ended)
        .await
        .expect("the server sees it end")
        .expect("the server's side ended");
}
