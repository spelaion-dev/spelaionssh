//! A session's actor (ADR-004): one tokio task per session that owns its shell channel (or
//! its Telnet stream, ADR-012), its recent output and its views, and is spoken to through a
//! channel. The SSH connection the channel is on belongs to the route's actor
//! ([`crate::routes`]), which shares it with the server's other sessions (ADR-021).
//!
//! Its life is [`SessionState`], moved only as [`SessionState::may_become`] allows. It
//! connects once; a connection that ends leaves it disconnected, where it waits for the
//! person. Nothing reconnects on its own here, and nothing typed is kept to be sent again:
//! input that cannot reach the program when it arrives is dropped.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use spelaion_transport::{
    ByteStream, ChannelEvent, Connection, ConnectionState, Interaction, RouteSpec, RouteStage,
    SessionChannel, Target, TransportError,
};
use spelaionssh_config::{ResolvedConnection, ResolvedEndpoint};
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::mpsc;

use crate::before_connect::{Ran, Stopped};
use crate::charset::Charset;
use crate::connection_log::{self, Lines, Recorder};
use crate::container_shell::{self, ShellMark};
use crate::containers::InContainer;
use crate::core::CoreRef;
use crate::event::{CoreEvent, SessionNotice};
use crate::first_size::{EarlySize, FirstSize};
use crate::local::LocalContainer;
use crate::login_commands::LoginCommands;
use crate::output::RecentOutput;
use crate::pacing::{self, Typing};
use crate::route::{self, Plan};
use crate::routes::{Asker, BeforeRun, Opened, Routes, Step, Unavailable};
use crate::saved_secrets::read_theirs;
use crate::screen::ScreenCopy;
use crate::secrets::{Keychain, KeychainInteraction, Programs};
use crate::server_figures::panes::Seat;
use crate::session::{
    ConnectStage, DisconnectReason, FailedHop, FailedPlace, Failure, FailureKind, LifeId,
    LoginTried, ProxyProblem, SessionId, SessionState, StoredKey, TerminalSize, ViewId,
};
use crate::session_log::LogFile;
use crate::telnet::Negotiation;
use crate::under_way::UpdateInstalling;
use crate::view::{InputOrigin, ViewSink};
use crate::views::Views;

/// How long a channel that closed with no exit status waits for its connection to say it
/// went down, to tell a lost connection from a session the server ended.
const DOWN_GRACE: Duration = Duration::from_secs(1);

/// How long a local program's last output, already on its way, is waited for after it ended.
const LOCAL_LAST_OUTPUT: Duration = Duration::from_millis(200);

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
    /// What the person typed in a view of a member of this session's input group, that
    /// member included (ADR-009): written if the session is connected, dropped otherwise.
    /// Only the core makes one (`Shared::repeat`), after the member let it through.
    FromGroup {
        bytes: Arc<[u8]>,
    },
    /// Connect again, as the person asked: only from disconnected or failed.
    Reconnect(Box<Again>),
    /// Start a local session's program again, as the person asked (SSH-92): only from
    /// disconnected or failed.
    Restart,
    Close,
}

/// What a session reconnects with: its connection resolved again, and whoever asked.
pub(crate) struct Again {
    pub(crate) connection: ResolvedConnection,
    pub(crate) interaction: Arc<dyn Interaction>,
}

/// Written into the stream before a session connects again: whatever the program that was
/// lost left on (keys, mouse, pasting, a hidden cursor) is reset, and the new output starts on
/// a line of its own, below the old one, which stays as history.
const AGAIN: &[u8] =
    b"\x1b[0m\x1b[?25h\x1b[?1l\x1b>\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\r\n";

/// Everything a session starts with.
pub(crate) struct Start {
    pub(crate) session: SessionId,
    pub(crate) connection: ResolvedConnection,
    pub(crate) routes: Routes,
    /// The person's own folder.
    pub(crate) personal: PathBuf,
    pub(crate) keychain: Arc<dyn Keychain>,
    pub(crate) programs: Arc<dyn Programs>,
    pub(crate) interaction: Arc<dyn Interaction>,
    pub(crate) size: TerminalSize,
    pub(crate) recent_output_bytes: usize,
    pub(crate) commands: mpsc::UnboundedReceiver<Command>,
    /// Its connection log, which the core lists.
    pub(crate) log: Lines,
    pub(crate) core: CoreRef,
    pub(crate) typing: Arc<Typing>,
    /// A container or pod session's container (SSH-94, SSH-104): asked about when its program
    /// ends.
    pub(crate) container: Option<crate::containers::InContainer>,
}

/// The state a session opens in: running the person's tool before connecting, when its server
/// names one (ADR-018); else connecting, on the first part of its route.
pub(crate) fn first_state(connection: &ResolvedConnection) -> SessionState {
    match &connection.before_connect {
        Some(before) => SessionState::Connecting {
            stage: ConnectStage::BeforeConnect {
                tool: before.name.clone(),
            },
        },
        None => route_state(connection),
    }
}

/// Connecting, on the first part of the route.
fn route_state(connection: &ResolvedConnection) -> SessionState {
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

/// The host of the connection's server, as its log file's name holds it.
fn host_of(connection: &ResolvedConnection) -> &str {
    match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => &server.host,
        ResolvedEndpoint::Telnet { host, .. } => host,
    }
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
        routes,
        personal,
        keychain,
        programs,
        interaction,
        size,
        recent_output_bytes,
        commands,
        log,
        core,
        typing,
        container,
    } = start;
    let recorder = Recorder::new(session, log, core.clone());
    let mut actor = Actor {
        session,
        recorder,
        core,
        commands,
        state: first_state(&connection),
        routes,
        output: RecentOutput::new(recent_output_bytes),
        screen: ScreenCopy::new(size),
        views: Views::default(),
        size,
        charset: Charset::Utf8,
        log: None,
        typing,
        last_sent: None,
        after_answer: crate::settle::AfterAnswer::default(),
        after_conpty: crate::settle::AfterConPtyOutput::default(),
        first_size: FirstSize::Settled,
        container,
        group_typed: None,
        login: LoginCommands::after_login(&[], Instant::now()),
        figures: None,
    };
    let mut connection = connection;
    let mut interaction = interaction;
    // Each turn is one life of the session: it connects, runs and stops. Only the person
    // starts another (`Core::reconnect`); nothing typed in the last one is sent again.
    while let Some(stopped) = actor
        .live(
            &connection,
            &personal,
            keychain.clone(),
            programs.clone(),
            interaction,
        )
        .await
    {
        // The life's log ends with it: what was written is flushed, and the next life, if the
        // person starts one, writes a file of its own.
        actor.log = None;
        actor.recorder.stopped(&stopped);
        actor.set_state(stopped);
        let Some(again) = actor.wait_for_the_person().await else {
            break;
        };
        connection = again.connection;
        interaction = again.interaction;
        actor.again(&connection);
    }
    actor.finish();
}

/// Everything a local session starts with (SSH-92): its program, already found on this
/// machine.
pub(crate) struct StartLocal {
    pub(crate) session: SessionId,
    pub(crate) program: std::path::PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) env: Vec<(String, String)>,
    /// What it opens in a container or a pod, when it is an engine's client.
    pub(crate) container: Option<LocalContainer>,
    /// Where it starts; `None` for this process's own directory.
    pub(crate) directory: Option<PathBuf>,
    pub(crate) routes: Routes,
    pub(crate) size: TerminalSize,
    pub(crate) recent_output_bytes: usize,
    pub(crate) commands: mpsc::UnboundedReceiver<Command>,
    /// Its connection log, which the core lists.
    pub(crate) log: Lines,
    pub(crate) core: CoreRef,
    pub(crate) typing: Arc<Typing>,
}

/// A local session's task (SSH-92), until it is closed or the core is gone. Each turn is one
/// life of its program; only the person starts another.
pub(crate) async fn run_local(start: StartLocal) {
    let StartLocal {
        session,
        program,
        args,
        env,
        container,
        directory,
        routes,
        size,
        recent_output_bytes,
        commands,
        log,
        core,
        typing,
    } = start;
    let recorder = Recorder::new(session, log, core.clone());
    let mut actor = Actor {
        session,
        recorder,
        core,
        commands,
        state: SessionState::Connecting {
            stage: ConnectStage::Opening,
        },
        routes,
        output: RecentOutput::new(recent_output_bytes),
        screen: ScreenCopy::new(size),
        views: Views::default(),
        size,
        charset: Charset::Utf8,
        log: None,
        typing,
        last_sent: None,
        after_answer: crate::settle::AfterAnswer::default(),
        after_conpty: crate::settle::AfterConPtyOutput::default(),
        first_size: FirstSize::Settled,
        container: None,
        group_typed: None,
        login: LoginCommands::after_login(&[], Instant::now()),
        figures: None,
    };
    while let Some(stopped) = actor
        .live_local(
            &program,
            &args,
            &env,
            container.as_ref(),
            directory.as_deref(),
        )
        .await
    {
        actor.recorder.stopped(&stopped);
        actor.set_state(stopped);
        if !actor.wait_for_restart().await {
            break;
        }
        actor.again_local();
    }
    actor.finish();
}

