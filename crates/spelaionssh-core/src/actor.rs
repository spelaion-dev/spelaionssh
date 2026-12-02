//! A session's actor (ADR-004): one tokio task per session that owns its connection, its
//! shell channel (or its Telnet stream, ADR-012), its recent output and its views, and is
//! spoken to through a channel.
//!
//! Its life is [`SessionState`], moved only as [`SessionState::may_become`] allows. It
//! connects once; a connection that ends leaves it disconnected, where it waits for the
//! person. Nothing reconnects on its own here, and nothing typed is kept to be sent again:
//! input that cannot reach the program when it arrives is dropped.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use spelaion_transport::{
    ByteStream, ChannelEvent, Connection, ConnectionState, Interaction, KnownHosts, RouteSpec,
    RouteStage, Secret, SessionChannel, Target, TransportError,
};
use spelaionssh_config::{ResolvedConnection, ResolvedEndpoint, SecretRef};
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::mpsc;

use crate::charset::Charset;
use crate::core::CoreRef;
use crate::event::CoreEvent;
use crate::output::RecentOutput;
use crate::route::{self, Plan, RouteSecrets};
use crate::screen::ScreenCopy;
use crate::session::{
    ConnectStage, DisconnectReason, Failure, FailureKind, SessionId, SessionState, StoredKey,
    TerminalSize, ViewId,
};
use crate::telnet::Negotiation;
use crate::view::{InputOrigin, ViewSink};
use crate::views::Views;

/// How long a channel that closed with no exit status waits for its connection to say it
/// went down, to tell a lost connection from a session the server ended.
const DOWN_GRACE: Duration = Duration::from_secs(1);

/// The most a Telnet session reads from its stream at once.
const TELNET_READ_BYTES: usize = 16 * 1024;

/// What the core asks of a session.
pub(crate) enum Command {
    Attach {
        view: ViewId,
        sink: Arc<dyn ViewSink>,
    },
    Detach {
        view: ViewId,
    },
    Acknowledge {
        view: ViewId,
        offset: u64,
    },
    Focus {
        view: ViewId,
    },
    Resize {
        view: ViewId,
        size: TerminalSize,
    },
    Write {
        bytes: Vec<u8>,
        origin: InputOrigin,
    },
    Close,
}

/// Everything a session starts with.
pub(crate) struct Start {
    pub(crate) session: SessionId,
    pub(crate) connection: ResolvedConnection,
    pub(crate) known_hosts: KnownHosts,
    pub(crate) interaction: Arc<dyn Interaction>,
    pub(crate) size: TerminalSize,
    pub(crate) recent_output_bytes: usize,
    pub(crate) commands: mpsc::UnboundedReceiver<Command>,
    pub(crate) core: CoreRef,
}

/// The state a session opens in: connecting, on the first part of its route.
pub(crate) fn first_state(connection: &ResolvedConnection) -> SessionState {
    let stage = if connection.route.proxy.is_some() {
        ConnectStage::Proxy
    } else {
        match hops(connection) {
            0 => ConnectStage::Opening,
            total => ConnectStage::Hop { index: 0, total },
        }
    };
    SessionState::Connecting { stage }
}

/// The hops the transport connects to: every jump server, and for SSH the server too.
fn hops(connection: &ResolvedConnection) -> usize {
    let jumps = connection.route.hops.len();
    match connection.endpoint {
        ResolvedEndpoint::Ssh { .. } => jumps + 1,
        ResolvedEndpoint::Telnet { .. } => jumps,
    }
}

/// The session's task, until it is closed or the core is gone.
pub(crate) async fn run(start: Start) {
    let Start {
        session,
        connection,
        known_hosts,
        interaction,
        size,
        recent_output_bytes,
        commands,
        core,
    } = start;
    let mut actor = Actor {
        session,
        core,
        commands,
        state: first_state(&connection),
        output: RecentOutput::new(recent_output_bytes),
        screen: ScreenCopy::new(size),
        views: Views::default(),
        size,
    };
    if let Some(stopped) = actor.live(&connection, &known_hosts, interaction).await {
        actor.set_state(stopped);
        actor.wait_for_the_person().await;
    }
    actor.finish();
}

