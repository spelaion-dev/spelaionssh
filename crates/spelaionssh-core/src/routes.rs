//! A server's connections, shared by everything that needs a session channel on it (ADR-003,
//! ADR-021).
//!
//! Each saved connection has one task of its own (a route actor) that owns its connections
//! and handles one request at a time: two sessions opened together share one login, and a
//! question asked of the person holds the others back until it is answered. A channel goes
//! to the first connection with a free slot. When the server refuses one more on every
//! connection, the person who asked is asked before a second connection opens (the app's
//! own work never asks, and gets the refusal). A connection closes when its last channel
//! does; nothing reopens it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use spelaion_transport::{
    Connection, ConnectionState, Interaction, KnownHosts, RouteSpec, RouteStage, SessionChannel,
    TransportError,
};
use spelaionssh_config::{ConnectionKey, ResolvedConnection};
use tokio::sync::{mpsc, oneshot};

/// Who wants a session channel. Only a person is asked before a second connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asker {
    /// Something the person started: a terminal, the explorer, a command they run.
    Person,
    /// Something the app does on its own: a list of containers, following the shell's
    /// folder, a check. It reports the limit and tries again only when the person acts.
    App,
    /// An agent's call (ADR-011, ADR-021): never asks, like the app's own work; and the
    /// connection it used is kept for `keep` after its last channel ends, so the next call
    /// does not log in again.
    Agent { keep: std::time::Duration },
}

/// A session channel, on connection `number` of its route.
pub(crate) struct Opened {
    pub(crate) channel: SessionChannel,
    pub(crate) connection: Connection,
    /// Which connection of its route it is on: 1 for the first; a second one opened after
    /// asking is 2.
    pub(crate) number: u32,
    /// Tells the route when the channel is gone. Drop it after the channel.
    pub(crate) lease: Lease,
}

/// Why no session channel was opened.
#[derive(Debug)]
pub(crate) enum Unavailable {
    /// Connecting or opening the channel failed.
    Failed(TransportError),
    /// Every connection of the route is full, and no second one was opened: the person said
    /// no, or it was the app's own work, which never asks.
    Refused(Refusal),
}

/// What a server said when it refused one more session: its hop (0-based) and host, how many
/// sessions the connection had open, and the transport's message.
#[derive(Debug, Clone)]
pub(crate) struct Refusal {
    pub(crate) hop: usize,
    pub(crate) host: String,
    pub(crate) open: usize,
    pub(crate) message: String,
}

/// Held with a channel: dropping it tells the route actor the channel is gone, and the
/// connection closes if it was its last.
pub(crate) struct Lease {
    number: u32,
    /// A hold of the connection with no session channel (a forward's, SSH-67).
    hold: bool,
    route: mpsc::UnboundedSender<Request>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.route.send(Request::Released {
            number: self.number,
            hold: self.hold,
        });
    }
}

/// A connection held open with no session channel (SSH-67): what a forward's `direct-tcpip`
/// channels and remote listeners go on. The connection stays while it is held or has a
/// session channel. Drop the lease to let it go.
pub(crate) struct Held {
    pub(crate) connection: Connection,
    pub(crate) lease: Lease,
}

/// The route actors of every saved connection used in this run. Cloning it gives another
/// handle to the same ones.
#[derive(Clone)]
pub(crate) struct Routes {
    known_hosts: KnownHosts,
    actors: Arc<Mutex<HashMap<ConnectionKey, mpsc::UnboundedSender<Request>>>>,
}

impl Routes {
    pub(crate) fn new(known_hosts: KnownHosts) -> Self {
        Self {
            known_hosts,
            actors: Arc::default(),
        }
    }

    /// The `known_hosts` every connection's keys are checked against: also a Telnet stream's
    /// route.
    pub(crate) fn known_hosts(&self) -> &KnownHosts {
        &self.known_hosts
    }