struct Actor {
    session: SessionId,
    /// Its connection log (TERM-12).
    recorder: Recorder,
    core: CoreRef,
    commands: mpsc::UnboundedReceiver<Command>,
    state: SessionState,
    /// The server's connections, shared with its other sessions.
    routes: Routes,
    output: RecentOutput,
    /// The copy of the screen of ADR-020, at `size`.
    screen: ScreenCopy,
    views: Views,
    /// The session's one size: that of the view the person last typed in or resized. Only
    /// [`Actor::set_size`] changes it.
    size: TerminalSize,
    /// The server's character encoding (`terminal.encoding`): what it sends is decoded to
    /// UTF-8 before the screen copy and the views, and what is typed is encoded for it.
    charset: Charset,
    /// This life's session log (TERM-8), when its connection's log is on: the server's output
    /// only, never what is typed.
    log: Option<LogFile>,
    /// The person's last key, shared by every session: while another session is typed into,
    /// this one sends at a gentler pace (`pacing`, SSH-112).
    typing: Arc<Typing>,
    /// When this session last sent the views a batch.
    last_sent: Option<Instant>,
    /// The last cursor position answer a view sent: the input right after it waits a moment,
    /// so a shell that drops keys right after it (BusyBox's) gets them (SSH-184).
    after_answer: crate::settle::AfterAnswer,
    /// Behind ConPTY, the program's last output: the first input after the start or an Enter
    /// waits a moment after it, as after an answer ConPTY gave itself (SSH-214).
    after_conpty: crate::settle::AfterConPtyOutput,
    /// This life's size, sent once more, or only then, when a container's shell was resized as it
    /// opened: its engine's client may miss it before (SSH-347, SSH-396).
    first_size: FirstSize,
    /// A container or pod session's container (SSH-94, SSH-104): asked about when its program
    /// ends.
    container: Option<crate::containers::InContainer>,
    /// When its input group last gave it what the person typed: for a moment after, it is
    /// typed into as much as the member typed in, and keeps its full pace (SSH-112).
    group_typed: Option<Instant>,
    /// Its place at the reader of its server's CPU, memory and disk (ADR-041), while its
    /// terminal is connected.
    figures: Option<Seat>,
    /// This life's login commands (TERM-11, SSH-73), until they are sent: set by each SSH
    /// login, and by nothing else.
    login: LoginCommands,
}

/// A session's host key offers, followed from its connection. Dropped with the session's life:
/// what it offers goes with the connection.
struct OfferingHostKeys {
    session: SessionId,
    core: CoreRef,
    task: tokio::task::JoinHandle<()>,
    /// Whether it ended; held while offering, so the task offers nothing after the end took
    /// the offers away.
    ended: Arc<std::sync::Mutex<bool>>,
}

impl Drop for OfferingHostKeys {
    fn drop(&mut self) {
        self.task.abort();
        let mut ended = self
            .ended
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *ended = true;
        if let Some(core) = self.core.upgrade() {
            core.offer_host_keys(self.session, Vec::new());
        }
    }
}

impl Actor {
    /// Connects, opens the shell (or the Telnet stream) and runs it until it ends. Returns the
    /// state it stopped in (failed or disconnected), or `None` if the person closed the
    /// session.
    async fn live(
        &mut self,
        connection: &ResolvedConnection,
        personal: &Path,
        keychain: Arc<dyn Keychain>,
        programs: Arc<dyn Programs>,
        interaction: Arc<dyn Interaction>,
    ) -> Option<SessionState> {
        if let Some(refused) = self.life_refused() {
            return Some(refused);
        }
        self.log = connection.log.as_ref().map(|log| {
            let core = self.core.clone();
            let session = self.session;
            LogFile::start(log, &connection.name, host_of(connection), move |message| {
                if let Some(core) = core.upgrade() {
                    core.changed(CoreEvent::SessionLogFailed { session, message });
                }
            })
        });
        self.charset = match Charset::for_label(&connection.terminal.encoding) {
            Ok(charset) => charset,
            Err(unknown) => {
                return Some(SessionState::Failed {
                    failure: Failure {
                        stage: self.stage(),
                        kind: FailureKind::UnknownEncoding {
                            encoding: unknown.0.clone(),
                        },
                        message: unknown.to_string(),
                    },
                });
            }
        };
        let ran_before = match self.before_connect(connection, &interaction).await {
            Ok(ran) => ran,
            Err(stopped) => {
                return stopped.map(|failure| SessionState::Failed { failure: *failure });
            }
        };
        let (plan, remember_in) = match self.plan(connection, personal, &keychain, &programs).await
        {
            Ok(planned) => planned,
            Err(failure) => return Some(SessionState::Failed { failure: *failure }),
        };
        // A password typed for a hop whose reference is the keychain is remembered there, once
        // the server accepted it, if the files still have that server there.
        let (folder, opened) = (personal.to_path_buf(), connection.clone());
        let remembering = Arc::new(
            KeychainInteraction::new(interaction, keychain, remember_in)
                .only_while(move |hop| crate::saved_secrets::is_still_at(&folder, &opened, hop)),
        );
        let interaction: Arc<dyn Interaction> = remembering.clone();
        match plan {
            Plan::Connection { route } => {
                // Ran just now and shown here: not again for this connection. Else, when the
                // route's connection has gone meanwhile (or a second one opens), its actor runs
                // it, and its output comes with the failure it causes.
                let before = match ran_before {
                    true => BeforeRun::Ran,
                    false => match self.core.upgrade() {
                        Some(core) => BeforeRun::Runs {
                            personal: core.personal_folder(),
                        },
                        None => return None,
                    },
                };
                self.live_ssh(route, connection, interaction, &remembering, before)
                    .await
            }
            Plan::Stream { route, target } => {
                self.live_telnet(route, target, connection, interaction, &remembering)
                    .await
            }
        }
    }

    /// Runs the person's tool that runs before connecting, when the server names one
    /// (ADR-018) and its route has no connection up (a route already up does not run it
    /// again, SSH-180), then moves on to the route. A team folder's first ask for a given tool
    /// is put to the person, and a yes is kept in their own folder. Its output is shown in the
    /// terminal, never logged. `Ok(true)` when it ran just now: the route then opens without
    /// running it again. `Err` with why the session failed, or `None` if the person closed it
    /// meanwhile.
    async fn before_connect(
        &mut self,
        connection: &ResolvedConnection,
        interaction: &Arc<dyn Interaction>,
    ) -> Result<bool, Option<Box<Failure>>> {
        let Some(before) = &connection.before_connect else {
            return Ok(false);
        };
        let routed = matches!(connection.endpoint, ResolvedEndpoint::Ssh { .. });
        if routed && self.routes.is_up(connection).await {
            self.set_state(route_state(connection));
            return Ok(false);
        }
        let stage = ConnectStage::BeforeConnect {
            tool: before.name.clone(),
        };
        self.set_state(SessionState::Connecting {
            stage: stage.clone(),
        });
        let Some(personal) = self.core.upgrade().map(|core| core.personal_folder()) else {
            return Err(None);
        };
        let preparing = crate::before_connect::prepare(connection, &personal, interaction.as_ref());
        // Closing the session drops the run, which kills the tool.
        let Some(prepared) = self.while_connecting(preparing, None, 0).await else {
            return Err(None);
        };
        let ran = match &prepared {
            Ok(ran) => ran.as_ref(),
            Err(stopped) => stopped.ran.as_ref(),
        };
        if let Some(ran) = ran {
            self.show_ran(ran);
        }
        match prepared {
            Ok(_) => {
                self.set_state(route_state(connection));
                Ok(true)
            }
            Err(stopped) => {
                let message = crate::before_connect::failure_message(&stopped.kind);
                Err(Some(Box::new(Failure {
                    stage,
                    kind: stopped.kind,
                    message,
                })))
            }
        }
    }

