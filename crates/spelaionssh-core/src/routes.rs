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
//!
//! A password the person typed at a hop's prompt serves that hop on the entry's other
//! connections the person opens, while a connection it logged in is up (ADR-025): the actor
//! wraps the person's interaction with [`ServingTyped`] for a saved entry, never for a quick
//! connection, the app's own work or an agent, and ties each login to its connection's end.
//!
//! A server that names a tool of the person's to run before connecting (ADR-018, SSH-180) has
//! it run here, before each connection of its route opens, for something the person started
//! ([`BeforeRun`]): the explorer, a transfer, a forward. A route already up does not run it
//! again. The app's own work and an agent's call never open such a route.
//!
//! The program of the person's network profile (`[before]`, ADR-046) runs here too, after that
//! tool and only for what the person started: before the first connection of a route opens, not
//! while one that serves is up, so a second connection does not run it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use spelaion_transport::{
    AnotherConnection, Connection, ConnectionState, HostInfo, Interaction, KeyPassphraseAnswer,
    KnownHosts, PasswordAnswer, PasswordHop, RouteSpec, RouteStage, Secret, SecretRequest,
    SessionChannel, ToolBeforeConnecting, TransportError,
};
use spelaionssh_config::{ConnectionKey, ResolvedConnection};
use tokio::sync::{OnceCell, mpsc, oneshot};

use crate::before_connect::{Asked, ProfilePrograms, Ran, only_when_started};
use crate::route::with_secrets;
use crate::secrets::{KeychainInteraction, NotRead, SecretsReader};
use crate::server_figures::NoFigures;
use crate::server_figures::loan::{Borrowed, Loan};
use crate::typed::TypedPasswords;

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

/// Whether a server's tool that runs before connecting (ADR-018) runs when a connection of its
/// route must open for a request. A connection already up never runs it again. The program of the
/// person's network profile (ADR-046) runs with the first two, and only for [`Asker::Person`].
#[derive(Debug, Clone)]
pub(crate) enum BeforeRun {
    /// Something the person started: it runs, and a team folder's first ask goes to the person
    /// through the request's interaction, a yes kept in `personal`.
    Runs { personal: std::path::PathBuf },
    /// The person's terminal ran it just now, and showed it: not again for this request.
    Ran,
    /// The app's own work, or an agent's call: such a route is not opened for it.
    Never,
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

/// The route a request connects with, if a connection must open for it. A clone is of the same
/// request: its passwords are read once.
#[derive(Clone)]
pub(crate) enum RouteToOpen {
    /// With its passwords read, or to be asked.
    Ready(RouteSpec),
    /// Its passwords are read once what runs before connecting has ended well, by the route's
    /// actor: what gives them may need it (ADR-047).
    Unread(Arc<Unread>),
}

/// A route whose passwords are not read yet.
pub(crate) struct Unread {
    /// With no passwords.
    route: RouteSpec,
    reader: SecretsReader,
    /// The session's interaction, told where a password typed is remembered.
    remembering: Option<Arc<KeychainInteraction>>,
    read: OnceCell<RouteSpec>,
}

impl From<RouteSpec> for RouteToOpen {
    fn from(route: RouteSpec) -> Self {
        Self::Ready(route)
    }
}

impl RouteToOpen {
    /// `route`, which has no passwords: `reader` reads them.
    pub(crate) fn unread(
        route: RouteSpec,
        reader: SecretsReader,
        remembering: Option<Arc<KeychainInteraction>>,
    ) -> Self {
        Self::Unread(Arc::new(Unread {
            route,
            reader,
            remembering,
            read: OnceCell::new(),
        }))
    }

    /// With its passwords: `connection`'s, whose route it is.
    async fn read(&self, connection: &ResolvedConnection) -> Result<&RouteSpec, NotRead> {
        match self {
            Self::Ready(route) => Ok(route),
            Self::Unread(unread) => {
                let reading = || async {
                    let read = unread.reader.of(connection).await?;
                    if let Some(remembering) = &unread.remembering {
                        remembering.remembers_in(read.remember_in);
                    }
                    Ok(with_secrets(unread.route.clone(), read.secrets))
                };
                unread.read.get_or_try_init(reading).await
            }
        }
    }
}

/// Why no session channel was opened.
#[derive(Debug)]
pub(crate) enum Unavailable {
    /// Connecting or opening the channel failed.
    Failed(TransportError),
    /// Every connection of the route is full, and no second one was opened: the person said
    /// no, or it was the app's own work, which never asks.
    Refused(Refusal),
    /// What runs before connecting stopped the connection: the server's tool (ADR-018), or the
    /// program of the person's network profile (ADR-046).
    BeforeConnect(Box<crate::before_connect::Stopped>),
    /// The passwords of the route, read after that, were not.
    NotRead(NotRead),
    /// The core is closing: nothing more connects.
    Closing,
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
/// connection closes if it was its last. Until then the connection stays, even once the server
/// has closed the channel: its holder may still need the connection (a container session asks
/// its engine, on another channel, why its program ended).
pub(crate) struct Lease {
    /// The connection's [`Pooled::id`]: never another connection's, even one that took its
    /// number after it closed.
    connection: u64,
    /// A hold of the connection with no session channel (a forward's, SSH-67).
    hold: bool,
    /// The session the connection lends its figures.
    loan: Loan,
    route: mpsc::UnboundedSender<Request>,
}

impl Lease {
    /// `connection`, this lease's, for more session channels of its holder's own.
    pub(crate) fn own(&self, connection: &Connection) -> OwnConnection {
        OwnConnection {
            connection: connection.clone(),
            loan: self.loan.clone(),
        }
    }