    /// A session channel on `connection`'s server, for `asker`. If a connection must open, it
    /// opens with `route` (its secrets read by the caller), dropped once the request is
    /// answered. Connecting goes through `interaction`, which is also asked before a second
    /// connection; each part of a route that starts is sent to `stages`. Dropping the future
    /// abandons the request, and a connection still being opened for it is abandoned too.
    pub(crate) async fn session(
        &self,
        connection: &ResolvedConnection,
        route: RouteSpec,
        asker: Asker,
        interaction: Arc<dyn Interaction>,
        stages: Option<mpsc::UnboundedSender<RouteStage>>,
        log: Option<TransportLog>,
    ) -> Result<Opened, Unavailable> {
        let (reply, answer) = oneshot::channel();
        let wanted = Wanted {
            connection: connection.clone(),
            route,
            asker,
            interaction,
            stages,
            log,
        };
        let request = Request::Session {
            wanted: Box::new(wanted),
            reply,
        };
        self.actor(&connection.key).send(request).map_err(|_| {
            Unavailable::Failed(TransportError::Other("the core is closing".into()))
        })?;
        answer.await.unwrap_or_else(|_| {
            Err(Unavailable::Failed(TransportError::Other(
                "the core is closing".into(),
            )))
        })
    }

    /// Holds `connection`'s route open with no session channel (a forward's, SSH-67),
    /// connecting with `route` when it has no connection. Abandoned with the request.
    pub(crate) async fn hold(
        &self,
        connection: &ResolvedConnection,
        route: RouteSpec,
        asker: Asker,
        interaction: Arc<dyn Interaction>,
    ) -> Result<Held, Unavailable> {
        let (reply, answer) = oneshot::channel();
        let wanted = Wanted {
            connection: connection.clone(),
            route,
            asker,
            interaction,
            stages: None,
            log: None,
        };
        let request = Request::Hold {
            wanted: Box::new(wanted),
            reply,
        };
        self.actor(&connection.key).send(request).map_err(|_| {
            Unavailable::Failed(TransportError::Other("the core is closing".into()))
        })?;
        answer.await.unwrap_or_else(|_| {
            Err(Unavailable::Failed(TransportError::Other(
                "the core is closing".into(),
            )))
        })
    }

    fn actor(&self, key: &ConnectionKey) -> mpsc::UnboundedSender<Request> {
        let mut actors = self
            .actors
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        actors
            .entry(key.clone())
            .or_insert_with(|| {
                let (sender, requests) = mpsc::unbounded_channel();
                tokio::spawn(
                    RouteActor {
                        known_hosts: self.known_hosts.clone(),
                        connections: Vec::new(),
                        myself: sender.downgrade(),
                    }
                    .run(requests),
                );
                sender
            })
            .clone()
    }
}

enum Request {
    Session {
        wanted: Box<Wanted>,
        reply: oneshot::Sender<Result<Opened, Unavailable>>,
    },
    Hold {
        wanted: Box<Wanted>,
        reply: oneshot::Sender<Result<Held, Unavailable>>,
    },
    Released {
        number: u32,
        hold: bool,
    },
    /// A connection kept for agents has been idle for its time: closed unless a channel was
    /// opened on it since (`generation` moved on).
    Idle {
        number: u32,
        generation: u64,
    },
}

struct Wanted {
    connection: ResolvedConnection,
    /// The route to connect with, its secrets read.
    route: RouteSpec,
    asker: Asker,
    interaction: Arc<dyn Interaction>,
    stages: Option<mpsc::UnboundedSender<RouteStage>>,
    /// Told what each hop does when a connection is opened for it (the connection log).
    log: Option<TransportLog>,
}

/// Where the transport tells what a connection does (TERM-12).
pub(crate) type TransportLog = Arc<dyn Fn(spelaion_transport::LogEvent) + Send + Sync>;

/// One connection of a route.
struct Pooled {
    number: u32,
    connection: Connection,
    /// What it was opened for: a request whose configuration has changed since gets a
    /// connection of its own.
    resolved: ResolvedConnection,
    /// What the server refused once, with how many session channels it had open then. It is
    /// this connection's, and is not written anywhere.
    limit: Option<Refusal>,
    /// How long it stays open once idle, when an agent used it; `None`: it closes with its
    /// last channel.
    keep: Option<std::time::Duration>,
    /// Counts the channels opened on it: an idle close scheduled before the latest one is void.
    generation: u64,
    /// How many hold it open with no session channel (forwards).
    holds: usize,
}