    /// What a program that ran before connecting wrote: shown, and never logged. It goes past the
    /// session's log, which holds the server's output.
    fn show_ran(&mut self, ran: &Ran) {
        let shown = crate::before_connect::for_the_terminal(ran);
        if !shown.is_empty() {
            self.emit_utf8(&shown);
        }
    }

    /// Runs the program of the person's network profile (ADR-046) before a Telnet device's route,
    /// which no route actor opens. `Err` with what stopped it, or `None` if the person closed the
    /// session meanwhile, which stops the program.
    async fn profile_program(
        &mut self,
        connection: &ResolvedConnection,
    ) -> Result<(), Option<Box<Stopped>>> {
        let Some(program) = &connection.route.before else {
            return Ok(());
        };
        self.set_state(SessionState::Connecting {
            stage: ConnectStage::ProfileProgram {
                profile: program.profile.clone(),
                program: program.written.clone(),
            },
        });
        let programs = self.routes.profile_programs().clone();
        let ran = self
            .while_connecting(programs.run(program), None, 0)
            .await
            .ok_or(None)?
            .map_err(Some)?;
        self.show_ran(&ran);
        self.set_state(route_state(connection));
        Ok(())
    }

    /// Tells the window of every password the person asked to remember that the keychain did
    /// not keep. The session goes on.
    fn report_not_saved(&self, remembering: &KeychainInteraction) {
        for failure in remembering.failures() {
            if let Some(core) = self.core.upgrade() {
                core.changed(CoreEvent::SecretNotSaved {
                    session: self.session,
                    message: failure.to_string(),
                });
            }
        }
    }

    /// An SSH session: a channel on the server's connection (connecting with `route` if it
    /// has none, and asking before a second one, ADR-021), then a shell with a PTY on it.
    async fn live_ssh(
        &mut self,
        route: RouteSpec,
        connection: &ResolvedConnection,
        interaction: Arc<dyn Interaction>,
        remembering: &KeychainInteraction,
        before: BeforeRun,
    ) -> Option<SessionState> {
        let total = hops(connection);
        let (steps_sender, mut steps) = mpsc::unbounded_channel();
        let routes = self.routes.clone();
        let (log, recording) = self.recorder.transport();
        // The route goes to the route's actor, which drops it, and its secrets, once the
        // request is answered.
        let request = routes.session(
            connection,
            route,
            Asker::Person,
            before,
            interaction,
            crate::routes::Watch {
                steps: Some(steps_sender),
                log: Some(Arc::new(log)),
            },
        );
        let opened = self
            .while_connecting(request, Some(&mut steps), total)
            .await;
        // What the connection tells from now on is other sessions' (ADR-021).
        connection_log::stop(&recording);
        let opened = opened?;
        self.report_not_saved(remembering);
        let opened = match opened {
            Ok(opened) => opened,
            Err(unavailable) => return Some(self.unavailable(unavailable)),
        };
        let Opened {
            channel,
            connection: shared,
            number,
            lease,
        } = opened;
        let own = lease.own(&shared);
        self.on_connection(number);
        self.recorder.line(format!(
            "the session's channel is on connection {number} of its server"
        ));
        self.announce_legacy_algorithms(&shared);
        self.announce_key_exchanges(&shared);
        // Offered while this life of the session lasts.
        let _offering = self.offer_host_keys(&shared);

        self.set_state(SessionState::Connecting {
            stage: ConnectStage::Opening,
        });
        // A container saved as a connection (SSH-96): found now, on the host's connection, and
        // opened instead of the host's shell. Found again on every reconnect.
        if let Some(saved) = &connection.container {
            let lookup = crate::containers::find_saved(&own, saved);
            let target = match self.while_connecting(lookup, None, total).await {
                Some(Ok(target)) => crate::containers::InContainer::Engine(target),
                Some(Err(problem)) => {
                    return Some(SessionState::Failed {
                        failure: Failure {
                            stage: ConnectStage::Opening,
                            message: problem.to_string(),
                            kind: FailureKind::SavedContainer { problem },
                        },
                    });
                }
                None => return None,
            };
            self.container = Some(target);
        }
        // A container's shell is marked for this life, so that closing the session ends it
        // (SSH-349).
        let mark = ShellMark::new();
        let inside;
        let connection = match &self.container {
            Some(target) => {
                inside = match crate::core::in_container(connection.clone(), target, mark) {
                    Ok(inside) => inside,
                    Err(error) => {
                        return Some(SessionState::Failed {
                            failure: Failure {
                                stage: ConnectStage::Opening,
                                kind: FailureKind::Other {
                                    detail: error.to_string(),
                                },
                                message: error.to_string(),
                            },
                        });
                    }
                };
                &inside
            }
            None => connection,
        };
        let shell = self.container.as_ref().and_then(|target| {
            let ends = target.end_command(mark)?;
            let core = self.core.upgrade()?;
            Some((ends, core.container_shells().starts(self.session)))
        });
        let requested = self.size;
        let x_server = self
            .core
            .upgrade()
            .map(|core| (core.x_server(), core.life(self.session)));
        let starting = start_shell(channel, &own, connection, requested, x_server);
        // A channel that does not start is dropped here, and then its lease: the connection
        // closes if it was its last.
        let channel = match self.while_connecting(starting, None, total).await {
            Some(Ok((channel, notices))) => {
                self.announce_notices(notices);
                channel
            }
            Some(Err(error)) => return Some(self.failed(&error)),
            // Closed as it opened: its command may have been sent.
            None => {
                if let Some((ends, open)) = shell {
                    container_shell::end_on_host(own, lease, ends, open, self.recorder.clone());
                }
                return None;
            }
        };
        self.first_size = first_size(self.container.as_ref().and_then(InContainer::early_size));
        if self.size != requested && self.first_size.resized(Instant::now()) {
            let _ = channel
                .resize(self.size.cols.into(), self.size.rows.into())
                .await;
        }
        self.set_state(SessionState::Connected);
        // This login's commands, and only this one's: a view that attaches, a window that
        // moves or a reconnect nobody asked for (there is none) sends nothing.
        self.login = LoginCommands::after_login(&connection.session.login_commands, Instant::now());
        // Of the host itself: in a container or a pod its figures would mislead.
        if self.container.is_none()
            && let Some(core) = self.core.upgrade()
        {
            self.figures = Seat::take(&core, self.session, connection, &lease);
        }
        let stopped = self.connected(&shared, channel).await;
        self.figures = None;
        let Some(stopped) = stopped else {
            if let Some((ends, open)) = shell {
                container_shell::end_on_host(own, lease, ends, open, self.recorder.clone());
            }
            return None;
        };
        let stopped = match (stopped, &self.container) {
            (
                SessionState::Disconnected {
                    reason: DisconnectReason::Ended { exit_status },
                },
                Some(target),
            ) => SessionState::Disconnected {
                reason: container_reason(&own, target, exit_status).await,
            },
            (stopped, _) => stopped,
        };
        drop(lease);
        Some(stopped)
    }

    /// What the session's options did, said once (SSH-71): nothing for a session with nothing
    /// to say.
    fn announce_notices(&self, notices: Vec<SessionNotice>) {
        if notices.is_empty() {
            return;
        }
        if let Some(core) = self.core.upgrade() {
            core.changed(CoreEvent::SessionNotices {
                session: self.session,
                notices,
            });
        }
    }

    /// Never silent (ADR-019): a session whose connection agreed a legacy algorithm says so,
    /// naming it, as soon as the connection is up and before its terminal opens. With the
    /// switch on and a server that offers better, nothing is said.
    fn announce_legacy_algorithms(&self, connection: &Connection) {
        let algorithms = connection
            .algorithms()
            .map(|agreed| agreed.legacy())
            .unwrap_or_default();
        if algorithms.is_empty() {
            return;
        }
        if let Some(core) = self.core.upgrade() {
            core.changed(CoreEvent::LegacyAlgorithms {
                session: self.session,
                algorithms,
            });
        }
    }