struct Actor {
    session: SessionId,
    core: CoreRef,
    commands: mpsc::UnboundedReceiver<Command>,
    state: SessionState,
    output: RecentOutput,
    /// The copy of the screen of ADR-020, at `size`.
    screen: ScreenCopy,
    views: Views,
    /// The session's one size: that of the view the person last typed in or resized. Only
    /// [`Actor::set_size`] changes it.
    size: TerminalSize,
}

impl Actor {
    /// Connects, opens the shell (or the Telnet stream) and runs it until it ends. Returns the
    /// state it stopped in (failed or disconnected), or `None` if the person closed the
    /// session.
    async fn live(
        &mut self,
        connection: &ResolvedConnection,
        known_hosts: &KnownHosts,
        interaction: Arc<dyn Interaction>,
    ) -> Option<SessionState> {
        match self.plan(connection) {
            Ok(Plan::Connection { route }) => {
                self.live_ssh(route, connection, known_hosts, interaction)
                    .await
            }
            Ok(Plan::Stream { route, target }) => {
                self.live_telnet(route, target, connection, known_hosts, interaction)
                    .await
            }
            Err(failure) => Some(SessionState::Failed { failure }),
        }
    }

    /// An SSH session: the connection to the server, then a shell with a PTY on it.
    async fn live_ssh(
        &mut self,
        route: RouteSpec,
        connection: &ResolvedConnection,
        known_hosts: &KnownHosts,
        interaction: Arc<dyn Interaction>,
    ) -> Option<SessionState> {
        let total = hops(connection);
        let (stages_sender, mut stages) = mpsc::unbounded_channel();
        let observer = move |stage: RouteStage| {
            let _ = stages_sender.send(stage);
        };
        let connecting = spelaion_transport::connect(&route, known_hosts, interaction, observer);
        let connected = self
            .while_connecting(connecting, Some(&mut stages), total)
            .await?;
        // The route's secrets go with it, now that it is up or failed.
        drop(route);
        let connected = match connected {
            Ok(connected) => connected,
            Err(error) => return Some(self.failed(&error)),
        };

        self.set_state(SessionState::Connecting {
            stage: ConnectStage::Opening,
        });
        let requested = self.size;
        let opening = open_shell(
            &connected,
            &connection.terminal.term_type,
            requested,
            connection.session.command.as_deref(),
        );
        let channel = match self.while_connecting(opening, None, total).await {
            Some(Ok(channel)) => channel,
            Some(Err(error)) => {
                let failed = self.failed(&error);
                connected.close().await;
                return Some(failed);
            }
            None => {
                connected.close().await;
                return None;
            }
        };
        if self.size != requested {
            let _ = channel
                .resize(self.size.cols.into(), self.size.rows.into())
                .await;
        }
        self.set_state(SessionState::Connected);
        self.connected(&connected, channel).await
    }

    /// A Telnet session (ADR-012): a byte stream to the device over the route, and the
    /// negotiation over it. Nothing is typed for the person: the device asks, and they answer
    /// in the terminal.
    async fn live_telnet(
        &mut self,
        route: RouteSpec,
        target: Target,
        connection: &ResolvedConnection,
        known_hosts: &KnownHosts,
        interaction: Arc<dyn Interaction>,
    ) -> Option<SessionState> {
        let charset = match Charset::for_label(&connection.terminal.encoding) {
            Ok(charset) => charset,
            Err(unknown) => {
                return Some(SessionState::Failed {
                    failure: Failure {
                        stage: self.stage(),
                        kind: FailureKind::Other,
                        message: unknown.to_string(),
                    },
                });
            }
        };
        let total = hops(connection);
        let (stages_sender, mut stages) = mpsc::unbounded_channel();
        let observer = move |stage: RouteStage| {
            let _ = stages_sender.send(stage);
        };
        let opening =
            spelaion_transport::open_stream(&route, known_hosts, &target, interaction, observer);
        let opened = self
            .while_connecting(opening, Some(&mut stages), total)
            .await?;
        // The route's secrets go with it, now that it is up or failed.
        drop(route);
        let stream = match opened {
            Ok(stream) => stream,
            Err(error) => return Some(self.failed(&error)),
        };
        let mut negotiation = Negotiation::new(&connection.terminal.term_type, self.size);
        let first = negotiation.start();
        let (reader, writer) = tokio::io::split(stream);
        let mut link = TelnetLink {
            writer,
            negotiation,
            charset,
        };
        self.set_state(SessionState::Connected);
        if let Err(error) = link.writer.write_all(&first).await {
            return Some(SessionState::Disconnected {
                reason: DisconnectReason::Lost {
                    message: error.to_string(),
                },
            });
        }
        self.telnet_connected(reader, link).await
    }