impl Pooled {
    fn serves(&self, connection: &ResolvedConnection) -> bool {
        self.connection.state() == ConnectionState::Up && same_route(&self.resolved, connection)
    }

    fn full(&self) -> bool {
        self.limit
            .as_ref()
            .is_some_and(|refusal| self.connection.sessions_open() >= refusal.open)
    }
}

/// Whether two resolutions of a connection reach the server the same way.
fn same_route(one: &ResolvedConnection, other: &ResolvedConnection) -> bool {
    one.endpoint == other.endpoint
        && one.route == other.route
        && one.network == other.network
        && one.knock == other.knock
        // Its keys were checked against these: other trusted entries get their own connection.
        && one.team_known_hosts == other.team_known_hosts
}

struct RouteActor {
    known_hosts: KnownHosts,
    connections: Vec<Pooled>,
    /// For the leases it hands out. Weak: the actor ends once the core drops its sender.
    myself: mpsc::WeakUnboundedSender<Request>,
}

impl RouteActor {
    async fn run(mut self, mut requests: mpsc::UnboundedReceiver<Request>) {
        while let Some(request) = requests.recv().await {
            match request {
                Request::Session { wanted, mut reply } => {
                    let opened = tokio::select! {
                        opened = self.open(&wanted) => opened,
                        // Whoever asked has gone: what was being done for it is abandoned.
                        () = reply.closed() => continue,
                    };
                    // If whoever asked has gone just now, the channel is dropped, and then
                    // its lease, which comes back here as released.
                    let _ = reply.send(opened);
                }
                Request::Hold { wanted, mut reply } => {
                    let held = tokio::select! {
                        held = self.hold(&wanted) => held,
                        () = reply.closed() => continue,
                    };
                    let _ = reply.send(held);
                }
                Request::Released { number, hold } => self.released(number, hold).await,
                Request::Idle { number, generation } => self.idle(number, generation).await,
            }
        }
        for pooled in self.connections.drain(..) {
            pooled.connection.close().await;
        }
    }

    /// A channel for `wanted`: on the first connection with a free slot, on the first
    /// connection if there is none, or on a second one if the person says so.
    async fn open(&mut self, wanted: &Wanted) -> Result<Opened, Unavailable> {
        // Connections that went down are gone: their sessions find out from them.
        self.connections
            .retain(|pooled| pooled.connection.state() == ConnectionState::Up);
        let mut refusal = None;
        for index in 0..self.connections.len() {
            let pooled = &mut self.connections[index];
            if !pooled.serves(&wanted.connection) {
                continue;
            }
            if pooled.full() {
                refusal = pooled
                    .limit
                    .as_ref()
                    .map(|refusal| (refusal.clone(), index));
                continue;
            }
            match pooled.connection.open_session().await {
                Ok(channel) => return Ok(self.opened(index, channel, wanted.asker)),
                Err(
                    ref error @ TransportError::SessionRefused {
                        hop,
                        ref host,
                        open,
                        ..
                    },
                ) => {
                    let refused = Refusal {
                        hop,
                        host: host.clone(),
                        open,
                        message: error.to_string(),
                    };
                    pooled.limit = Some(refused.clone());
                    refusal = Some((refused, index));
                }
                // Down meanwhile: the next one, or a new connection.
                Err(_) if pooled.connection.state() != ConnectionState::Up => {}
                Err(error) => return Err(Unavailable::Failed(error)),
            }
        }
        // Every connection of the route is full: a second one only if the person says so.
        // With none (or none still up), the first one opens without asking.
        if let Some((refused, index)) = refusal {
            let asked = match wanted.asker {
                Asker::App | Asker::Agent { .. } => false,
                Asker::Person => {
                    let request = self.connections[index]
                        .connection
                        .another_connection(refused.open);
                    wanted
                        .interaction
                        .confirm_another_connection(&request)
                        .await
                }
            };
            if !asked {
                return Err(Unavailable::Refused(refused));
            }
        }
        let connection = self.connect(wanted).await?;
        let channel = connection.open_session().await.map_err(Unavailable::Failed);
        let number = self.free_number();
        self.connections.push(Pooled {
            number,
            connection,
            resolved: wanted.connection.clone(),
            limit: None,
            keep: None,
            generation: 0,
            holds: 0,
        });
        let index = self.connections.len() - 1;
        match channel {
            Ok(channel) => Ok(self.opened(index, channel, wanted.asker)),
            Err(error) => {
                // Opened for this channel alone: it goes with it.
                let pooled = self.connections.remove(index);
                pooled.connection.close().await;
                Err(error)
            }
        }
    }