    /// What each hop's key exchange was, which host key its server proved itself with and how
    /// the person logged in there, each post-quantum or not (AUTH-10, ADR-029): said of every
    /// session over SSH, so the person can see it and be warned where one is classical.
    fn announce_key_exchanges(&self, connection: &Connection) {
        let exchanges: Vec<crate::HopKeyExchange> = connection
            .hop_algorithms()
            .into_iter()
            .zip(connection.hop_keys())
            .enumerate()
            .filter_map(|(hop, (agreed, keys))| {
                let (agreed, keys) = (agreed?, keys?);
                Some(crate::HopKeyExchange {
                    hop: u32::try_from(hop + 1).unwrap_or(u32::MAX),
                    post_quantum: agreed.post_quantum_key_exchange(),
                    name: agreed.kex,
                    host_key: keys.host_key.into(),
                    login: keys.login.into(),
                })
            })
            .collect();
        if exchanges.is_empty() {
            return;
        }
        if let Some(core) = self.core.upgrade() {
            core.changed(CoreEvent::KeyExchanges {
                session: self.session,
                exchanges,
            });
        }
    }

    /// Offers the person each post-quantum host key the connection's servers prove (ADR-029), as
    /// they do, until what this returns is dropped. One a file pins already is not offered: the
    /// person may have added it from another session of this connection.
    fn offer_host_keys(&self, connection: &Connection) -> OfferingHostKeys {
        let mut proven = connection.proven_host_keys();
        let (session, core) = (self.session, self.core.clone());
        let ended = Arc::new(std::sync::Mutex::new(false));
        let over = ended.clone();
        let task = tokio::spawn(async move {
            loop {
                let mut keys = proven.borrow_and_update().clone();
                keys.retain(spelaion_transport::ProvenHostKey::still_offered);
                {
                    let over = over.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    match core.upgrade() {
                        Some(core) if !*over => core.offer_host_keys(session, keys),
                        Some(_) | None => return,
                    }
                }
                if proven.changed().await.is_err() {
                    return;
                }
            }
        });
        OfferingHostKeys {
            session: self.session,
            core: self.core.clone(),
            task,
            ended,
        }
    }