    /// The route for the transport, with its secrets read: a connection to an SSH server, or
    /// a stream to a Telnet device.
    fn plan(&self, connection: &ResolvedConnection) -> Result<Plan, Failure> {
        let stage = self.stage();
        let secrets = read_secrets(connection).map_err(|message| Failure {
            stage,
            kind: FailureKind::Other,
            message,
        })?;
        Ok(route::plan(connection, secrets))
    }

    /// Waits for `work` while still answering the core: views attach, acknowledge and resize
    /// meanwhile, and each part of the route that starts moves the state on. `None` if the
    /// person closed the session first; `work` is then dropped, which abandons it.
    async fn while_connecting<F: Future>(
        &mut self,
        work: F,
        mut stages: Option<&mut mpsc::UnboundedReceiver<RouteStage>>,
        total: usize,
    ) -> Option<F::Output> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                // A stage reported before `work` finished is read before its result, so a
                // failure is placed on the part of the route that failed.
                biased;
                Some(stage) = next_stage(&mut stages) => {
                    let stage = match stage {
                        RouteStage::Proxy => ConnectStage::Proxy,
                        RouteStage::Hop(index) => ConnectStage::Hop { index, total },
                    };
                    self.set_state(SessionState::Connecting { stage });
                }
                command = self.commands.recv() => match command {
                    None | Some(Command::Close) => return None,
                    Some(command) => self.without_a_program(command),
                },
                done = &mut work => return Some(done),
            }
        }
    }

    /// The shell runs: its output goes to the views, input and sizes to it. Returns the state
    /// it ended in, or `None` if the person closed the session.
    async fn connected(
        &mut self,
        connection: &Connection,
        mut channel: SessionChannel,
    ) -> Option<SessionState> {
        let mut exit_status = None;
        loop {
            // The slowest view holds the session back: nothing is read from the network,
            // which is what slows the server.
            let held_back = self.views.held_back(self.output.end());
            tokio::select! {
                biased;
                command = self.commands.recv() => match command {
                    None | Some(Command::Close) => {
                        channel.close().await;
                        connection.close().await;
                        return None;
                    }
                    Some(command) => self.with_the_program(command, &channel).await,
                },
                event = channel.next(), if !held_back => match event {
                    Some(ChannelEvent::Data(bytes) | ChannelEvent::Stderr(bytes)) => {
                        self.emit(&bytes);
                    }
                    Some(ChannelEvent::ExitStatus(status)) => exit_status = Some(status),
                    Some(ChannelEvent::ExitSignal { .. } | ChannelEvent::Eof) => {}
                    None => break,
                },
            }
        }
        let reason = why_it_ended(connection, exit_status).await;
        connection.close().await;
        Some(SessionState::Disconnected { reason })
    }

    /// The Telnet stream is open: what the device sends goes through the negotiation, then
    /// to the views; input and sizes go to it. Returns the state it ended in, or `None` if the
    /// person closed the session.
    async fn telnet_connected(
        &mut self,
        mut reader: ReadHalf<ByteStream>,
        mut link: TelnetLink,
    ) -> Option<SessionState> {
        let mut buffer = vec![0u8; TELNET_READ_BYTES];
        loop {
            // The slowest view holds the session back: nothing is read from the network.
            let held_back = self.views.held_back(self.output.end());
            tokio::select! {
                biased;
                command = self.commands.recv() => match command {
                    None | Some(Command::Close) => {
                        let _ = link.writer.shutdown().await;
                        return None;
                    }
                    Some(command) => self.with_telnet(command, &mut link).await,
                },
                read = reader.read(&mut buffer), if !held_back => match read {
                    // The device closed the connection: the person logged out.
                    Ok(0) => {
                        return Some(SessionState::Disconnected {
                            reason: DisconnectReason::Ended { exit_status: None },
                        });
                    }
                    Ok(read) => {
                        let received = link.negotiation.receive(&buffer[..read]);
                        if !received.reply.is_empty() {
                            // A failed write is the connection ending, which the read reports.
                            let _ = link.writer.write_all(&received.reply).await;
                        }
                        if !received.data.is_empty() {
                            let text = link.charset.decode(&received.data);
                            self.emit(&text);
                        }
                    }
                    Err(error) => {
                        return Some(SessionState::Disconnected {
                            reason: DisconnectReason::Lost {
                                message: error.to_string(),
                            },
                        });
                    }
                },
            }
        }
    }

    /// A command while a Telnet stream is open: the same rules as a shell's, with what is
    /// typed encoded and escaped for the device, and a size told only if it agreed to hear it.
    async fn with_telnet(&mut self, command: Command, link: &mut TelnetLink) {
        match command {
            Command::Write { bytes, origin } => {
                if !self.views.may_speak(origin) {
                    return;
                }
                if let InputOrigin::View(view) = origin
                    && let Some(size) = self.views.size(view)
                {
                    self.take_telnet_size(size, link).await;
                }
                let encoded = link.charset.encode(&bytes);
                let escaped = link.negotiation.send(&encoded);
                let _ = link.writer.write_all(&escaped).await;
            }
            Command::Resize { view, size } => {
                if self.views.set_size(view, size) {
                    self.take_telnet_size(size, link).await;
                }
            }
            Command::Attach { .. }
            | Command::Detach { .. }
            | Command::Acknowledge { .. }
            | Command::Focus { .. }
            | Command::Close => self.about_views(command),
        }
    }

    async fn take_telnet_size(&mut self, size: TerminalSize, link: &mut TelnetLink) {
        if size != self.size {
            self.set_size(size);
            let told = link.negotiation.resize(size);
            if !told.is_empty() {
                let _ = link.writer.write_all(&told).await;
            }
        }
    }

    /// Disconnected or failed: views still come and go, until the person closes it.
    async fn wait_for_the_person(&mut self) {
        while let Some(command) = self.commands.recv().await {
            match command {
                Command::Close => return,
                command => self.without_a_program(command),
            }
        }
    }

    /// A command while there is no program to reach: input is dropped, a size is kept for
    /// when there is one.
    fn without_a_program(&mut self, command: Command) {
        match command {
            Command::Write { .. } => {}
            Command::Resize { view, size } => {
                if self.views.set_size(view, size) {
                    self.set_size(size);
                }
            }
            Command::Attach { .. }
            | Command::Detach { .. }
            | Command::Acknowledge { .. }
            | Command::Focus { .. }
            | Command::Close => self.about_views(command),
        }
    }

    /// A command while the shell runs.
    async fn with_the_program(&mut self, command: Command, channel: &SessionChannel) {
        match command {
            Command::Write { bytes, origin } => {
                if !self.views.may_speak(origin) {
                    return;
                }
                // The view typed in is the one the person last used: the session takes its
                // size.
                if let InputOrigin::View(view) = origin
                    && let Some(size) = self.views.size(view)
                {
                    self.take_size(size, channel).await;
                }
                // A failed write is the connection ending, which the channel reports next.
                let _ = channel.write(&bytes).await;
            }
            Command::Resize { view, size } => {
                if self.views.set_size(view, size) {
                    self.take_size(size, channel).await;
                }
            }
            Command::Attach { .. }
            | Command::Detach { .. }
            | Command::Acknowledge { .. }
            | Command::Focus { .. }
            | Command::Close => self.about_views(command),
        }
    }

    /// Attaching, detaching, acknowledging and focusing: the same in every state.
    fn about_views(&mut self, command: Command) {
        match command {
            Command::Attach { view, sink } => {
                if !self
                    .views
                    .attach(view, sink, &self.state, &self.output, &self.screen)
                {
                    self.forget(&[view]);
                }
            }
            Command::Detach { view } => self.views.detach(view),
            Command::Acknowledge { view, offset } => {
                self.views.acknowledge(view, offset, self.output.end());
            }
            Command::Focus { view } => self.views.focus(view),
            // The callers handle these first.
            Command::Resize { .. } | Command::Write { .. } | Command::Close => {}
        }
    }

    async fn take_size(&mut self, size: TerminalSize, channel: &SessionChannel) {
        if size != self.size {
            self.set_size(size);
            let _ = channel.resize(size.cols.into(), size.rows.into()).await;
        }
    }

    /// The session's size, and its copy of the screen's with it: never one apart from the
    /// other.
    fn set_size(&mut self, size: TerminalSize) {
        self.size = size;
        self.screen.resize(size);
    }

    /// Output from the program: kept, drawn on the copy of the screen, and sent to every
    /// view.
    fn emit(&mut self, bytes: &[u8]) {
        self.screen.feed(self.output.end(), bytes);
        for batch in self.output.push(bytes) {
            let gone = self.views.output(&batch);
            self.forget(&gone);
        }
    }

    /// Moves to `next`, if the lifecycle allows it, and tells the views and the core.
    fn set_state(&mut self, next: SessionState) {
        if self.state == next {
            return;
        }
        if !self.state.may_become(&next) {
            debug_assert!(false, "{:?} may not become {next:?}", self.state);
            return;
        }
        self.state = next.clone();
        let gone = self.views.state(&next);
        self.forget(&gone);
        if let Some(core) = self.core.upgrade() {
            core.changed(CoreEvent::SessionChanged {
                session: self.session,
                state: next,
            });
        }
    }

    /// Closed: the views are told and detached, and the session is removed.
    fn finish(&mut self) {
        self.set_state(SessionState::Closed);
        let views = self.views.detach_all();
        if let Some(core) = self.core.upgrade() {
            core.forget_views(&views);
            core.changed(CoreEvent::SessionRemoved {
                session: self.session,
            });
        }
    }

    fn forget(&self, views: &[ViewId]) {
        if let Some(core) = self.core.upgrade() {
            core.forget_views(views);
        }
    }

    /// The part of connecting the session is on.
    fn stage(&self) -> ConnectStage {
        match &self.state {
            SessionState::Connecting { stage } => *stage,
            SessionState::Connected
            | SessionState::Disconnected { .. }
            | SessionState::Failed { .. }
            | SessionState::Closed => ConnectStage::Opening,
        }
    }

    /// The failure for a transport error, on the part of the route the session was on.
    fn failed(&self, error: &TransportError) -> SessionState {
        let kind = match error {
            TransportError::Connect { .. } => FailureKind::Unreachable,
            TransportError::HostKeyChanged {
                host, file, line, ..
            } => FailureKind::HostKeyChanged {
                stored: StoredKey {
                    host: host.clone(),
                    file: file.clone(),
                    line: *line,
                },
            },
            TransportError::HostKeyRevoked {
                host, file, line, ..
            } => FailureKind::HostKeyRevoked {
                stored: StoredKey {
                    host: host.clone(),
                    file: file.clone(),
                    line: *line,
                },
            },
            TransportError::HostKeyRejected { .. } => FailureKind::HostKeyRejected,
            TransportError::Auth { .. } => FailureKind::Authentication,
            TransportError::Cancelled => FailureKind::Cancelled,
            TransportError::Timeout { .. } => FailureKind::Timeout,
            TransportError::Proxy { .. } => FailureKind::Proxy,
            TransportError::SessionRefused { .. } => FailureKind::SessionRefused,
            // A Telnet device the stream could not reach.
            TransportError::Target { .. } => FailureKind::Unreachable,
            TransportError::Hop { .. } | TransportError::Other(_) => FailureKind::Other,
        };
        SessionState::Failed {
            failure: Failure {
                stage: self.stage(),
                kind,
                // The transport's messages name the hop and hold no secret.
                message: error.to_string(),
            },
        }
    }
}