    /// Opens a connection of the route. Every hop and every host key is checked again.
    async fn connect(&self, wanted: &Wanted) -> Result<Connection, Unavailable> {
        let stages = wanted.stages.clone();
        let observer = move |stage: RouteStage| {
            if let Some(stages) = &stages {
                let _ = stages.send(stage);
            }
        };
        let log = wanted.log.clone();
        spelaion_transport::connect_logged(
            &wanted.route,
            &crate::route::known_hosts_for(&self.known_hosts, &wanted.connection),
            wanted.interaction.clone(),
            observer,
            move |event| {
                if let Some(log) = &log {
                    log(event);
                }
            },
        )
        .await
        .map_err(Unavailable::Failed)
    }

    fn opened(&mut self, index: usize, channel: SessionChannel, asker: Asker) -> Opened {
        let pooled = &mut self.connections[index];
        pooled.generation += 1;
        if let Asker::Agent { keep } = asker {
            pooled.keep = Some(pooled.keep.map_or(keep, |kept| kept.max(keep)));
        }
        let pooled = &self.connections[index];
        Opened {
            channel,
            connection: pooled.connection.clone(),
            number: pooled.number,
            lease: Lease {
                number: pooled.number,
                hold: false,
                route: self
                    .myself
                    .upgrade()
                    .expect("the actor runs while the core holds its sender"),
            },
        }
    }

    /// The lowest number no connection of the route has.
    fn free_number(&self) -> u32 {
        (1..)
            .find(|number| {
                self.connections
                    .iter()
                    .all(|pooled| pooled.number != *number)
            })
            .expect("fewer connections than numbers")
    }

    /// A hold of a connection for `wanted`, with no session channel: on the first connection
    /// of the route that is up (a hold takes no session slot), or on a new one.
    async fn hold(&mut self, wanted: &Wanted) -> Result<Held, Unavailable> {
        self.connections
            .retain(|pooled| pooled.connection.state() == ConnectionState::Up);
        let index = match self
            .connections
            .iter()
            .position(|pooled| pooled.serves(&wanted.connection))
        {
            Some(index) => index,
            None => {
                let connection = self.connect(wanted).await?;
                let number = self.free_number();
                self.connections.push(Pooled {
                    number,
                    connection,
                    resolved: wanted.connection.clone(),
                    limit: None,
                    keep: None,
                    generation: 0,
                    holds: 0,
                });
                self.connections.len() - 1
            }
        };
        let pooled = &mut self.connections[index];
        pooled.holds += 1;
        Ok(Held {
            connection: pooled.connection.clone(),
            lease: Lease {
                number: pooled.number,
                hold: true,
                route: self
                    .myself
                    .upgrade()
                    .expect("the actor runs while the core holds its sender"),
            },
        })
    }