    /// A Telnet session (ADR-012): a byte stream to the device over the route, and the
    /// negotiation over it. Nothing is typed for the person: the device asks, and they answer
    /// in the terminal.
    async fn live_telnet(
        &mut self,
        route: RouteSpec,
        target: Target,
        connection: &ResolvedConnection,
        interaction: Arc<dyn Interaction>,
        remembering: &KeychainInteraction,
    ) -> Option<SessionState> {
        if let Err(stopped) = self.profile_program(connection).await {
            return stopped.map(|stopped| self.unavailable(Unavailable::BeforeConnect(stopped)));
        }
        let total = hops(connection);
        let (steps_sender, mut steps) = mpsc::unbounded_channel();
        let observer = move |stage: RouteStage| {
            let _ = steps_sender.send(Step::Route(stage));
        };
        let known_hosts = crate::route::known_hosts_for(self.routes.known_hosts(), connection);
        let (log, recording) = self.recorder.transport();
        let opening = spelaion_transport::open_stream_logged(
            &route,
            &known_hosts,
            &target,
            interaction,
            observer,
            log,
        );
        let opened = self
            .while_connecting(opening, Some(&mut steps), total)
            .await;
        // The stream's own route serves this session alone; once it is up, nothing more of it
        // is the log's.
        connection_log::stop(&recording);
        let opened = opened?;
        if opened.is_ok() {
            self.recorder
                .line(format!("connected to {}:{}", target.host, target.port));
        }
        // The route's secrets go with it, now that it is up or failed.
        drop(route);
        self.report_not_saved(remembering);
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
    /// The route for the transport, with its secrets read (`secrets::read_secrets_with`), and
    /// for each hop the keychain entry a password asked for it is remembered in. They are read
    /// on a thread of their own: a keychain, `op` or a password command may take a while.
    async fn plan(
        &self,
        connection: &ResolvedConnection,
        personal: &Path,
        keychain: &Arc<dyn Keychain>,
        programs: &Arc<dyn Programs>,
    ) -> Result<(Plan, Vec<Option<String>>), Box<Failure>> {
        let stage = self.stage();
        let failure = |kind: FailureKind, message: String| {
            Box::new(Failure {
                stage: stage.clone(),
                kind,
                message,
            })
        };
        let (owned, personal, keychain, programs) = (
            connection.clone(),
            personal.to_path_buf(),
            keychain.clone(),
            programs.clone(),
        );
        let read = tokio::task::spawn_blocking(move || {
            read_theirs(&owned, &personal, keychain.as_ref(), programs.as_ref())
        })
        .await
        .map_err(|_| {
            failure(
                FailureKind::SecretsStopped,
                "reading the route's passwords stopped".into(),
            )
        })?
        .map_err(|error| {
            failure(
                FailureKind::Secrets {
                    problem: error.failure(),
                },
                error.for_person(),
            )
        })?;
        Ok((route::plan(connection, read.secrets), read.remember_in))
    }

    /// Waits for `work` while still answering the core: views attach, acknowledge and resize
    /// meanwhile, and each step of opening the route moves the state on. `None` if the
    /// person closed the session first; `work` is then dropped, which abandons it.
    async fn while_connecting<F: Future>(
        &mut self,
        work: F,
        mut steps: Option<&mut mpsc::UnboundedReceiver<Step>>,
        total: usize,
    ) -> Option<F::Output> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                // A step reported before `work` finished is read before its result, so a
                // failure is placed on the part of the route that failed.
                biased;
                Some(step) = next_step(&mut steps) => {
                    let stage = match step {
                        Step::Program { profile, program } => {
                            ConnectStage::ProfileProgram { profile, program }
                        }
                        Step::ProgramEnded(ran) => {
                            self.show_ran(&ran);
                            continue;
                        }
                        Step::Route(RouteStage::Proxy) => ConnectStage::Proxy,
                        Step::Route(RouteStage::Hop(index)) => ConnectStage::Hop { index, total },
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
            let (elsewhere, wait) = self.pace();
            let login_due = self.login.due(self.screen.queries().waiting());
            let size_due = self.first_size.due();
            tokio::select! {
                biased;
                command = self.commands.recv() => match command {
                    None | Some(Command::Close) => {
                        channel.close().await;
                        return None;
                    }
                    Some(command) => self.with_the_program(command, &channel).await,
                },
                () = tokio::time::sleep_until(login_due.unwrap_or_else(Instant::now).into()), if login_due.is_some() => {
                    self.send_login_commands(&channel).await;
                }
                () = tokio::time::sleep_until(size_due.unwrap_or_else(Instant::now).into()), if size_due.is_some() => {
                    let size = self.first_size.next(self.size, Instant::now());
                    let _ = channel.resize(size.cols.into(), size.rows.into()).await;
                }
                () = tokio::time::sleep_until(wait.unwrap_or_else(Instant::now).into()), if !held_back && wait.is_some() => {}
                event = channel.next(), if !held_back && wait.is_none() => {
                    let mut next = event;
                    if let Some(ChannelEvent::Data(bytes) | ChannelEvent::Stderr(bytes)) = next {
                        let (bytes, after) =
                            gather(&mut channel, bytes, pacing::batch_max(elsewhere)).await;
                        self.first_size.wrote(&bytes, Instant::now());
                        self.emit(&bytes);
                        let Some(after) = after else { continue };
                        next = after;
                    }
                    match next {
                        Some(ChannelEvent::Data(bytes) | ChannelEvent::Stderr(bytes)) => {
                            self.first_size.wrote(&bytes, Instant::now());
                            self.emit(&bytes);
                        }
                        Some(ChannelEvent::ExitStatus(status)) => exit_status = Some(status),
                        Some(ChannelEvent::ExitSignal { .. } | ChannelEvent::Eof) => {}
                        None => break,
                    }
                }
            }
        }
        let reason = why_it_ended(connection, exit_status).await;
        Some(SessionState::Disconnected { reason })
    }

    /// The login's commands, if they are due now: each line with Enter, once, written as the
    /// server's own and repeated to no group.
    async fn send_login_commands(&mut self, channel: &SessionChannel) {
        let waiting = self.screen.queries().waiting();
        let Some(bytes) = self.login.take_if_due(Instant::now(), waiting) else {
            return;
        };
        let count = bytes.iter().filter(|byte| **byte == b'\r').count();
        self.recorder
            .line(format!("the server's {count} login commands were sent"));
        // A failed write is the connection ending, which the channel reports next.
        self.first_size.typed(&bytes);
        let encoded = self.charset.encode(&bytes);
        let _ = channel.write(&encoded).await;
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
            let (_, wait) = self.pace();
            tokio::select! {
                biased;
                command = self.commands.recv() => match command {
                    None | Some(Command::Close) => {
                        let _ = link.writer.shutdown().await;
                        return None;
                    }
                    Some(command) => self.with_telnet(command, &mut link).await,
                },
                () = tokio::time::sleep_until(wait.unwrap_or_else(Instant::now).into()), if !held_back && wait.is_some() => {}
                read = reader.read(&mut buffer), if !held_back && wait.is_none() => match read {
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
                            self.emit(&received.data);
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
                self.typed(origin);
                if let InputOrigin::View(view) = origin
                    && let Some(size) = self.views.size(view)
                {
                    self.take_telnet_size(size, link).await;
                }
                let Some(bytes) = self.past_the_group(bytes, origin) else {
                    return;
                };
                self.settle(&bytes, origin.is_view()).await;
                let encoded = self.charset.encode(&bytes);
                let escaped = link.negotiation.send(&encoded);
                let _ = link.writer.write_all(&escaped).await;
            }
            Command::FromGroup { bytes } => {
                self.group_typed_in(&bytes).await;
                let encoded = self.charset.encode(&bytes);
                let escaped = link.negotiation.send(&encoded);
                let _ = link.writer.write_all(&escaped).await;
            }
            Command::Resize { view, size } => {
                if self.views.set_size(view, size) {
                    self.take_telnet_size(size, link).await;
                }
            }
            // Only a disconnected or failed session reconnects.
            Command::Reconnect(_) | Command::Restart => {}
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

    /// Runs the local program until it ends (SSH-92). Returns the state it stopped in, or
    /// `None` if the person closed the session (then the program, and what it started, end).
    async fn live_local(
        &mut self,
        program: &std::path::Path,
        args: &[String],
        env: &[(String, String)],
        container: Option<&LocalContainer>,
        directory: Option<&std::path::Path>,
    ) -> Option<SessionState> {
        if let Some(refused) = self.life_refused() {
            return Some(refused);
        }
        // A container's shell, marked for this life so that closing the session ends it (SSH-349).
        let shell = match container {
            Some(LocalContainer::Shell { ends, .. }) => {
                let mark = ShellMark::new().to_string();
                let with_mark = |args: &[String]| [args, std::slice::from_ref(&mark)].concat();
                Some((with_mark(args), with_mark(ends)))
            }
            Some(LocalContainer::Logs) | None => None,
        };
        let args = shell.as_ref().map_or(args, |(args, _)| args);
        self.recorder
            .line(format!("starting {} on this machine", program.display()));
        let mut pty = match crate::local::LocalPty::spawn(program, args, env, directory, self.size)
        {
            Ok(pty) => pty,
            Err(error) => {
                return Some(SessionState::Failed {
                    failure: Failure {
                        stage: ConnectStage::Opening,
                        message: error.to_string(),
                        kind: match error {
                            crate::local::SpawnError::NoTerminal { detail } => {
                                FailureKind::NoTerminal { detail }
                            }
                            crate::local::SpawnError::DidNotStart { program, detail } => {
                                FailureKind::ProgramDidNotStart {
                                    program: program.display().to_string(),
                                    detail,
                                }
                            }
                        },
                    },
                });
            }
        };
        self.set_state(SessionState::Connected);
        self.after_conpty = crate::settle::AfterConPtyOutput::local();
        self.first_size = first_size(container.and_then(|container| match container {
            LocalContainer::Shell { early_size, .. } => Some(*early_size),
            LocalContainer::Logs => None,
        }));
        let mut shell = shell.and_then(|(_, ends)| {
            let core = self.core.upgrade()?;
            Some((ends, core.container_shells().starts(self.session)))
        });
        let exit_status = loop {
            // The slowest view holds the session back, and with it the program.
            let held_back = self.views.held_back(self.output.end());
            let size_due = self.first_size.due();
            tokio::select! {
                biased;
                command = self.commands.recv() => match command {
                    None | Some(Command::Close) => {
                        pty.close();
                        if let Some((ends, open)) = shell.take() {
                            container_shell::end_locally(
                                program,
                                ends,
                                env,
                                open,
                                self.recorder.clone(),
                            );
                        }
                        return None;
                    }
                    Some(command) => self.with_local(command, &mut pty).await,
                },
                () = tokio::time::sleep_until(size_due.unwrap_or_else(Instant::now).into()), if size_due.is_some() => {
                    pty.resize(self.first_size.next(self.size, Instant::now()));
                }
                read = pty.output.recv(), if !held_back => match read {
                    Some(bytes) => self.local_output(&bytes, &mut pty),
                    // Its output closed: the program and all it started are gone.
                    None => break (&mut pty.exit).await.ok().flatten(),
                },
                // ConPTY keeps its output open after the program exits: its end is the child's.
                code = &mut pty.exit => {
                    // What it wrote last, already on its way, is not lost.
                    while let Ok(Some(bytes)) =
                        tokio::time::timeout(LOCAL_LAST_OUTPUT, pty.output.recv()).await
                    {
                        self.local_output(&bytes, &mut pty);
                    }
                    break code.ok().flatten();
                }
            }
        };
        pty.close();
        Some(SessionState::Disconnected {
            reason: DisconnectReason::Ended { exit_status },
        })
    }

    /// What the local program wrote. ConPTY's cursor query is answered here while no view
    /// is attached to answer it (ADR-015): with none, ConPTY would send nothing more.
    fn local_output(&mut self, bytes: &[u8], pty: &mut crate::local::LocalPty) {
        self.after_conpty.output(Instant::now());
        self.first_size.wrote(bytes, Instant::now());
        self.emit(bytes);
        if self.views.is_empty() && crate::local::asks_for_the_cursor(bytes) {
            let (row, col) = self.screen.cursor();
            let answer = format!("\x1b[{};{}R", row + 1, col + 1);
            // Answered here, so no view's answer is waited for (ADR-024).
            self.screen.queries().take_answer(answer.as_bytes());
            pty.write(answer.as_bytes());
        }
    }

    /// A command while the local program runs: as a shell's.
    async fn with_local(&mut self, command: Command, pty: &mut crate::local::LocalPty) {
        match command {
            Command::Write { bytes, origin } => {
                if !self.views.may_speak(origin) {
                    return;
                }
                self.typed(origin);
                if let InputOrigin::View(view) = origin
                    && let Some(size) = self.views.size(view)
                    && size != self.size
                {
                    self.set_size(size);
                    if self.first_size.resized(Instant::now()) {
                        pty.resize(size);
                    }
                }
                let Some(bytes) = self.past_the_group(bytes, origin) else {
                    return;
                };
                self.settle(&bytes, origin.is_view()).await;
                self.first_size.typed(&bytes);
                pty.write(&bytes);
            }
            Command::FromGroup { bytes } => {
                self.group_typed_in(&bytes).await;
                self.first_size.typed(&bytes);
                pty.write(&bytes);
            }
            Command::Resize { view, size } => {
                if self.views.set_size(view, size) && size != self.size {
                    self.set_size(size);
                    if self.first_size.resized(Instant::now()) {
                        pty.resize(size);
                    }
                }
            }
            Command::Reconnect(_) | Command::Restart => {}
            Command::Attach { .. }
            | Command::Detach { .. }
            | Command::Acknowledge { .. }
            | Command::Focus { .. }
            | Command::Close => self.about_views(command),
        }
    }

    /// Ended or failed: views still come and go, until the person closes it (`false`) or asks
    /// to start the program again (`true`).
    async fn wait_for_restart(&mut self) -> bool {
        while let Some(command) = self.commands.recv().await {
            match command {
                Command::Close => return false,
                Command::Restart => return true,
                command => self.without_a_program(command),
            }
        }
        false
    }

    /// A new life of a local session, below the output of the last one.
    fn again_local(&mut self) {
        let mut reset = Vec::new();
        if self.screen.on_alternate_screen() {
            reset.extend_from_slice(b"\x1b[?1049l");
        }
        reset.extend_from_slice(AGAIN);
        self.emit_utf8(&reset);
        self.screen.queries().reset();
        self.set_state(SessionState::Connecting {
            stage: ConnectStage::Opening,
        });
    }

    /// Disconnected or failed: views still come and go, until the person closes it (`None`)
    /// or asks to connect again.
    async fn wait_for_the_person(&mut self) -> Option<Again> {
        while let Some(command) = self.commands.recv().await {
            match command {
                Command::Close => return None,
                Command::Reconnect(again) => return Some(*again),
                command => self.without_a_program(command),
            }
        }
        None
    }

    /// A new life of the session: connecting again, from the first part of the route, below
    /// the output of the last one.
    fn again(&mut self, connection: &ResolvedConnection) {
        let mut reset = Vec::new();
        if self.screen.on_alternate_screen() {
            reset.extend_from_slice(b"\x1b[?1049l");
        }
        reset.extend_from_slice(AGAIN);
        self.emit_utf8(&reset);
        self.screen.queries().reset();
        self.set_state(first_state(connection));
    }

    /// A command while there is no program to reach: input is dropped, a size is kept for
    /// when there is one.
    fn without_a_program(&mut self, command: Command) {
        match command {
            // A member that is not connected is skipped: it never gets this later (ADR-009).
            Command::Write { .. } | Command::FromGroup { .. } => {}
            Command::Resize { view, size } => {
                if self.views.set_size(view, size) {
                    self.set_size(size);
                }
            }
            // Only a disconnected or failed session reconnects.
            Command::Reconnect(_) | Command::Restart => {}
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
                self.typed(origin);
                self.active();
                // The view typed in is the one the person last used: the session takes its
                // size.
                if let InputOrigin::View(view) = origin
                    && let Some(size) = self.views.size(view)
                {
                    self.take_size(size, channel).await;
                }
                let Some(bytes) = self.past_the_group(bytes, origin) else {
                    return;
                };
                self.settle(&bytes, origin.is_view()).await;
                self.login.activity(Instant::now());
                // A failed write is the connection ending, which the channel reports next.
                self.first_size.typed(&bytes);
                let encoded = self.charset.encode(&bytes);
                let _ = channel.write(&encoded).await;
            }
            Command::FromGroup { bytes } => {
                self.active();
                self.group_typed_in(&bytes).await;
                self.login.activity(Instant::now());
                self.first_size.typed(&bytes);
                let encoded = self.charset.encode(&bytes);
                let _ = channel.write(&encoded).await;
            }
            Command::Resize { view, size } => {
                if self.views.set_size(view, size) {
                    self.take_size(size, channel).await;
                }
            }
            // Only a disconnected or failed session reconnects.
            Command::Reconnect(_) | Command::Restart => {}
            Command::Attach { .. }
            | Command::Detach { .. }
            | Command::Acknowledge { .. }
            | Command::Focus { .. }
            | Command::Close => self.about_views(command),
        }
    }

    /// Attaching, detaching, acknowledging and focusing: the same in every state. When the
    /// speaking view changes (a view attached, the person moved, the speaking view left), what
    /// the program waits for is forgotten: the new view did not see those queries (ADR-024).
    fn about_views(&mut self, command: Command) {
        let speaking = self.views.speaking();
        self.views_changed(command);
        if self.views.speaking() != speaking {
            self.screen.queries().forget();
        }
    }

    fn views_changed(&mut self, command: Command) {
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
            Command::Resize { .. }
            | Command::Write { .. }
            | Command::FromGroup { .. }
            | Command::Reconnect(_)
            | Command::Restart
            | Command::Close => {}
        }
    }

    async fn take_size(&mut self, size: TerminalSize, channel: &SessionChannel) {
        if size != self.size {
            self.set_size(size);
            if self.first_size.resized(Instant::now()) {
                let _ = channel.resize(size.cols.into(), size.rows.into()).await;
            }
        }
    }

    /// The session's size, and its copy of the screen's with it: never one apart from the
    /// other.
    fn set_size(&mut self, size: TerminalSize) {
        self.size = size;
        self.screen.resize(size);
    }

    /// Whether another session is being typed into, and if so when this one may send its next
    /// batch (`None`: now). SSH-112.
    fn pace(&self) -> (bool, Option<Instant>) {
        let now = Instant::now();
        let typed_here = self
            .group_typed
            .is_some_and(|at| now.saturating_duration_since(at) < pacing::TYPING_WINDOW);
        let elsewhere = !typed_here && self.typing.elsewhere(self.session, now);
        let wait = pacing::next_send(elsewhere, self.last_sent).filter(|at| *at > now);
        (elsewhere, wait)
    }

    /// The person typed into this session from a view: the other sessions slow down for a
    /// moment (SSH-112). An agent's input or the command bar's does not count.
    /// A view's input right after its terminal answered where the cursor is waits out the
    /// moment in which BusyBox's shell drops keys (SSH-184), and so does, behind ConPTY, the
    /// first one after the start or an Enter, after the program's output (SSH-214). Input that
    /// is not a view's (the command bar's, a snippet's, an agent's) waits after a cursor answer
    /// too, but is never taken as one, and ConPTY does not hold it. Any other goes at once. It
    /// is held, never dropped: what comes after it waits behind it. `from_a_view` is input from
    /// a person's terminal: a view's own, or its group's.
    async fn settle(&mut self, bytes: &[u8], from_a_view: bool) {
        let now = Instant::now();
        let wait = if from_a_view {
            self.after_answer
                .wait_for(bytes, now)
                .max(self.after_conpty.wait_for(bytes, now))
        } else {
            self.after_answer.wait_after(now)
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }

    /// A view's input this session let through: handed to the core for its input group when
    /// it reaches one (`None`: it comes back as [`Command::FromGroup`], in the group's order),
    /// or back to be written here. A terminal's answer to a query its program is waiting for
    /// is written here only, never repeated (ADR-024): this actor's copy of the screen saw the
    /// query.
    fn past_the_group(&mut self, bytes: Vec<u8>, origin: InputOrigin) -> Option<Vec<u8>> {
        // Counted whether or not the session is in a group, so that what its program waits
        // for is right when it joins one.
        let answer = origin.is_view() && self.screen.queries().take_answer(&bytes);
        if answer || !origin.reaches_group() {
            return Some(bytes);
        }
        match self.core.upgrade() {
            Some(core) => core.repeat(self.session, bytes),
            None => Some(bytes),
        }
    }

    /// What the person typed in a member of its group, about to be written here: it waits as
    /// a view's input does after a cursor answer, and keeps this session at full pace.
    async fn group_typed_in(&mut self, bytes: &[u8]) {
        self.group_typed = Some(Instant::now());
        self.settle(bytes, true).await;
    }

    fn typed(&self, origin: InputOrigin) {
        match origin {
            InputOrigin::View(_) => self.typing.typed(self.session, Instant::now()),
            InputOrigin::CommandBar | InputOrigin::Agent => {}
        }
    }

    /// Something was typed or printed: a server's figures pause when nothing is for a while.
    fn active(&mut self) {
        if let Some(figures) = &mut self.figures {
            figures.active();
        }
    }

    /// Output from the program, in the server's encoding: decoded to UTF-8, kept, drawn on the
    /// copy of the screen, and sent to every view.
    fn emit(&mut self, bytes: &[u8]) {
        self.active();
        let decoded = self.charset.decode(bytes);
        if let Some(log) = &mut self.log {
            log.output(bytes, &decoded);
        }
        self.emit_utf8(&decoded);
    }

    /// Output already in UTF-8 (the core's own, like the reset before a reconnect): kept, drawn
    /// on the copy of the screen, and sent to every view, past the server's decoder and what
    /// it may still hold of a character the lost session cut.
    fn emit_utf8(&mut self, bytes: &[u8]) {
        self.last_sent = Some(Instant::now());
        self.login.activity(Instant::now());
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
        self.log = None;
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
            SessionState::Connecting { stage } => stage.clone(),
            SessionState::Connected
            | SessionState::Disconnected { .. }
            | SessionState::Failed { .. }
            | SessionState::Closed => ConnectStage::Opening,
        }
    }

    /// The failure for a transport error, on the part of the route the session was on.
    fn failed(&self, error: &TransportError) -> SessionState {
        // The transport's messages name the hop and hold no secret.
        self.failure(failure_kind(error), error.to_string())
    }

    /// The failure for a channel the route could not give.
    fn unavailable(&mut self, unavailable: Unavailable) -> SessionState {
        match unavailable {
            Unavailable::Failed(error) => self.failed(&error),
            // The program of its network profile; or the route's connection had gone, and the tool
            // that runs before a new one stopped it: shown as when the session runs it.
            Unavailable::BeforeConnect(stopped) => {
                if let Some(ran) = &stopped.ran {
                    self.show_ran(ran);
                }
                let message = crate::before_connect::failure_message(&stopped.kind);
                self.failure(stopped.kind, message)
            }
            Unavailable::Closing => {
                self.failure(FailureKind::CoreClosing, "the core is closing".into())
            }
            Unavailable::Refused(refused) => self.failure(
                FailureKind::SessionRefused {
                    hop: FailedHop::at(refused.hop, &refused.host),
                    open: u32::try_from(refused.open).unwrap_or(u32::MAX),
                },
                refused.message,
            ),
        }
    }

    fn failure(&self, kind: FailureKind, message: String) -> SessionState {
        SessionState::Failed {
            failure: Failure {
                stage: self.stage(),
                kind,
                message,
            },
        }
    }

    /// The failure of a life that starts while an update is being installed, which would end it
    /// with nobody asked (SSH-423).
    fn life_refused(&self) -> Option<SessionState> {
        self.core
            .upgrade()?
            .refuses_life(self.session)
            .then(|| self.failure(FailureKind::UpdateInstalling, UpdateInstalling.to_string()))
    }

    /// The session's channel is on connection `number` of its route: the core is told.
    fn on_connection(&self, number: u32) {
        if let Some(core) = self.core.upgrade() {
            core.changed(CoreEvent::SessionOnConnection {
                session: self.session,
                number,
            });
        }
    }
}

/// A Telnet session's way to its device: the stream's writing half and the negotiation.
struct TelnetLink {
    writer: WriteHalf<ByteStream>,
    negotiation: Negotiation,
}

/// The next step reported, or never when there is nothing to report them.
async fn next_step(steps: &mut Option<&mut mpsc::UnboundedReceiver<Step>>) -> Option<Step> {
    match steps {
        Some(steps) => steps.recv().await,
        None => std::future::pending().await,
    }
}

/// What is done with a size that changes as the program that starts now opens: something for a
/// container's or a pod's shell only. A server's own shell loses none, and nothing in followed
/// logs has a size.
fn first_size(container: Option<EarlySize>) -> FirstSize {
    match container {
        Some(early) => FirstSize::opening(early, Instant::now()),
        None => FirstSize::Settled,
    }
}

/// On `channel`, a PTY of `size`, and the shell or `command`.
/// Opens the session's terminal with its options (TERM-7, SSH-71): its environment variables
/// and agent forwarding are asked first, each refusal said in the notices and none of them
/// failing the session; then the terminal of its type, then the command or the shell. A shell
/// with a start directory (TERM-10, SSH-120) is started there by a fixed script, once channels
/// of its own on `shared` have checked that it can be (`start_directory::shell_in`); else it
/// starts as usual, saying why.
async fn start_shell(
    mut channel: SessionChannel,
    shared: &crate::routes::OwnConnection,
    connection: &ResolvedConnection,
    size: TerminalSize,
    x_server: Option<(crate::x_server::XServer, Option<LifeId>)>,
) -> Result<(SessionChannel, Vec<SessionNotice>), TransportError> {
    let mut notices = Vec::new();
    let mut shell_in = None;
    if connection.session.command.is_none()
        && let Some(directory) = &connection.session.start_directory
    {
        match crate::start_directory::shell_in(shared, directory).await {
            Ok(script) => shell_in = Some(script),
            Err(problem) => notices.push(SessionNotice::StartDirectoryNotUsed {
                directory: directory.clone(),
                problem,
            }),
        }
    }
    let mut refused = Vec::new();
    for (name, value) in &connection.session.env {
        if !channel.set_env(name, value).await? {
            refused.push(name.clone());
        }
    }
    if !refused.is_empty() {
        notices.push(SessionNotice::EnvRefused { names: refused });
    }
    if connection.session.agent_forwarding {
        notices.push(if channel.forward_agent().await? {
            SessionNotice::AgentForwarded
        } else {
            SessionNotice::AgentForwardingRefused
        });
    }
    if connection.session.x11 {
        notices.push(x11(&mut channel, connection, x_server).await?);
    }
    channel
        .request_pty(
            &connection.terminal.term_type,
            size.cols.into(),
            size.rows.into(),
        )
        .await?;
    match (connection.session.command.as_deref(), shell_in.as_deref()) {
        (Some(command), _) => channel.exec(command).await?,
        (None, Some(script)) => channel.exec(script).await?,
        (None, None) => channel.shell().await?,
    }
    Ok((channel, notices))
}

/// How long the display is given to answer before a session opens without X11 (SSH-72).
const X11_ANSWER: Duration = Duration::from_secs(2);

/// Asks for X11 forwarding (SSH-72), to the display of the person's settings or, when they
/// set none, the app's `DISPLAY`, once it answers. When the settings have the app start the
/// person's X server for a session, it is started first (SSH-133). Nothing is asked of the
/// server when there is no display or it does not answer: the session opens without it, saying
/// why and what to install.
async fn x11(
    channel: &mut SessionChannel,
    connection: &ResolvedConnection,
    x_server: Option<(crate::x_server::XServer, Option<LifeId>)>,
) -> Result<SessionNotice, TransportError> {
    let mut text = connection.session.x11_display.clone().or_else(|| {
        std::env::var("DISPLAY")
            .ok()
            .filter(|display| !display.trim().is_empty())
    });
    if let Some((x_server, life)) = x_server {
        match x_server.for_session(life).await {
            crate::x_server::ForSession::NotStarted => {}
            crate::x_server::ForSession::Answers { display } => text = Some(display),
            crate::x_server::ForSession::Unavailable { display, why } => {
                return Ok(SessionNotice::X11Unavailable {
                    display: Some(display),
                    why,
                });
            }
        }
    }
    let Some(text) = text else {
        return Ok(SessionNotice::X11Unavailable {
            display: None,
            why: crate::x_server::no_x_server(
                "no display is set in the settings, and the app has no DISPLAY",
            ),
        });
    };
    let display = match spelaion_transport::X11Display::parse(&text) {
        Ok(display) => display,
        Err(why) => {
            return Ok(SessionNotice::X11Unavailable {
                display: Some(text),
                why,
            });
        }
    };
    if let Err(why) = display.answers(X11_ANSWER).await {
        return Ok(SessionNotice::X11Unavailable {
            display: Some(text),
            why: crate::x_server::no_x_server(&why),
        });
    }
    Ok(if channel.request_x11(&display).await? {
        SessionNotice::X11Forwarded { display: text }
    } else {
        SessionNotice::X11Refused
    })
}

/// What kind of failure a transport error is, with its values, for the page to word: a
/// session that did not connect and a connection test's part that failed say it alike.
pub(crate) fn failure_kind(error: &TransportError) -> FailureKind {
    match error {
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
        TransportError::HybridHostKeyMissing {
            host, file, line, ..
        } => FailureKind::HybridHostKeyMissing {
            stored: StoredKey {
                host: host.clone(),
                file: file.clone(),
                line: *line,
            },
        },
        TransportError::HostKeyRejected { hop, host } => FailureKind::HostKeyRejected {
            hop: FailedHop::at(*hop, host),
        },
        TransportError::Auth {
            hop,
            host,
            user,
            tried,
        } => FailureKind::Authentication {
            hop: FailedHop::at(*hop, host),
            user: user.clone(),
            tried: tried.iter().map(login_tried).collect(),
        },
        TransportError::Cancelled => FailureKind::Cancelled,
        TransportError::Timeout { hop, host, after } => FailureKind::Timeout {
            hop: FailedHop::at(*hop, host),
            seconds: u32::try_from(after.as_secs()).unwrap_or(u32::MAX),
        },
        TransportError::Proxy {
            proxy,
            message,
            failure,
        } => FailureKind::Proxy {
            proxy: proxy.clone(),
            problem: proxy_problem(*failure),
            detail: message.clone(),
        },
        TransportError::SessionRefused {
            hop, host, open, ..
        } => FailureKind::SessionRefused {
            hop: FailedHop::at(*hop, host),
            open: u32::try_from(*open).unwrap_or(u32::MAX),
        },
        // What the system or the server said alone: the hop was not reached.
        TransportError::Connect {
            hop,
            host,
            problem: spelaion_transport::ConnectProblem::Said { detail },
        } => FailureKind::Unreachable {
            place: FailedPlace::Hop {
                hop: FailedHop::at(*hop, host),
            },
            detail: detail.clone(),
        },
        TransportError::Connect { hop, host, problem } => FailureKind::Connect {
            hop: FailedHop::at(*hop, host),
            problem: crate::failures::connect_failure(problem),
        },
        // A Telnet device the stream could not reach.
        TransportError::Target {
            host,
            port,
            message,
            ..
        } => FailureKind::Unreachable {
            place: FailedPlace::Device {
                host: host.clone(),
                port: *port,
            },
            detail: message.clone(),
        },
        TransportError::Tunnel { hop, host, message } => FailureKind::NotForwarded {
            hop: FailedHop::at(*hop, host),
            detail: message.clone(),
        },
        TransportError::Hop { hop, host, problem } => FailureKind::Hop {
            hop: FailedHop::at(*hop, host),
            problem: crate::failures::hop_failure(problem),
        },
        TransportError::Route(problem) => FailureKind::Route {
            problem: crate::failures::route_failure(problem),
        },
    }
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
/// A way of logging in the transport tried, as the interface names it (SSH-178).
fn login_tried(attempt: &spelaion_transport::AuthAttempt) -> LoginTried {
    use spelaion_transport::AuthAttempt;
    match attempt {
        AuthAttempt::Password => LoginTried::Password,
        AuthAttempt::KeyboardInteractive => LoginTried::KeyboardInteractive,
        AuthAttempt::Agent { .. } => LoginTried::Agent,
        AuthAttempt::Key { path, .. } => LoginTried::Key {
            path: path.as_ref().map(|path| path.display().to_string()),
        },
    }
}

/// How the proxy failed, as the interface names it.
fn proxy_problem(failure: spelaion_transport::ProxyFailure) -> ProxyProblem {
    use spelaion_transport::ProxyFailure;
    match failure {
        ProxyFailure::Unreachable => ProxyProblem::Unreachable,
        ProxyFailure::Rejected => ProxyProblem::Rejected,
        ProxyFailure::Target => ProxyProblem::Target,
        ProxyFailure::Timeout => ProxyProblem::Timeout,
        ProxyFailure::Protocol => ProxyProblem::Protocol,
    }
}

/// `first`, and whatever else of the program's output the server has already sent, up to a
/// batch: the views get one batch per gathering instead of one per SSH packet (a few KB each),
/// which in the app is one message over its channel and one acknowledgement each (SSH-161).
/// Nothing waits: what has not arrived yet is the next turn's. The event that stopped the
/// gathering, when it was not output, comes back to be handled; `None` when there was none.
async fn gather(
    channel: &mut SessionChannel,
    first: Vec<u8>,
    batch_max: usize,
) -> (Vec<u8>, Option<Option<ChannelEvent>>) {
    // An SSH packet carries at most this much: a gathering never passes a batch, so the views
    // stay at most a high-water mark and one batch behind (ADR-005).
    const PACKET_MAX_BYTES: usize = 32 * 1024;
    let mut bytes = first;
    while bytes.len() + PACKET_MAX_BYTES <= batch_max {
        // `next` only waits on the channel's queue: dropping it when nothing is there loses
        // nothing.
        let ready = tokio::select! {
            biased;
            event = channel.next() => Some(event),
            () = std::future::ready(()) => None,
        };
        match ready {
            Some(Some(ChannelEvent::Data(more) | ChannelEvent::Stderr(more))) => {
                bytes.extend_from_slice(&more);
            }
            Some(other) => return (bytes, Some(other)),
            None => break,
        }
    }
    (bytes, None)
}

/// How long the engine is given to say a container stopped, once a logs session's program
/// ended: following logs ends only as the container stops, and the engine may say so only once
/// the stop is over (a program that ignores the stop signal gets `docker stop`'s 10 seconds
/// first; the engine can hold the container meanwhile).
const LOGS_SETTLE: Duration = Duration::from_secs(20);

/// The same for a shell, whose end is far more often the person's `exit` than a stop.
const SHELL_SETTLE: Duration = Duration::from_secs(3);

/// How long past [`LOGS_SETTLE`] or [`SHELL_SETTLE`] a question the engine has not answered yet
/// is still waited for. An engine says nothing of a container while it finishes stopping it:
/// Docker answers `inspect` only once `docker stop` is over, which under load is seconds after
/// the container's program ended. An answer that has not come is not "running".
const CONTAINER_ANSWER_GRACE: Duration = Duration::from_secs(15);

/// The pause between two questions to the engine while it settles.
const CONTAINER_ASK_AGAIN: Duration = Duration::from_millis(150);

/// What the engine said of a container right after its session's program ended.
enum ContainerAnswer {
    /// It does not run, or the engine no longer has it.
    Stopped,
    Running,
    /// No answer: no channel, or none in time.
    Unknown,
}

/// Why a container or pod session's program ended (SSH-94, SSH-104): its container stopped, if
/// its engine (or the host's `kubectl`, for a pod) says
/// it no longer runs (or no longer has it) within [`LOGS_SETTLE`] or [`SHELL_SETTLE`]; else the
/// program itself ended. A question asked within that time is waited for up to
/// [`CONTAINER_ANSWER_GRACE`] longer. Asked on a channel of the same connection, with the
/// checked name; the session's lease keeps that connection, though its own channel is closed.
async fn container_reason(
    connection: &crate::routes::OwnConnection,
    target: &crate::containers::InContainer,
    exit_status: Option<u32>,
) -> DisconnectReason {
    let ended = DisconnectReason::Ended { exit_status };
    let Some((command, runs)) = target.running_command() else {
        return ended;
    };
    let settle = match target.session() {
        crate::containers::ContainerSession::Logs => LOGS_SETTLE,
        crate::containers::ContainerSession::Shell => SHELL_SETTLE,
    };
    let deadline = Instant::now() + settle;
    let last_answer = deadline + CONTAINER_ANSWER_GRACE;
    loop {
        let left = last_answer.saturating_duration_since(Instant::now());
        match ask_container(connection, &command, runs, left).await {
            ContainerAnswer::Stopped => return DisconnectReason::ContainerEnded { exit_status },
            ContainerAnswer::Running | ContainerAnswer::Unknown if Instant::now() < deadline => {
                tokio::time::sleep(CONTAINER_ASK_AGAIN).await;
            }
            ContainerAnswer::Running | ContainerAnswer::Unknown => return ended,
        }
    }
}

/// Asks the engine, with `command` (its fixed `inspect`, or `kubectl get pod`), whether the
/// container runs, which it does when the command prints `runs`, waiting at most `limit` (at
/// least a second) for the answer.
async fn ask_container(
    connection: &crate::routes::OwnConnection,
    command: &str,
    runs: &str,
    limit: Duration,
) -> ContainerAnswer {
    let Ok(mut channel) = connection.session().await else {
        return ContainerAnswer::Unknown;
    };
    let (mut out, mut status) = (Vec::new(), None);
    // The server's answer to the start counts too: it may never come.
    let asked = tokio::time::timeout(limit.max(Duration::from_secs(1)), async {
        channel.exec(command).await?;
        let _ = channel.eof().await;
        while let Some(event) = channel.next().await {
            match event {
                spelaion_transport::ChannelEvent::Data(bytes) => out.extend(bytes),
                spelaion_transport::ChannelEvent::ExitStatus(code) => status = Some(code),
                spelaion_transport::ChannelEvent::Stderr(_)
                | spelaion_transport::ChannelEvent::Eof
                | spelaion_transport::ChannelEvent::ExitSignal { .. } => {}
            }
        }
        Ok::<(), TransportError>(())
    })
    .await;
    channel.close().await;
    let running = String::from_utf8_lossy(&out).trim() == runs;
    match (asked, status) {
        (Ok(Ok(())), Some(0)) if running => ContainerAnswer::Running,
        (Ok(Ok(())), Some(0)) => ContainerAnswer::Stopped,
        // The engine has no such container any more.
        (Ok(Ok(())), Some(code)) if code != 127 => ContainerAnswer::Stopped,
        _ => ContainerAnswer::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The transport's own conditions arrive typed, with only what a server said as text; a
    /// changed key stays the blocking kind it was.
    #[test]
    fn a_hop_that_could_not_open_the_channel_is_typed() {
        let error = TransportError::Tunnel {
            hop: 1,
            host: "web-1".into(),
            message: "administratively prohibited".into(),
        };
        assert_eq!(
            failure_kind(&error),
            FailureKind::NotForwarded {
                hop: FailedHop::at(1, "web-1"),
                detail: "administratively prohibited".into(),
            }
        );
        assert_eq!(
            error.to_string(),
            "hop 2 (web-1): the previous hop could not open the channel: administratively prohibited"
        );
        assert_eq!(crate::core::PersonAction::of(&error), None);
    }

    #[test]
    fn an_encoding_nobody_knows_is_typed_with_its_label() {
        let Err(unknown) = Charset::for_label("klingon-8") else {
            panic!("klingon-8 is known")
        };
        assert_eq!(unknown.0, "klingon-8");
    }
}