    /// Where this channel's connection gives its figures a session channel.
    pub(crate) fn figures(&self) -> FiguresDoor {
        FiguresDoor {
            connection: self.connection,
            route: self.route.downgrade(),
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.route.send(Request::Released {
            connection: self.connection,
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

/// A session's own connection, for what it needs beside its channel: its start directory checked,
/// its container found. The session's lease holds the connection meanwhile.
pub(crate) struct OwnConnection {
    connection: Connection,
    loan: Loan,
}

impl OwnConnection {
    /// One more session channel, the figures' if the server has no other.
    pub(crate) async fn session(&self) -> Result<SessionChannel, TransportError> {
        match self.connection.open_session().await {
            Err(refused @ TransportError::SessionRefused { .. }) => {
                self.loan.instead(&self.connection).await.ok_or(refused)
            }
            opened => opened,
        }
    }
}

/// Where a session's connection gives its figures a session channel (ADR-041). Holding it keeps
/// nothing open.
#[derive(Clone)]
pub(crate) struct FiguresDoor {
    connection: u64,
    route: mpsc::WeakUnboundedSender<Request>,
}

/// A session channel lent to a connection's figures.
pub(crate) struct Lent {
    pub(crate) channel: SessionChannel,
    pub(crate) borrowed: Borrowed,
}

impl FiguresDoor {
    /// Which connection of its route it is: never another's, even one that opens later.
    pub(crate) fn connection(&self) -> u64 {
        self.connection
    }

    /// A session channel for the figures, on the connection they are of and no other: nothing
    /// is opened for them, nobody is asked, and the connection still closes with the last
    /// channel that is not theirs.
    pub(crate) async fn channel(&self) -> Result<Lent, NoFigures> {
        let (reply, answer) = oneshot::channel();
        let sent = self.route.upgrade().is_some_and(|route| {
            route
                .send(Request::Figures {
                    connection: self.connection,
                    reply,
                })
                .is_ok()
        });
        if !sent {
            return Err(NoFigures::NoAnswer);
        }
        answer.await.unwrap_or(Err(NoFigures::NoAnswer))
    }
}

/// The route actors of every saved connection used in this run. Cloning it gives another
/// handle to the same ones.
#[derive(Clone)]
pub(crate) struct Routes {
    known_hosts: KnownHosts,
    /// Passwords typed at a hop's prompt, kept while a connection they logged in is up.
    typed: TypedPasswords,
    /// The programs of the person's network profiles that run now, for every route.
    profile_programs: ProfilePrograms,
    actors: Arc<Mutex<HashMap<ConnectionKey, mpsc::UnboundedSender<Request>>>>,
}

impl Routes {
    pub(crate) fn new(known_hosts: KnownHosts) -> Self {
        Self {
            known_hosts,
            typed: TypedPasswords::new(),
            profile_programs: ProfilePrograms::default(),
            actors: Arc::default(),
        }
    }

    /// What runs the programs of the person's network profiles: also for a route that no actor
    /// here opens (a Telnet device's, a connection test's, a tool's).
    pub(crate) fn profile_programs(&self) -> &ProfilePrograms {
        &self.profile_programs
    }

    /// The passwords typed and kept for every route (ADR-025).
    pub(crate) fn typed_passwords(&self) -> &TypedPasswords {
        &self.typed
    }

    /// The `known_hosts` every connection's keys are checked against: also a Telnet stream's
    /// route.
    pub(crate) fn known_hosts(&self) -> &KnownHosts {
        &self.known_hosts
    }

    /// A session channel on `connection`'s server, for `asker`. If a connection must open, it
    /// opens with `route` (its secrets read by the caller, or once what runs first has ended
    /// well), dropped once the request is answered. Connecting goes through `interaction`,
    /// which is also asked before a second connection; each step of one that opens is sent to
    /// `watch`. Dropping the future abandons the request, and a connection still being opened
    /// for it is abandoned too.
    pub(crate) async fn session(
        &self,
        connection: &ResolvedConnection,
        route: impl Into<RouteToOpen>,
        asker: Asker,
        before: BeforeRun,
        interaction: Arc<dyn Interaction>,
        watch: Watch,
    ) -> Result<Opened, Unavailable> {
        let Watch { steps, log } = watch;
        let (reply, answer) = oneshot::channel();
        let wanted = Wanted {
            connection: connection.clone(),
            route: route.into(),
            program: self.ask_program(connection),
            asker,
            before,
            interaction,
            steps,
            log,
        };
        let request = Request::Session {
            wanted: Box::new(wanted),
            reply,
        };
        self.actor(&connection.key)
            .send(request)
            .map_err(|_| Unavailable::Closing)?;
        answer.await.unwrap_or(Err(Unavailable::Closing))
    }

    /// Holds `connection`'s route open with no session channel (a forward's, SSH-67),
    /// connecting with `route` when it has no connection. Abandoned with the request.
    pub(crate) async fn hold(
        &self,
        connection: &ResolvedConnection,
        route: impl Into<RouteToOpen>,
        asker: Asker,
        before: BeforeRun,
        interaction: Arc<dyn Interaction>,
    ) -> Result<Held, Unavailable> {
        let (reply, answer) = oneshot::channel();
        let wanted = Wanted {
            connection: connection.clone(),
            route: route.into(),
            program: self.ask_program(connection),
            asker,
            before,
            interaction,
            steps: None,
            log: None,
        };
        let request = Request::Hold {
            wanted: Box::new(wanted),
            reply,
        };
        self.actor(&connection.key)
            .send(request)
            .map_err(|_| Unavailable::Closing)?;
        answer.await.unwrap_or(Err(Unavailable::Closing))
    }

    /// Whether `connection`'s route has a connection up that serves it: a terminal then does
    /// not run the server's tool that runs before connecting (SSH-180).
    pub(crate) async fn is_up(&self, connection: &ResolvedConnection) -> bool {
        let (reply, answer) = oneshot::channel();
        let request = Request::Up {
            connection: Box::new(connection.clone()),
            reply,
        };
        if self.actor(&connection.key).send(request).is_err() {
            return false;
        }
        answer.await.unwrap_or(false)
    }

    /// The program of `connection`'s network profile, asked for now: a request waits for its turn
    /// in the route's actor, and what runs meanwhile serves it.
    fn ask_program(&self, connection: &ResolvedConnection) -> Option<Asked> {
        let program = connection.route.before.as_ref()?;
        Some(self.profile_programs.ask(program))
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
                        typed: self.typed.clone(),
                        profile_programs: self.profile_programs.clone(),
                        connections: Vec::new(),
                        next_id: 0,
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
        connection: u64,
        hold: bool,
    },
    Up {
        connection: Box<ResolvedConnection>,
        reply: oneshot::Sender<bool>,
    },
    /// A session channel for the figures of a connection's server (ADR-041).
    Figures {
        connection: u64,
        reply: oneshot::Sender<Result<Lent, NoFigures>>,
    },
    /// A connection kept for agents has been idle for its time: closed unless a channel was
    /// opened on it since (`generation` moved on).
    Idle {
        connection: u64,
        generation: u64,
    },
}

struct Wanted {
    connection: ResolvedConnection,
    /// The route to connect with.
    route: RouteToOpen,
    /// The program of its network profile, asked for with the request.
    program: Option<Asked>,
    asker: Asker,
    /// Whether the server's tool that runs before connecting runs if a connection must open.
    before: BeforeRun,
    interaction: Arc<dyn Interaction>,
    steps: Option<mpsc::UnboundedSender<Step>>,
    /// Told what each hop does when a connection is opened for it (the connection log).
    log: Option<TransportLog>,
}

impl Wanted {
    fn tell(&self, step: Step) {
        if let Some(steps) = &self.steps {
            let _ = steps.send(step);
        }
    }
}

/// What a connection being opened does.
#[derive(Debug)]
pub(crate) enum Step {
    /// The program of its network profile runs, or a run of it that serves is waited for.
    Program { profile: String, program: String },
    /// That program ended well: how, with what it wrote, to show to who opened the route and to
    /// keep nowhere.
    ProgramEnded(Ran),
    /// A part of the route starts.
    Route(RouteStage),
}

/// Who follows a connection opened for a request: each step of it, and what each hop does (a
/// session's stages and its connection log). Nobody, by default.
#[derive(Default)]
pub(crate) struct Watch {
    pub(crate) steps: Option<mpsc::UnboundedSender<Step>>,
    pub(crate) log: Option<TransportLog>,
}

/// Where the transport tells what a connection does (TERM-12).
pub(crate) type TransportLog = Arc<dyn Fn(spelaion_transport::LogEvent) + Send + Sync>;

/// One connection of a route.
struct Pooled {
    /// Which connection of the route's run it is: unique, where a number is used again.
    id: u64,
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
    /// How many leases of session channels are out: the connection stays while one is, whether
    /// or not the server has closed its channel.
    channels: usize,
    /// The session its figures have, had back when something else needs it.
    loan: Loan,
}

impl Pooled {
    fn serves(&self, connection: &ResolvedConnection) -> bool {
        self.connection.state() == ConnectionState::Up && same_route(&self.resolved, connection)
    }

    /// No lease of a channel and no hold is out: nothing needs the connection.
    fn unused(&self) -> bool {
        self.channels == 0 && self.holds == 0
    }

    fn full(&self) -> bool {
        self.limit
            .as_ref()
            .is_some_and(|refusal| self.connection.sessions_open() >= refusal.open)
    }
}

/// The server's tool that runs before connecting (ADR-018), as `wanted.before` says, before a
/// connection of its route opens: whether it ran now. The actor waits for it, as for a question to
/// the person: two requests made together share one run. Abandoning the request kills it.
async fn before_connecting(wanted: &Wanted) -> Result<bool, Unavailable> {
    let Some(before) = &wanted.connection.before_connect else {
        return Ok(false);
    };
    match &wanted.before {
        BeforeRun::Ran => Ok(false),
        BeforeRun::Never => Err(Unavailable::BeforeConnect(Box::new(
            crate::before_connect::Stopped {
                kind: crate::session::FailureKind::BeforeConnect {
                    tool: before.name.clone(),
                    problem: crate::session::BeforeConnectProblem::OnlyWhenStarted {
                        connection: wanted.connection.name.clone(),
                    },
                },
                ran: None,
            },
        ))),
        BeforeRun::Runs { personal } => crate::before_connect::prepare(
            &wanted.connection,
            personal,
            wanted.interaction.as_ref(),
        )
        .await
        .map(|ran| ran.is_some())
        .map_err(Unavailable::BeforeConnect),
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
        // One made while legacy algorithms were on may be using them (ADR-019).
        && one.legacy_algorithms == other.legacy_algorithms
}

struct RouteActor {
    known_hosts: KnownHosts,
    typed: TypedPasswords,
    profile_programs: ProfilePrograms,
    connections: Vec<Pooled>,
    /// The [`Pooled::id`] of the next connection.
    next_id: u64,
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
                Request::Released { connection, hold } => self.released(connection, hold).await,
                Request::Up { connection, reply } => {
                    let up = self
                        .connections
                        .iter()
                        .any(|pooled| pooled.serves(&connection));
                    let _ = reply.send(up);
                }
                Request::Figures { connection, reply } => {
                    if !reply.is_closed() {
                        // Not had by a reader that has gone meanwhile, it closes here.
                        let _ = reply.send(self.lend(connection).await);
                    }
                }
                Request::Idle {
                    connection,
                    generation,
                } => self.idle(connection, generation).await,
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
        // Refused everywhere: the session a connection lends its figures goes first to what the
        // person started, or to a transfer that waits, before anybody is asked (ADR-041).
        if refusal.is_some()
            && let Some((index, channel)) = self.instead_of_figures(wanted).await
        {
            return Ok(self.opened(index, channel, wanted.asker));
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
        let id = self.new_id();
        self.connections.push(Pooled {
            id,
            number,
            connection,
            resolved: wanted.connection.clone(),
            limit: None,
            keep: None,
            generation: 0,
            holds: 0,
            channels: 0,
            loan: Loan::default(),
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

    /// The session channel the figures of one of the route's connections have, for `wanted`; and
    /// which connection it is on. Never for an agent, which gets only what is free.
    async fn instead_of_figures(&mut self, wanted: &Wanted) -> Option<(usize, SessionChannel)> {
        match wanted.asker {
            Asker::Person | Asker::App => {}
            Asker::Agent { .. } => return None,
        }
        for (index, pooled) in self.connections.iter_mut().enumerate() {
            if !pooled.serves(&wanted.connection) {
                continue;
            }
            if let Some(channel) = pooled.loan.instead(&pooled.connection).await {
                // The refusal may have come with the figures' channel gone here and not yet
                // there: the server allows as many as there are now, at least.
                if let Some(limit) = &mut pooled.limit {
                    limit.open = limit.open.max(pooled.connection.sessions_open());
                }
                return Some((index, channel));
            }
        }
        None
    }

    /// A session channel for connection `id`'s figures, if its server has one free. A refusal
    /// is not kept as the connection's limit: what the person starts asks the server itself.
    async fn lend(&self, id: u64) -> Result<Lent, NoFigures> {
        let pooled = self
            .connections
            .iter()
            .find(|pooled| pooled.id == id)
            .ok_or(NoFigures::NoAnswer)?;
        if pooled.full() {
            return Err(NoFigures::NoFreeSession);
        }
        let Some(mut borrowed) = pooled.loan.lend() else {
            return Err(NoFigures::NoFreeSession);
        };
        match pooled.connection.open_session().await {
            Ok(channel) => {
                borrowed.held.opened();
                Ok(Lent { channel, borrowed })
            }
            Err(TransportError::SessionRefused { .. }) => Err(NoFigures::NoFreeSession),
            Err(_) => Err(NoFigures::NoAnswer),
        }
    }

    /// The program of `wanted`'s network profile (ADR-046), before the first connection of its
    /// route: not while one that serves is up. The actor waits for it, as for the server's tool:
    /// two requests made together share one run. Not one that ended before the server's tool did,
    /// if that `tool_ran` now. Abandoning the request stops it.
    async fn profile_program(&self, wanted: &Wanted, tool_ran: bool) -> Result<(), Unavailable> {
        let (Some(program), Some(asked)) = (&wanted.connection.route.before, &wanted.program)
        else {
            return Ok(());
        };
        if self
            .connections
            .iter()
            .any(|pooled| pooled.serves(&wanted.connection))
        {
            return Ok(());
        }
        match (wanted.asker, &wanted.before) {
            (Asker::Person, BeforeRun::Runs { .. } | BeforeRun::Ran) => {}
            (Asker::Person, BeforeRun::Never) | (Asker::App | Asker::Agent { .. }, _) => {
                return Err(Unavailable::BeforeConnect(only_when_started(
                    program,
                    &wanted.connection.name,
                )));
            }
        }
        wanted.tell(Step::Program {
            profile: program.profile.clone(),
            program: program.written.clone(),
        });
        let ran = match tool_ran {
            true => self.profile_programs.run(program).await,
            false => asked.run().await,
        }
        .map_err(Unavailable::BeforeConnect)?;
        wanted.tell(Step::ProgramEnded(ran));
        // Its passwords may take a while to be read, with nothing else to tell.
        wanted.tell(Step::Route(match wanted.connection.route.proxy {
            Some(_) => RouteStage::Proxy,
            None => RouteStage::Hop(0),
        }));
        Ok(())
    }

    /// Opens a connection of the route. Every hop and every host key is checked again. For a
    /// person's request on a saved entry, a password typed for another connection of the same
    /// hop answers its prompt, and one typed now is kept while this connection is up.
    async fn connect(&self, wanted: &Wanted) -> Result<Connection, Unavailable> {
        let tool_ran = before_connecting(wanted).await?;
        self.profile_program(wanted, tool_ran).await?;
        let route = wanted
            .route
            .read(&wanted.connection)
            .await
            .map_err(Unavailable::NotRead)?;
        let (interaction, login) = match serves_typed(wanted) {
            true => {
                let login = self.typed.login();
                let serving: Arc<dyn Interaction> = Arc::new(ServingTyped {
                    inner: wanted.interaction.clone(),
                    typed: self.typed.clone(),
                    entry: wanted.connection.key.clone(),
                    name: wanted.connection.name.clone(),
                    login: login.id(),
                });
                (serving, Some(login))
            }
            false => (wanted.interaction.clone(), None),
        };
        let steps = wanted.steps.clone();
        let observer = move |stage: RouteStage| {
            if let Some(steps) = &steps {
                let _ = steps.send(Step::Route(stage));
            }
        };
        let log = wanted.log.clone();
        // A connection that does not open drops its login here, and with it whatever only
        // it would have kept.
        let connection = spelaion_transport::connect_logged(
            route,
            &crate::route::known_hosts_for(&self.known_hosts, &wanted.connection),
            interaction,
            observer,
            move |event| {
                if let Some(log) = &log {
                    log(event);
                }
            },
        )
        .await
        .map_err(Unavailable::Failed)?;
        if let Some(login) = login {
            // Kept while the connection is up, however it ends: closed with its last channel,
            // lost, or closed when the core goes. The wait holds nothing of the connection.
            let ended = connection.when_ended();
            tokio::spawn(async move {
                ended.await;
                drop(login);
            });
        }
        Ok(connection)
    }

    fn opened(&mut self, index: usize, channel: SessionChannel, asker: Asker) -> Opened {
        let pooled = &mut self.connections[index];
        pooled.generation += 1;
        pooled.channels += 1;
        if let Asker::Agent { keep } = asker {
            pooled.keep = Some(pooled.keep.map_or(keep, |kept| kept.max(keep)));
        }
        let pooled = &self.connections[index];
        Opened {
            channel,
            connection: pooled.connection.clone(),
            number: pooled.number,
            lease: Lease {
                connection: pooled.id,
                hold: false,
                loan: pooled.loan.clone(),
                route: self
                    .myself
                    .upgrade()
                    .expect("the actor runs while the core holds its sender"),
            },
        }
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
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
                let id = self.new_id();
                self.connections.push(Pooled {
                    id,
                    number,
                    connection,
                    resolved: wanted.connection.clone(),
                    limit: None,
                    keep: None,
                    generation: 0,
                    holds: 0,
                    channels: 0,
                    loan: Loan::default(),
                });
                self.connections.len() - 1
            }
        };
        let pooled = &mut self.connections[index];
        pooled.holds += 1;
        Ok(Held {
            connection: pooled.connection.clone(),
            lease: Lease {
                connection: pooled.id,
                hold: true,
                loan: pooled.loan.clone(),
                route: self
                    .myself
                    .upgrade()
                    .expect("the actor runs while the core holds its sender"),
            },
        })
    }

    /// A channel's lease, or a hold, on connection `id` is gone: if it was the last of both,
    /// the connection closes. Counted by leases, not by the channels the server still has open:
    /// a channel the server closed is still its holder's until the lease goes.
    async fn released(&mut self, id: u64, hold: bool) {
        let Some(index) = self.connections.iter().position(|pooled| pooled.id == id) else {
            return;
        };
        let pooled = &mut self.connections[index];
        if hold {
            pooled.holds = pooled.holds.saturating_sub(1);
        } else {
            pooled.channels = pooled.channels.saturating_sub(1);
        }
        let pooled = &self.connections[index];
        if pooled.connection.state() != ConnectionState::Up {
            let pooled = self.connections.remove(index);
            pooled.connection.close().await;
        } else if pooled.unused() {
            match (pooled.keep, self.myself.upgrade()) {
                // Used by an agent: kept for its idle time, then closed unless used again.
                (Some(keep), Some(route)) => {
                    let generation = pooled.generation;
                    tokio::spawn(async move {
                        tokio::time::sleep(keep).await;
                        let _ = route.send(Request::Idle {
                            connection: id,
                            generation,
                        });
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
    async fn idle(&mut self, id: u64, generation: u64) {
        let Some(index) = self.connections.iter().position(|pooled| pooled.id == id) else {
            return;
        };
        let pooled = &self.connections[index];
        if pooled.generation == generation && pooled.unused() {
            let pooled = self.connections.remove(index);
            pooled.connection.close().await;
        }
    }
}

/// Whether a typed password may serve, and be kept by, a connection opened for `wanted`: only
/// what the person started, on a saved entry (ADR-025). Never a quick connection, the app's own
/// work (which never asks and must not log in on its own) or an agent's call.
fn serves_typed(wanted: &Wanted) -> bool {
    match wanted.asker {
        Asker::Person => !wanted.connection.key.is_quick(),
        Asker::App | Asker::Agent { .. } => false,
    }
}

/// The person's interaction for one login of a saved entry: a hop's password prompt is
/// answered with the password typed for another connection of the same hop, if one is kept,
/// and a password typed now, once accepted, is kept for `login`'s connection. Everything else
/// goes to the person as before.
struct ServingTyped {
    inner: Arc<dyn Interaction>,
    typed: TypedPasswords,
    entry: ConnectionKey,
    name: String,
    login: u64,
}

#[async_trait]
impl Interaction for ServingTyped {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        self.inner.confirm_unknown_host(host).await
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        self.inner.ask_secret(request).await
    }

    async fn ask_key_passphrase(&self, request: &SecretRequest) -> Option<KeyPassphraseAnswer> {
        self.inner.ask_key_passphrase(request).await
    }

    fn passphrases_kept(&self) -> bool {
        self.inner.passphrases_kept()
    }

    async fn remembered_passphrase(&self, key: &std::path::Path) -> Option<Secret> {
        self.inner.remembered_passphrase(key).await
    }

    async fn remember_passphrase(&self, key: &std::path::Path, passphrase: &Secret) {
        self.inner.remember_passphrase(key, passphrase).await;
    }

    async fn forget_passphrase(&self, key: &std::path::Path) {
        self.inner.forget_passphrase(key).await;
    }

    async fn confirm_another_connection(&self, request: &AnotherConnection) -> bool {
        self.inner.confirm_another_connection(request).await
    }

    async fn confirm_tool_before_connecting(&self, request: &ToolBeforeConnecting) -> bool {
        self.inner.confirm_tool_before_connecting(request).await
    }

    async fn ask_password(&self, request: &SecretRequest) -> Option<PasswordAnswer> {
        self.inner.ask_password(request).await
    }

    fn password_kept(&self, hop: usize) -> bool {
        self.inner.password_kept(hop)
    }

    async fn remember_password(&self, hop: usize, password: &Secret) {
        self.inner.remember_password(hop, password).await;
    }

    async fn typed_password(&self, hop: &PasswordHop) -> Option<Secret> {
        self.typed.password(&self.entry, hop)
    }

    async fn typed_password_accepted(&self, hop: &PasswordHop, password: &Secret) {
        self.typed
            .keep(&self.entry, &self.name, hop, password, self.login);
    }

    async fn forget_typed_password(&self, hop: &PasswordHop) {
        self.typed.forget(&self.entry, hop);
    }

    fn gains_host_keys(&self) -> bool {
        self.inner.gains_host_keys()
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
        _dir: spelaionssh_testing::Folder,
    }

    fn server(variable: &str) -> Option<Server> {
        let address = env::address(variable)?;
        let keys = env::keys()?;
        let (host, port) = address.rsplit_once(':').expect("host:port");
        let dir = spelaionssh_testing::folder();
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
            let request = self.routes.session(
                &self.connection,
                route,
                asker,
                BeforeRun::Ran,
                interaction,
                crate::routes::Watch::default(),
            );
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

    /// A container session's program ends, the server closes its channel, and the session asks
    /// the engine why on another channel of the connection (SSH-94). Another session's last
    /// channel going meanwhile must not close the connection under it: the lease holds it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_lease_keeps_its_connection_after_the_server_closed_its_channel() {
        let Some(server) = server(env::SSH_TARGET) else {
            return;
        };
        let person = Person::answering(true);
        let ended = server.channel(&person).await;
        let other = server.channel(&person).await;
        let connection = ended.connection.clone();
        let Opened {
            channel: mut finished,
            lease: kept,
            ..
        } = ended;
        finished.exec("exit 0").await.expect("the command runs");
        while finished.next().await.is_some() {}
        assert_eq!(connection.sessions_open(), 1, "the server closed it");

        // The other session goes, channel and lease: the connection stays for the lease.
        release(other).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(connection.state(), ConnectionState::Up);
        let mut asked = connection
            .open_session()
            .await
            .expect("a channel on the connection the lease holds");
        asked.exec("true").await.expect("the command runs");
        asked.close().await;

        // With the lease gone, nothing needs it: it closes.
        drop(finished);
        drop(kept);
        closes(&connection).await;
    }

    /// ADR-021, MCP threat model: an agent at a full server is refused at once. Nobody is
    /// asked, even someone who would say yes, and no second connection opens; it says the
    /// limit, so the agent can call again when a session ends.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_full_server_refuses_an_agent_and_never_opens_a_second_connection_for_it() {
        let Some(server) = server(env::SSH_ONE_SESSION) else {
            return;
        };
        let person = Person::answering(true);
        let first = server.channel(&person).await;
        let would_say_yes = Person::answering(true);
        let agent = Asker::Agent {
            keep: Duration::from_secs(60),
        };
        let Err(Unavailable::Refused(refused)) = server.session(agent, &would_say_yes).await else {
            panic!("the agent's request was not refused");
        };
        assert_eq!(refused.open, 1);
        let message = refused.message;
        assert!(message.contains("refused one more session"), "{message}");
        assert!(message.contains("with 1 open"), "{message}");
        assert!(would_say_yes.asked().is_empty(), "an agent's call asked");
        assert_eq!(first.connection.sessions_open(), 1);
        // The person's own next request is still theirs to answer: the agent took nothing.
        let next = Person::answering(false);
        assert!(server.session(Asker::Person, &next).await.is_err());
        assert_eq!(next.asked().len(), 1);
        release(first).await;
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
    // ------------------------------------------------- the server's figures (ADR-041)

    impl Server {
        /// A connection up with no session on it, as a forward leaves it.
        async fn held(&self) -> Held {
            let interaction: Arc<dyn Interaction> = Person::answering(false);
            let Plan::Connection { route } = route::plan(&self.connection, RouteSecrets::default())
            else {
                panic!("an SSH server");
            };
            let hold = self.routes.hold(
                &self.connection,
                route,
                Asker::Person,
                BeforeRun::Ran,
                interaction,
            );
            match tokio::time::timeout(LIMIT, hold).await.expect("in time") {
                Ok(held) => held,
                Err(unavailable) => panic!("not held: {unavailable:?}"),
            }
        }
    }

    /// The figures' channel, with SFTP running on it, let go of when it is wanted back.
    async fn figures(door: &FiguresDoor) -> tokio::task::JoinHandle<()> {
        let Ok(Lent {
            mut channel,
            borrowed: Borrowed { wanted_back, held },
        }) = door.channel().await
        else {
            panic!("no session for the figures");
        };
        channel.subsystem("sftp").await.expect("SFTP");
        tokio::spawn(async move {
            let _ = wanted_back.await;
            drop(channel);
            drop(held);
        })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn figures_take_no_session_a_full_server_has_not() {
        let Some(server) = server(env::SSH_ONE_SESSION) else {
            return;
        };
        let person = Person::answering(true);
        let only = server.channel(&person).await;
        let door = only.lease.figures();
        assert_eq!(door.channel().await.err(), Some(NoFigures::NoFreeSession));
        assert!(person.asked().is_empty());
        assert_eq!(only.connection.sessions_open(), 1);
        // Nor do they keep the connection, or open it again.
        let connection = only.connection.clone();
        release(only).await;
        closes(&connection).await;
        assert_eq!(door.channel().await.err(), Some(NoFigures::NoAnswer));
    }

    /// With the server full because of the figures, what the person starts and a waiting
    /// transfer get the figures' session: nobody is asked, and no second connection opens.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_session_is_the_figures_before_anybody_is_asked() {
        let Some(server) = server(env::SSH_ONE_SESSION) else {
            return;
        };
        let held = server.held().await;
        for asker in [Asker::Person, Asker::App, Asker::Person] {
            let reader = figures(&held.lease.figures()).await;
            let person = Person::answering(true);
            let mut opened = match server.session(asker, &person).await {
                Ok(opened) => opened,
                Err(unavailable) => panic!("{asker:?}: {unavailable:?}"),
            };
            assert!(person.asked().is_empty(), "{asker:?} was asked");
            assert_eq!(opened.number, 1, "on the same connection");
            opened.channel.exec("cat").await.expect("it runs");
            reader.await.expect("the figures let go");
            // Full again, now for real: the question comes back.
            let next = Person::answering(false);
            assert!(server.session(Asker::Person, &next).await.is_err());
            assert_eq!(next.asked().len(), 1);
            assert_eq!(next.asked()[0].limit, 1);
            release(opened).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    /// The figures that let go by themselves just now are still counted by the server.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_the_figures_just_left_is_waited_for() {
        let Some(server) = server(env::SSH_ONE_SESSION) else {
            return;
        };
        let held = server.held().await;
        for _ in 0..5 {
            let reader = figures(&held.lease.figures()).await;
            reader.abort();
            let _ = reader.await;
            let person = Person::answering(true);
            let opened = server.channel(&person).await;
            assert!(person.asked().is_empty());
            release(opened).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    /// An agent's call gets what is free, and takes nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_does_not_take_the_figures_session() {
        let Some(server) = server(env::SSH_ONE_SESSION) else {
            return;
        };
        let held = server.held().await;
        let reader = figures(&held.lease.figures()).await;
        let agent = Asker::Agent {
            keep: Duration::from_secs(1),
        };
        let refused = server.session(agent, &Person::answering(true)).await;
        assert!(matches!(refused, Err(Unavailable::Refused(_))));
        assert!(!reader.is_finished());
        reader.abort();
    }

    /// What a session needs beside its channel, as its start directory checked, has the
    /// figures' session too.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_sessions_own_checks_have_the_figures_session() {
        let Some(server) = server(env::SSH_ONE_SESSION) else {
            return;
        };
        let held = server.held().await;
        let reader = figures(&held.lease.figures()).await;
        let own = held.lease.own(&held.connection);
        let mut channel = own.session().await.expect("a session");
        channel.exec("cat").await.expect("it runs");
        reader.await.expect("the figures let go");
        own.session().await.expect_err("the server is full");
        channel.close().await;
    }

    /// Other panes of the connection come into view meanwhile, and its figures ask again: the
    /// session they gave back is of who waits for it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_given_back_is_not_lent_again_under_who_waits_for_it() {
        let Some(server) = server(env::SSH_ONE_SESSION) else {
            return;
        };
        let held = server.held().await;
        let door = held.lease.figures();
        let figures = tokio::spawn(async move {
            loop {
                match door.channel().await {
                    Ok(Lent {
                        mut channel,
                        borrowed,
                    }) => {
                        // The server counts it until this program ends.
                        channel.subsystem("sftp").await.expect("SFTP");
                        let _ = borrowed.wanted_back.await;
                        drop(channel);
                        drop(borrowed.held);
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(1)).await,
                }
            }
        });
        let own = held.lease.own(&held.connection);
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let channel = own.session().await.expect("the figures' session");
            channel.close().await;
        }
        figures.abort();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_closes_with_its_last_session_though_its_figures_are_read() {
        let Some(server) = server(env::SSH_TARGET) else {
            return;
        };
        let person = Person::answering(true);
        let last = server.channel(&person).await;
        let reader = figures(&last.lease.figures()).await;
        let connection = last.connection.clone();
        assert_eq!(connection.sessions_open(), 2);
        release(last).await;
        closes(&connection).await;
        tokio::time::timeout(LIMIT, reader)
            .await
            .expect("the figures are told")
            .expect("they let go");
    }

    // ------------------------------------------------- a typed password (ADR-025, SSH-186)

    /// Types `password` at every password prompt, counts the prompts, and says yes to a second
    /// connection.
    struct Typist {
        password: &'static str,
        prompts: Mutex<Vec<SecretRequest>>,
    }

    impl Typist {
        fn typing(password: &'static str) -> Arc<Self> {
            Arc::new(Self {
                password,
                prompts: Mutex::new(Vec::new()),
            })
        }

        fn asked(&self) -> usize {
            self.prompts.lock().unwrap().len()
        }
    }

    #[async_trait]
    impl Interaction for Typist {
        async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
            false
        }

        async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
            self.prompts.lock().unwrap().push(request.clone());
            match request {
                SecretRequest::Password { .. } => Some(Secret::new(self.password)),
                _ => None,
            }
        }

        async fn confirm_another_connection(&self, _request: &AnotherConnection) -> bool {
            true
        }
    }

    /// `server(variable)` whose entry `id` logs in with a typed password, and nothing else.
    fn password_server(variable: &str, id: &str) -> Option<Server> {
        let mut server = server(variable)?;
        server.connection.key = ConnectionKey::personal(ConnectionId::new(id));
        server.connection.name = id.to_owned();
        let spelaionssh_config::ResolvedEndpoint::Ssh { server: hop } =
            &mut server.connection.endpoint
        else {
            panic!("an SSH server");
        };
        hop.auth = vec![spelaionssh_config::AuthMethod::Password];
        hop.identity_file = None;
        // The target's other port has the same host key: known too, for the files' port.
        let known_hosts = server._dir.path().join("known_hosts");
        let mut lines = std::fs::read_to_string(&known_hosts).expect("known_hosts");
        let target = env::address(env::SSH_TARGET)?;
        let (host, port) = target.rsplit_once(':').expect("host:port");
        lines.push_str(&format!(
            "[{host}]:{port} {}
",
            host_key(&env::keys()?)
        ));
        std::fs::write(&known_hosts, lines).expect("known_hosts");
        Some(server)
    }

    impl Server {
        async fn typed(
            &self,
            connection: &ResolvedConnection,
            asker: Asker,
            typist: &Arc<Typist>,
        ) -> Result<Opened, Unavailable> {
            let interaction: Arc<dyn Interaction> = typist.clone();
            let no_secrets = RouteSecrets {
                proxy: None,
                hops: Vec::new(),
                server: None,
            };
            let Plan::Connection { route } = route::plan(connection, no_secrets) else {
                panic!("an SSH server");
            };
            let request = self.routes.session(
                connection,
                route,
                asker,
                BeforeRun::Ran,
                interaction,
                crate::routes::Watch::default(),
            );
            tokio::time::timeout(LIMIT, request)
                .await
                .expect("an answer in time")
        }

        /// The same entry on another port of the same server: a connection of its own, as the
        /// files on `[files] port` get.
        fn on_port(&self, port: u16) -> ResolvedConnection {
            let mut other = self.connection.clone();
            let spelaionssh_config::ResolvedEndpoint::Ssh { server } = &mut other.endpoint else {
                panic!("an SSH server");
            };
            server.port = port;
            other
        }

        fn kept(&self) -> usize {
            self.routes.typed_passwords().count()
        }
    }

    fn port_of(variable: &str) -> u16 {
        env::address(variable)
            .and_then(|address| address.rsplit_once(':').map(|(_, port)| port.to_owned()))
            .and_then(|port| port.parse().ok())
            .expect("a port")
    }

    /// Waits until no typed password is kept: the last connection that logged in with it ended.
    async fn forgotten(routes: &Routes) {
        tokio::time::timeout(LIMIT, async {
            while routes.typed_passwords().count() > 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("forgotten in time");
    }

    /// Typed once for a person's first connection, the password logs in the same entry's other
    /// connection with no question, and only while a connection it logged in is up.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_typed_password_logs_in_the_entrys_other_connection_while_one_is_up() {
        let Some(server) = password_server(env::SSH_ONE_SESSION, "split") else {
            return;
        };
        let typist = Typist::typing(env::SSH_PASSWORD);
        let shell = server
            .typed(&server.connection, Asker::Person, &typist)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(typist.asked(), 1);
        assert_eq!(server.kept(), 1);

        // The files' port: a connection of its own, logged in with nothing asked.
        let files_port = server.on_port(port_of(env::SSH_TARGET));
        let files = server
            .typed(&files_port, Asker::Person, &typist)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(files.number, 2);
        assert_eq!(typist.asked(), 1, "{:?}", typist.prompts.lock().unwrap());

        // ADR-021's second connection on the shell's port: asked whether to open it, not for
        // the password.
        let second = server
            .typed(&server.connection, Asker::Person, &typist)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(second.number, 3);
        assert_eq!(typist.asked(), 1);

        // It stays while any of them is up, and goes with the last.
        let shell_connection = shell.connection.clone();
        release(shell).await;
        closes(&shell_connection).await;
        let second_connection = second.connection.clone();
        release(second).await;
        closes(&second_connection).await;
        assert_eq!(server.kept(), 1, "the files' connection is still up");
        let files_connection = files.connection.clone();
        release(files).await;
        closes(&files_connection).await;
        forgotten(&server.routes).await;

        // Nothing is left: the next connection asks again.
        let again = server
            .typed(&server.connection, Asker::Person, &typist)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(typist.asked(), 2);
        release(again).await;
    }

    /// A connection that goes down (lost, not closed) forgets what only it logged in with.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_that_goes_down_takes_its_password_with_it() {
        let Some(server) = password_server(env::SSH_TARGET, "lost") else {
            return;
        };
        let typist = Typist::typing(env::SSH_PASSWORD);
        let shell = server
            .typed(&server.connection, Asker::Person, &typist)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(server.kept(), 1);
        // Closed from under the route actor, which is not told: the password goes anyway.
        shell.connection.close().await;
        forgotten(&server.routes).await;
        drop(shell);
    }

    /// The server refuses the kept password (it changed): it is forgotten, the person is asked,
    /// and what they type now is what is kept.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_password_is_forgotten_and_the_person_asked() {
        let Some(server) = password_server(env::SSH_TARGET, "changed") else {
            return;
        };
        let spelaionssh_config::ResolvedEndpoint::Ssh { server: hop } = &server.connection.endpoint
        else {
            panic!("an SSH server");
        };
        let at = PasswordHop {
            hop: 0,
            user: hop.user.clone(),
            host: hop.host.clone(),
        };
        // A connection that is still up keeps an old password.
        let typed = server.routes.typed_passwords().clone();
        let elsewhere = typed.login();
        typed.keep(
            &server.connection.key,
            "changed",
            &at,
            &Secret::new("the old password"),
            elsewhere.id(),
        );

        let typist = Typist::typing(env::SSH_PASSWORD);
        let opened = server
            .typed(&server.connection, Asker::Person, &typist)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(typist.asked(), 1, "asked once the old one was refused");
        assert_eq!(
            typed
                .password(&server.connection.key, &at)
                .expect("the new one is kept")
                .expose(),
            env::SSH_PASSWORD
        );
        // The old one's connection ends: the new one stays with its own.
        drop(elsewhere);
        assert_eq!(server.kept(), 1);
        release(opened).await;
        forgotten(&server.routes).await;
    }

    /// An agent's call, the app's own work and a quick connection never get a typed password,
    /// and never keep one, though the person's connection to the same server is up.
    #[tokio::test(flavor = "multi_thread")]
    async fn no_agent_app_or_quick_connection_gets_or_keeps_one() {
        let Some(server) = password_server(env::SSH_ONE_SESSION, "kept") else {
            return;
        };
        let person = Typist::typing(env::SSH_PASSWORD);
        let shell = server
            .typed(&server.connection, Asker::Person, &person)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(server.kept(), 1);
        let files_port = server.on_port(port_of(env::SSH_TARGET));

        // An agent, on the files' port (a new connection, since the shell's is full): it is
        // asked (an agent's interaction answers nothing) and the kept one is not given.
        let agent = Typist::typing("not the password");
        let refused = server
            .typed(
                &files_port,
                Asker::Agent {
                    keep: Duration::from_millis(1),
                },
                &agent,
            )
            .await;
        assert!(refused.is_err(), "logged in with someone else's password");
        assert_eq!(agent.asked(), 1);

        // The app's own work: the same.
        let app = Typist::typing("not the password");
        assert!(
            server.typed(&files_port, Asker::App, &app).await.is_err(),
            "the app logged in on its own"
        );
        assert_eq!(app.asked(), 1);

        // What an agent types and the server accepts is not kept either.
        let agent = Typist::typing(env::SSH_PASSWORD);
        let opened = server
            .typed(
                &files_port,
                Asker::Agent {
                    keep: Duration::from_millis(1),
                },
                &agent,
            )
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(agent.asked(), 1);
        assert_eq!(server.kept(), 1, "only the person's");
        release(opened).await;

        // A quick connection to the same server, as the same user: asked, and nothing kept.
        let mut quick = server.on_port(port_of(env::SSH_TARGET));
        quick.key = spelaionssh_config::QuickTarget::parse(&format!(
            "{}@{}",
            env::SSH_USER,
            env::address(env::SSH_TARGET).expect("the target")
        ))
        .expect("a quick target")
        .key();
        assert!(quick.key.is_quick());
        let quick_server = Server {
            routes: server.routes.clone(),
            connection: quick.clone(),
            _dir: spelaionssh_testing::folder(),
        };
        let typist = Typist::typing(env::SSH_PASSWORD);
        let opened = quick_server
            .typed(&quick, Asker::Person, &typist)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(typist.asked(), 1);
        assert_eq!(server.kept(), 1, "only the saved entry's");
        release(opened).await;
        release(shell).await;
    }

    /// Another entry reaching the same server as the same user has a route actor of its own and
    /// is asked; and an entry's password for one hop never answers another hop's prompt.
    #[tokio::test(flavor = "multi_thread")]
    async fn another_entry_or_hop_is_asked() {
        let Some(server) = password_server(env::SSH_TARGET, "one") else {
            return;
        };
        let typist = Typist::typing(env::SSH_PASSWORD);
        let first = server
            .typed(&server.connection, Asker::Person, &typist)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        let mut two = server.connection.clone();
        two.key = ConnectionKey::personal(ConnectionId::new("two"));
        two.name = "two".into();
        let second = server
            .typed(&two, Asker::Person, &typist)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(typist.asked(), 2, "another entry was answered");
        assert_ne!(first.connection.sessions_open(), 2, "two connections");

        // Another hop of the same entry, as the transport asks for it: nothing.
        let spelaionssh_config::ResolvedEndpoint::Ssh { server: hop } = &server.connection.endpoint
        else {
            panic!("an SSH server");
        };
        let typed = server.routes.typed_passwords();
        let at = |index: usize| PasswordHop {
            hop: index,
            user: hop.user.clone(),
            host: hop.host.clone(),
        };
        assert!(typed.password(&server.connection.key, &at(0)).is_some());
        assert!(typed.password(&server.connection.key, &at(1)).is_none());
        let serving = ServingTyped {
            inner: typist.clone(),
            typed: typed.clone(),
            entry: server.connection.key.clone(),
            name: "one".into(),
            login: u64::MAX,
        };
        assert!(serving.typed_password(&at(1)).await.is_none());
        assert!(serving.typed_password(&at(0)).await.is_some());
        // A login that is not up keeps nothing.
        serving
            .typed_password_accepted(&at(2), &Secret::new("late"))
            .await;
        assert!(typed.password(&server.connection.key, &at(2)).is_none());
        release(first).await;
        release(second).await;
    }
}