    /// A channel, or a hold, on connection `number` is gone: if it was the last of both, the
    /// connection closes.
    async fn released(&mut self, number: u32, hold: bool) {
        let Some(index) = self
            .connections
            .iter()
            .position(|pooled| pooled.number == number)
        else {
            return;
        };
        let pooled = &mut self.connections[index];
        if hold {
            pooled.holds = pooled.holds.saturating_sub(1);
        }
        let pooled = &self.connections[index];
        if pooled.connection.state() != ConnectionState::Up {
            let pooled = self.connections.remove(index);
            pooled.connection.close().await;
        } else if pooled.connection.sessions_open() == 0 && pooled.holds == 0 {
            match (pooled.keep, self.myself.upgrade()) {
                // Used by an agent: kept for its idle time, then closed unless used again.
                (Some(keep), Some(route)) => {
                    let generation = pooled.generation;
                    tokio::spawn(async move {
                        tokio::time::sleep(keep).await;
                        let _ = route.send(Request::Idle { number, generation });
                    });
                }
                (None, _) | (_, None) => {
                    let pooled = self.connections.remove(index);
                    pooled.connection.close().await;
                }
            }
        }
    }

    /// A kept connection's idle time is over: it closes if nothing was opened on it since and
    /// nothing is open or held on it now. A running command is never cut, nor a forward.
    async fn idle(&mut self, number: u32, generation: u64) {
        let Some(index) = self
            .connections
            .iter()
            .position(|pooled| pooled.number == number)
        else {
            return;
        };
        let pooled = &self.connections[index];
        if pooled.generation == generation
            && pooled.connection.sessions_open() == 0
            && pooled.holds == 0
        {
            let pooled = self.connections.remove(index);
            pooled.connection.close().await;
        }
    }
}