/// A Telnet session's way to its device: the stream's writing half, the negotiation, and the
/// device's character encoding.
struct TelnetLink {
    writer: WriteHalf<ByteStream>,
    negotiation: Negotiation,
    charset: Charset,
}

/// The next stage reported, or never when there is nothing to report them.
async fn next_stage(
    stages: &mut Option<&mut mpsc::UnboundedReceiver<RouteStage>>,
) -> Option<RouteStage> {
    match stages {
        Some(stages) => stages.recv().await,
        None => std::future::pending().await,
    }
}

/// A session channel with a PTY of `size`, running the shell or `command`.
async fn open_shell(
    connection: &Connection,
    term: &str,
    size: TerminalSize,
    command: Option<&str>,
) -> Result<SessionChannel, TransportError> {
    let mut channel = connection.open_session().await?;
    channel
        .request_pty(term, size.cols.into(), size.rows.into())
        .await?;
    match command {
        Some(command) => channel.exec(command).await?,
        None => channel.shell().await?,
    }
    Ok(channel)
}

/// Why a shell channel closed: the program ended (the server said how), or the connection was
/// lost under it.
async fn why_it_ended(connection: &Connection, exit_status: Option<u32>) -> DisconnectReason {
    if exit_status.is_some() {
        return DisconnectReason::Ended { exit_status };
    }
    let state = match connection.state() {
        ConnectionState::Up => tokio::time::timeout(DOWN_GRACE, connection.ended())
            .await
            .unwrap_or(ConnectionState::Up),
        ended @ (ConnectionState::Down { .. } | ConnectionState::Closed) => ended,
    };
    match state {
        ConnectionState::Down { reason } => DisconnectReason::Lost { message: reason },
        ConnectionState::Up | ConnectionState::Closed => DisconnectReason::Ended { exit_status },
    }
}