/// Against `testing/docker` (its README): the target, and the same server allowing one
/// session per connection. Without their variables the tests say they were skipped.
#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use async_trait::async_trait;
    use spelaion_transport::{AnotherConnection, HostInfo, Secret, SecretRequest};
    use spelaionssh_config::{Config, ConnectionId};
    use spelaionssh_testing as env;

    use super::*;
    use crate::route::{self, Plan, RouteSecrets};

    const LIMIT: Duration = Duration::from_secs(20);

    /// Answers the question of a second connection with `yes`, and keeps what it was asked.
    struct Person {
        yes: bool,
        asked: Mutex<Vec<AnotherConnection>>,
    }

    impl Person {
        fn answering(yes: bool) -> Arc<Self> {
            Arc::new(Self {
                yes,
                asked: Mutex::new(Vec::new()),
            })
        }

        fn asked(&self) -> Vec<AnotherConnection> {
            self.asked.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl Interaction for Person {
        async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
            false
        }

        async fn ask_secret(&self, _request: &SecretRequest) -> Option<Secret> {
            None
        }

        async fn confirm_another_connection(&self, request: &AnotherConnection) -> bool {
            self.asked.lock().unwrap().push(request.clone());
            self.yes
        }
    }

    /// The routes of a core whose `known_hosts` holds the target's key at the address in
    /// `variable`, and the resolved connection to it, logging in with testing/docker's key.
    struct Server {
        routes: Routes,
        connection: ResolvedConnection,
        _dir: tempfile::TempDir,
    }

    fn server(variable: &str) -> Option<Server> {
        let address = env::address(variable)?;
        let keys = env::keys()?;
        let (host, port) = address.rsplit_once(':').expect("host:port");
        let dir = tempfile::tempdir().expect("a temporary folder");
        let servers = dir.path().join("servers");
        std::fs::create_dir_all(&servers).expect("a folder");
        let identity = keys.join("id_ed25519");
        let file = format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\n",
            env::SSH_USER,
            identity.display()
        );
        std::fs::write(servers.join("server.toml"), file).expect("the server's file");
        let known_hosts = dir.path().join("known_hosts");
        let line = format!("[{host}]:{port} {}\n", host_key(&keys));
        std::fs::write(&known_hosts, line).expect("known_hosts");
        let config = Config::load(dir.path(), &[]);
        let connection = config
            .resolve(&ConnectionKey::personal(ConnectionId::new("server")))
            .expect("the server resolves");
        Some(Server {
            routes: Routes::new(KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: known_hosts,
            }),
            connection,
            _dir: dir,
        })
    }

    fn host_key(keys: &Path) -> String {
        let path = keys.join("hostkeys/target/ssh_host_ed25519_key.pub");
        let text = std::fs::read_to_string(path).expect("the target's host key");
        let mut fields = text.split_whitespace();
        format!("{} {}", fields.next().unwrap(), fields.next().unwrap())
    }

    impl Server {
        async fn session(&self, asker: Asker, person: &Arc<Person>) -> Result<Opened, Unavailable> {
            let interaction: Arc<dyn Interaction> = person.clone();
            let no_secrets = RouteSecrets {
                proxy: None,
                hops: Vec::new(),
                server: None,
            };
            let Plan::Connection { route } = route::plan(&self.connection, no_secrets) else {
                panic!("an SSH server");
            };
            let request =
                self.routes
                    .session(&self.connection, route, asker, interaction, None, None);
            tokio::time::timeout(LIMIT, request)
                .await
                .expect("an answer in time")
        }

        async fn channel(&self, person: &Arc<Person>) -> Opened {
            match self.session(Asker::Person, person).await {
                Ok(opened) => opened,
                Err(unavailable) => panic!("no channel: {unavailable:?}"),
            }
        }
    }

    /// The channel goes, then its lease.
    async fn release(opened: Opened) {
        opened.channel.close().await;
        drop(opened.lease);
    }

    async fn closes(connection: &Connection) {
        let ended = tokio::time::timeout(LIMIT, connection.ended())
            .await
            .expect("the connection closed in time");
        assert_eq!(ended, ConnectionState::Closed);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_connection_serves_every_session_while_the_server_allows_it() {
        let Some(server) = server(env::SSH_TARGET) else {
            return;
        };
        let person = Person::answering(true);
        let one = server.channel(&person).await;
        let two = server.channel(&person).await;
        assert_eq!((one.number, two.number), (1, 1));
        assert_eq!(one.connection.sessions_open(), 2);
        assert!(person.asked().is_empty());
        // The connection stays while a channel is on it, and closes with the last.
        let connection = one.connection.clone();
        release(one).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(connection.state(), ConnectionState::Up);
        release(two).await;
        closes(&connection).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_full_server_asks_the_person_and_opens_a_second_connection_only_on_yes() {
        let Some(server) = server(env::SSH_ONE_SESSION) else {
            return;
        };
        let nobody = Person::answering(true);
        let first = server.channel(&nobody).await;
        assert_eq!(first.number, 1);
        assert!(
            nobody.asked().is_empty(),
            "the first connection opens unasked"
        );

        // The app's own work never asks: it gets the refusal, and no connection opens.
        let app = Person::answering(true);
        let Err(Unavailable::Refused(refused)) = server.session(Asker::App, &app).await else {
            panic!("the app's request was not refused");
        };
        let message = refused.message;
        assert_eq!(refused.open, 1);
        assert!(message.contains("refused one more session"), "{message}");
        assert!(message.contains("with 1 open"), "{message}");
        assert!(app.asked().is_empty());

        // The person says no: the refusal, and nothing else opens.
        let no = Person::answering(false);
        let Err(Unavailable::Refused(refused)) = server.session(Asker::Person, &no).await else {
            panic!("a no opened something");
        };
        let message = refused.message;
        assert!(message.contains("refused one more session"), "{message}");
        let asked = no.asked();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].limit, 1);
        assert_eq!(asked[0].user, env::SSH_USER);

        // Yes: a second connection, logged in again.
        let yes = Person::answering(true);
        let second = server.channel(&yes).await;
        assert_eq!(second.number, 2);
        assert_eq!(yes.asked().len(), 1);

        // It closes with its last channel; the first goes on.
        let second_connection = second.connection.clone();
        release(second).await;
        closes(&second_connection).await;
        assert_eq!(first.connection.state(), ConnectionState::Up);

        // The answer was for that request alone: the next one asks again, and gets the
        // number that is free again.
        let again = Person::answering(true);
        let third = server.channel(&again).await;
        assert_eq!(again.asked().len(), 1);
        assert_eq!(third.number, 2);

        // One connection going down does not take the other.
        first.connection.close().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(third.connection.state(), ConnectionState::Up);
        release(third).await;
        release(first).await;
    }
}