/// The secrets of a connection's route, read from the configuration's references. A password
/// to be asked is left out: the transport asks for it through the session's interaction.
fn read_secrets(connection: &ResolvedConnection) -> Result<RouteSecrets, String> {
    let proxy = match &connection.route.proxy {
        Some(proxy) => read(proxy.password.as_ref(), || format!("proxy {}", proxy.host))?,
        None => None,
    };
    let mut hops = Vec::with_capacity(connection.route.hops.len());
    for (index, hop) in connection.route.hops.iter().enumerate() {
        hops.push(read(hop.password.as_ref(), || {
            format!("hop {} ({})", index + 1, hop.host)
        })?);
    }
    let server = match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => read(server.password.as_ref(), || {
            format!("hop {} ({})", connection.route.hops.len() + 1, server.host)
        })?,
        ResolvedEndpoint::Telnet { .. } => None,
    };
    Ok(RouteSecrets {
        proxy,
        hops,
        server,
    })
}

/// One secret's value. `whose` names, in the person's terms, what it is the password of.
fn read(
    reference: Option<&SecretRef>,
    whose: impl Fn() -> String,
) -> Result<Option<Secret>, String> {
    let not_yet = |place: &str| {
        Err(format!(
            "{}: reading a password from {place} is not available yet in this version",
            whose()
        ))
    };
    match reference {
        None | Some(SecretRef::Prompt) => Ok(None),
        Some(SecretRef::Env { variable }) => match std::env::var(variable) {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(_) => Err(format!(
                "{}: the environment variable {variable} holds no password",
                whose()
            )),
        },
        Some(SecretRef::Keychain { .. }) => not_yet("the system keychain"),
        Some(SecretRef::OnePassword { .. }) => not_yet("1Password"),
        Some(SecretRef::Command { .. }) => not_yet("a command"),
    }
}
