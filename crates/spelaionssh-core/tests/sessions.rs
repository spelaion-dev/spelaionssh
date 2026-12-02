//! The core's sessions against the servers in `testing/docker` (its README has the servers,
//! the variables and the keys): `docker compose -f testing/docker/compose.yaml up -d --build
//! --wait`, then load `testing/docker/test.env`. Without its variables a test says it was
//! skipped, and skipped is not tested.
//!
//! Each test writes a personal folder of its own, with the target as a server logging in with
//! testing/docker's key, and a `known_hosts` with the target's host key under the address the
//! test reaches it by. Views are in memory: each records what it was sent, checks that every
//! batch starts where the one before ended, and acknowledges what it got unless told not to.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::ConnectionId;
use spelaionssh_core::{
    BATCH_MAX_BYTES, Config, ConnectStage, ConnectionKey, Core, CoreEvent, DisconnectReason,
    FailureKind, HIGH_WATER_BYTES, HostInfo, InputOrigin, Interaction, KnownHosts, NonInteractive,
    OutputBatch, RECENT_OUTPUT_DEFAULT_BYTES, ResolveError, Secret, SecretRequest, SessionId,
    SessionKind, SessionState, Subscription, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;
use tokio::sync::{Notify, mpsc};

/// How long anything a server does may take here.
const LIMIT: Duration = Duration::from_secs(20);

const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// A password the target does not take: it must appear in no event.
const WRONG_PASSWORD: &str = "not-the-password-4f1c9a";

/// The servers of a test: the target, reached directly, and the target without SFTP, whose
/// key the test's `known_hosts` does not hold.
struct Servers {
    target: (String, u16),
    unknown: (String, u16),
    keys: PathBuf,
}

fn servers() -> Option<Servers> {
    let target = env::address(env::SSH_TARGET)?;
    let unknown = env::address(env::SSH_NOSFTP)?;
    let keys = env::keys()?;
    Some(Servers {
        target: split(&target),
        unknown: split(&unknown),
        keys,
    })
}

fn split(addr: &str) -> (String, u16) {
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    (host.to_string(), port.parse().expect("port"))
}

/// A core over a personal folder of its own. Its servers: `target` (key), `password` (the
/// target, asking for its password), `unknown` (a server whose key nobody stored) and
/// `unreachable` (a port nothing listens on).
struct Fixture {
    core: Core,
    _dir: tempfile::TempDir,
}

fn fixture(servers: &Servers) -> Fixture {
    fixture_with(servers, HostKey::Stored)
}

/// How the test's `known_hosts` holds the target's key.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HostKey {
    Stored,
    /// Stored, and marked `@revoked` too.
    Revoked,
}

fn fixture_with(servers: &Servers, host_key_as: HostKey) -> Fixture {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let identity = servers.keys.join("id_ed25519");
    let (host, port) = &servers.target;
    let (unknown_host, unknown_port) = &servers.unknown;
    write(
        root,
        "servers/target.toml",
        &server(host, *port, "[\"key\"]", Some(&identity)),
    );
    write(
        root,
        "servers/password.toml",
        &server(host, *port, "[\"password\"]", None),
    );
    write(
        root,
        "servers/unknown.toml",
        &server(unknown_host, *unknown_port, "[\"key\"]", Some(&identity)),
    );
    write(
        root,
        "servers/unreachable.toml",
        &server("127.0.0.1", 1, "[\"key\"]", Some(&identity)),
    );
    let known_hosts = root.join("known_hosts");
    let name = if *port == 22 {
        host.clone()
    } else {
        format!("[{host}]:{port}")
    };
    let target_key = host_key(&servers.keys, "target");
    let mut lines = format!("{name} {target_key}\n");
    match host_key_as {
        HostKey::Stored => {}
        HostKey::Revoked => lines.push_str(&format!("@revoked {name} {target_key}\n")),
    }
    std::fs::write(&known_hosts, lines).expect("known_hosts written");
    let config = Config::load(root, &[]);
    let core = Core::new(
        config,
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );
    Fixture { core, _dir: dir }
}

fn server(host: &str, port: u16, auth: &str, identity: Option<&Path>) -> String {
    let mut text = format!(
        "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = {auth}\n",
        env::SSH_USER
    );
    if let Some(identity) = identity {
        text.push_str(&format!("identity_file = '{}'\n", identity.display()));
    }
    text
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("folder created");
    std::fs::write(path, text).expect("file written");
}

/// `ssh-ed25519 AAAA…` of `server`'s host key.
fn host_key(keys: &Path, server: &str) -> String {
    let path = keys
        .join("hostkeys")
        .join(server)
        .join("ssh_host_ed25519_key.pub");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut fields = text.split_whitespace();
    format!(
        "{} {}",
        fields.next().expect("key type"),
        fields.next().expect("key")
    )
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

/// What a view in memory was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    State(SessionState),
    Output(OutputBatch),
}

struct Memory {
    seen: mpsc::UnboundedSender<Seen>,
}

impl ViewSink for Memory {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        self.seen.send(Seen::Output(batch)).map_err(|_| ViewGone)
    }

    fn state(&self, state: &SessionState) -> Result<(), ViewGone> {
        self.seen
            .send(Seen::State(state.clone()))
            .map_err(|_| ViewGone)
    }
}

/// A view attached to a session, and everything it was sent.
struct View {
    core: Core,
    id: ViewId,
    seen: mpsc::UnboundedReceiver<Seen>,
    /// Everything, in the order it came.
    log: Vec<Seen>,
    /// The offset of the first byte it got.
    start: Option<u64>,
    bytes: Vec<u8>,
    /// Whether it acknowledges each batch as it gets it.
    acknowledging: bool,
}

impl View {
    fn attach(core: &Core, session: SessionId, acknowledging: bool) -> View {
        let (sender, seen) = mpsc::unbounded_channel();
        let id = core
            .attach(session, Arc::new(Memory { seen: sender }))
            .expect("the session exists");
        View {
            core: core.clone(),
            id,
            seen,
            log: Vec::new(),
            start: None,
            bytes: Vec::new(),
            acknowledging,
        }
    }

    fn end(&self) -> u64 {
        self.start.unwrap_or(0) + self.bytes.len() as u64
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }

    fn states(&self) -> Vec<SessionState> {
        self.log
            .iter()
            .filter_map(|seen| match seen {
                Seen::State(state) => Some(state.clone()),
                Seen::Output(_) => None,
            })
            .collect()
    }

    fn take(&mut self, seen: Seen) {
        if let Seen::Output(batch) = &seen {
            assert!(batch.bytes.len() <= BATCH_MAX_BYTES, "a batch too large");
            match self.start {
                None => self.start = Some(batch.offset),
                Some(_) => assert_eq!(
                    batch.offset,
                    self.end(),
                    "every batch starts where the one before ended: no gap, no byte twice"
                ),
            }
            self.bytes.extend_from_slice(&batch.bytes);
            if self.acknowledging {
                self.core.acknowledge(self.id, batch.end());
            }
        }
        self.log.push(seen);
    }

    /// Takes whatever arrived already.
    fn drain(&mut self) {
        while let Ok(seen) = self.seen.try_recv() {
            self.take(seen);
        }
    }

    async fn until(&mut self, what: &str, done: impl Fn(&View) -> bool) {
        let waited = tokio::time::timeout(LIMIT, async {
            while !done(self) {
                let seen = self.seen.recv().await.expect("the view was dropped");
                self.take(seen);
            }
        })
        .await;
        if waited.is_err() {
            let text = self.text();
            let tail: String = text
                .chars()
                .rev()
                .take(600)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            panic!(
                "timed out waiting for {what}; states {:?}; last output: {tail:?}",
                self.states()
            );
        }
    }

    /// Waits for `needle` in the output. Only what arrived since the last look is searched,
    /// so a flood is not searched again for every batch.
    async fn until_text(&mut self, needle: &str) {
        let searched = std::cell::Cell::new(0);
        self.until(needle, |view| {
            let from = searched.get();
            searched.set(view.bytes.len().saturating_sub(needle.len()));
            contains(&view.bytes[from..], needle)
        })
        .await;
    }

    fn has_text(&self, needle: &str) -> bool {
        contains(&self.bytes, needle)
    }

    async fn until_state(&mut self, what: &str, matches: impl Fn(&SessionState) -> bool) {
        self.until(what, |view| view.states().last().is_some_and(&matches))
            .await;
    }

    async fn until_connected(&mut self) {
        self.until_state("connected", |state| *state == SessionState::Connected)
            .await;
    }

    /// Types `line` in this view, with its Enter.
    fn type_line(&self, session: SessionId, line: &str) {
        self.core.write(
            session,
            format!("{line}\n").into_bytes(),
            InputOrigin::View(self.id),
        );
    }
}

fn contains(bytes: &[u8], needle: &str) -> bool {
    bytes
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

fn command_bar(core: &Core, session: SessionId, line: &str) {
    core.write(
        session,
        format!("{line}\n").into_bytes(),
        InputOrigin::CommandBar,
    );
}

/// The events of one session, until `done` says so.
async fn events_until(
    events: &mut Subscription<CoreEvent>,
    seen: &mut Vec<CoreEvent>,
    what: &str,
    done: impl Fn(&CoreEvent) -> bool,
) {
    if seen.iter().any(&done) {
        return;
    }
    let waited = tokio::time::timeout(LIMIT, async {
        loop {
            let event = events.recv().await.expect("the core is there");
            let finished = done(&event);
            seen.push(event);
            if finished {
                return;
            }
        }
    })
    .await;
    assert!(waited.is_ok(), "timed out waiting for {what}; got {seen:?}");
}

/// The states a session's events announced, the first included.
fn announced(events: &[CoreEvent], session: SessionId) -> Vec<SessionState> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::SessionOpened {
                session: id, state, ..
            }
            | CoreEvent::SessionChanged { session: id, state } => {
                (*id == session).then(|| state.clone())
            }
            CoreEvent::SessionRemoved { .. } | CoreEvent::GroupChanged { .. } => None,
        })
        .collect()
}

fn every_step_is_allowed(states: &[SessionState]) {
    for pair in states.windows(2) {
        assert!(
            pair[0].may_become(&pair[1]),
            "{:?} -> {:?} is not a transition of the lifecycle",
            pair[0],
            pair[1]
        );
    }
}

const ONE_HOP: ConnectStage = ConnectStage::Hop { index: 0, total: 1 };

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_runs_a_command_at_the_size_it_opened_with_and_takes_a_view_s_new_size() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let session = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut view = View::attach(core, session, true);
    view.until_connected().await;

    view.type_line(session, "stty size; echo done-$((6*7))");
    view.until_text("done-42").await;
    assert!(view.text().contains("24 80"), "{}", view.text());

    core.resize(
        view.id,
        TerminalSize {
            cols: 100,
            rows: 30,
        },
    );
    view.type_line(session, "stty size; echo resized-$((6*8))");
    view.until_text("resized-48").await;
    assert!(view.text().contains("30 100"), "{}", view.text());

    // TERM is the connection's terminal type.
    view.type_line(session, "echo \"term=$TERM\"");
    view.until_text("term=xterm-256color").await;

    let summary = core.sessions();
    assert_eq!(summary.len(), 1);
    assert_eq!(summary[0].session, session);
    assert_eq!(summary[0].kind, SessionKind::Ssh);
    assert_eq!(summary[0].name, "target");
    assert_eq!(summary[0].state, SessionState::Connected);
    core.close(session);
    view.until_state("closed", |state| *state == SessionState::Closed)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_view_gets_the_buffer_first_then_the_live_stream_with_no_byte_twice() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let session = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut first = View::attach(core, session, true);
    first.until_connected().await;
    first.type_line(session, "echo before-$((1+1))");
    first.until_text("before-2").await;

    let mut second = View::attach(core, session, true);
    second.until_text("before-2").await;
    // The state first, then the buffer from the stream's start: it all fits in it.
    assert_eq!(second.log[0], Seen::State(SessionState::Connected));
    assert_eq!(second.start, Some(0));

    // The view attached last speaks; the first one's input is a terminal answering
    // something, and is dropped.
    first.type_line(session, "echo from-first-$((3+4))");
    second.type_line(session, "echo after-$((2+1))");
    second.until_text("after-3").await;
    first.until_text("after-3").await;
    assert!(!second.text().contains("from-first"), "{}", second.text());

    // Focusing the first view makes it the one that speaks.
    core.focus(first.id);
    first.type_line(session, "echo focused-$((4+4))");
    first.until_text("focused-8").await;
    second.until_text("focused-8").await;

    // Both saw the same stream, from 0; neither got a byte twice (checked as they came).
    first.drain();
    second.drain();
    let shared = first.bytes.len().min(second.bytes.len());
    assert_eq!(first.start, Some(0));
    assert_eq!(first.bytes[..shared], second.bytes[..shared]);
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_that_does_not_acknowledge_holds_a_flood_back_and_no_view_holds_nothing() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let session = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut fast = View::attach(core, session, true);
    fast.until_connected().await;
    let mut slow = View::attach(core, session, false);
    slow.until_connected().await;
    let slow_start = slow.start.unwrap_or(0);

    command_bar(
        core,
        session,
        "head -c 8000000 /dev/zero | tr '\\0' x; echo; echo flood-$((10*10))",
    );
    // The flood stops once the slow view is a high-water mark behind, and stays stopped.
    fast.until("the flood to start", |view| {
        view.end() > HIGH_WATER_BYTES / 2
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    fast.drain();
    let held = fast.end();
    tokio::time::sleep(Duration::from_secs(1)).await;
    fast.drain();
    slow.drain();
    assert_eq!(fast.end(), held, "the session read on with a view behind");
    assert_eq!(slow.end(), held, "both views got the same");
    assert!(
        held - slow_start >= HIGH_WATER_BYTES
            && held - slow_start <= HIGH_WATER_BYTES + BATCH_MAX_BYTES as u64,
        "{} bytes sent and not acknowledged",
        held - slow_start
    );
    assert!(!fast.has_text("flood-100"));

    // Acknowledging lets it go on, to the end.
    slow.acknowledging = true;
    core.acknowledge(slow.id, slow.end());
    let both = tokio::time::timeout(LIMIT, async {
        // Each view acknowledges as it takes what it got: take from both in turn.
        while !(fast.has_text("flood-100") && slow.has_text("flood-100")) {
            tokio::time::sleep(Duration::from_millis(20)).await;
            fast.drain();
            slow.drain();
        }
    })
    .await;
    assert!(both.is_ok(), "the flood never ended: {} bytes", fast.end());

    // With no view, a session keeps reading and keeps only its most recent output.
    core.detach(fast.id);
    core.detach(slow.id);
    let before = fast.end();
    command_bar(
        core,
        session,
        "head -c 3000000 /dev/zero | tr '\\0' y; echo; echo nobody-$((5*5))",
    );
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut late = View::attach(core, session, true);
    late.until_text("nobody-25").await;
    let late_start = late.start.expect("it got output");
    assert!(
        late_start > before + 1_000_000,
        "the late view starts at {late_start}: the session did not read on without views"
    );
    assert_eq!(late.log[0], Seen::State(SessionState::Connected));
    assert!(late.bytes.len() as u64 >= RECENT_OUTPUT_DEFAULT_BYTES as u64 - BATCH_MAX_BYTES as u64);
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_goes_through_every_state_of_its_lifecycle() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let mut events = core.subscribe();
    let mut seen = Vec::new();

    // Connecting, connected, ended by the program, closed.
    let ended = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut view = View::attach(core, ended, true);
    view.until_connected().await;
    command_bar(core, ended, "exit 3");
    view.until_state("disconnected", |state| {
        matches!(state, SessionState::Disconnected { .. })
    })
    .await;
    // Input with no program to reach is dropped, not kept for later.
    command_bar(core, ended, "echo never");
    core.close(ended);
    events_until(
        &mut events,
        &mut seen,
        "the first session removed",
        |event| *event == CoreEvent::SessionRemoved { session: ended },
    )
    .await;
    let expected = [
        SessionState::Connecting { stage: ONE_HOP },
        SessionState::Connecting {
            stage: ConnectStage::Opening,
        },
        SessionState::Connected,
        SessionState::Disconnected {
            reason: DisconnectReason::Ended {
                exit_status: Some(3),
            },
        },
        SessionState::Closed,
    ];
    assert_eq!(announced(&seen, ended), expected);
    // The view saw the state it attached in and every change after it.
    view.until_state("closed", |state| *state == SessionState::Closed)
        .await;
    let view_states = view.states();
    assert!(expected.ends_with(&view_states), "{view_states:?}");
    assert!(!view.text().contains("never"));

    // A connection lost under the shell: its server process killed.
    let lost = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut view = View::attach(core, lost, true);
    view.until_connected().await;
    command_bar(core, lost, "kill -9 $PPID");
    view.until_state("lost", |state| {
        matches!(
            state,
            SessionState::Disconnected {
                reason: DisconnectReason::Lost { .. }
            }
        )
    })
    .await;
    // It waits for the person: nothing reconnects on its own.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let listed = core.sessions();
    let state = &listed
        .iter()
        .find(|s| s.session == lost)
        .expect("listed")
        .state;
    assert!(
        matches!(state, SessionState::Disconnected { .. }),
        "{state:?}"
    );
    core.close(lost);

    // Failing to connect is a state.
    let failed = core
        .open(&key("unreachable"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("a server that does not answer still resolves");
    events_until(&mut events, &mut seen, "the failure", |event| {
        matches!(event, CoreEvent::SessionChanged { session, state: SessionState::Failed { .. } } if *session == failed)
    })
    .await;
    core.close(failed);

    // Closed while it connects: here, while it asks whether to trust an unknown server.
    let asked = Arc::new(Notify::new());
    let closing = core
        .open(
            &key("unknown"),
            SIZE,
            Arc::new(Stuck {
                asked: asked.clone(),
            }),
        )
        .await
        .expect("the unknown server resolves");
    tokio::time::timeout(LIMIT, asked.notified())
        .await
        .expect("asked about the unknown server");
    core.close(closing);

    for session in [lost, failed, closing] {
        events_until(&mut events, &mut seen, "every session removed", |event| {
            *event == CoreEvent::SessionRemoved { session }
        })
        .await;
    }
    let lost_states = announced(&seen, lost);
    assert!(matches!(
        lost_states.as_slice(),
        [
            SessionState::Connecting { .. },
            SessionState::Connecting { .. },
            SessionState::Connected,
            SessionState::Disconnected {
                reason: DisconnectReason::Lost { .. }
            },
            SessionState::Closed,
        ]
    ));
    let failed_states = announced(&seen, failed);
    match failed_states.as_slice() {
        [
            SessionState::Connecting { stage: ONE_HOP },
            SessionState::Failed { failure },
            SessionState::Closed,
        ] => {
            assert_eq!(failure.kind, FailureKind::Unreachable);
            assert_eq!(failure.stage, ONE_HOP);
            assert!(failure.message.contains("hop 1"), "{}", failure.message);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        announced(&seen, closing),
        [
            SessionState::Connecting { stage: ONE_HOP },
            SessionState::Closed
        ]
    );
    for session in [ended, lost, failed, closing] {
        every_step_is_allowed(&announced(&seen, session));
    }
    assert!(core.sessions().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_password_is_a_failure_and_appears_in_no_event() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let mut events = core.subscribe();
    let mut seen = Vec::new();
    let session = core
        .open(&key("password"), SIZE, Arc::new(WrongPassword))
        .await
        .expect("the target resolves");
    let mut view = View::attach(core, session, true);
    events_until(&mut events, &mut seen, "the failure", |event| {
        matches!(
            event,
            CoreEvent::SessionChanged {
                state: SessionState::Failed { .. },
                ..
            }
        )
    })
    .await;
    view.until_state("failed", |state| {
        matches!(state, SessionState::Failed { .. })
    })
    .await;
    let Some(SessionState::Failed { failure }) = announced(&seen, session).last().cloned() else {
        panic!("{seen:?}");
    };
    assert_eq!(failure.kind, FailureKind::Authentication);
    for text in [
        format!("{seen:?}"),
        format!("{:?}", view.log),
        format!("{:?}", core.sessions()),
    ] {
        assert!(!text.contains(WRONG_PASSWORD), "a secret in {text}");
    }
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_host_key_is_refused_never_offered_and_never_retried() {
    let Some(servers) = servers() else { return };
    let fixture = fixture_with(&servers, HostKey::Revoked);
    let core = &fixture.core;
    let mut events = core.subscribe();
    let mut seen = Vec::new();
    let interaction = Arc::new(AcceptsAnything::default());
    let session = core
        .open(&key("target"), SIZE, interaction.clone())
        .await
        .expect("the target resolves");
    events_until(&mut events, &mut seen, "the failure", |event| {
        matches!(
            event,
            CoreEvent::SessionChanged {
                state: SessionState::Failed { .. },
                ..
            }
        )
    })
    .await;
    let Some(SessionState::Failed { failure }) = announced(&seen, session).last().cloned() else {
        panic!("{seen:?}");
    };
    assert_eq!(failure.kind, FailureKind::HostKeyRevoked);
    assert!(failure.message.contains("hop 1"), "{}", failure.message);
    // A person who would accept any server is never asked: a revoked key is not an unknown one.
    assert_eq!(interaction.asked.load(Ordering::SeqCst), 0);
    // It stays failed: nothing tries again.
    tokio::time::sleep(Duration::from_millis(500)).await;
    while let Some(event) = events.try_recv() {
        seen.push(event);
    }
    assert!(
        matches!(
            announced(&seen, session).last(),
            Some(SessionState::Failed { .. })
        ),
        "{seen:?}"
    );
    core.close(session);
}

#[tokio::test]
async fn a_connection_the_configuration_refuses_opens_no_session() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("known_hosts"),
        },
    );
    let mut events = core.subscribe();
    let refused = core
        .open(&key("nowhere"), SIZE, Arc::new(NonInteractive))
        .await;
    assert!(
        matches!(refused, Err(ResolveError::NotFound { .. })),
        "{refused:?}"
    );
    assert!(core.sessions().is_empty());
    assert!(events.try_recv().is_none());
    assert!(
        core.attach(
            SessionId(1),
            Arc::new(Memory {
                seen: mpsc::unbounded_channel().0
            })
        )
        .is_none()
    );
}

#[tokio::test]
async fn a_server_added_after_the_core_started_opens_once_the_files_are_reloaded() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("known_hosts"),
        },
    );
    write(
        dir.path(),
        "servers/late.toml",
        "schema_version = 1\nhost = \"127.0.0.1\"\nport = 1\nuser = \"ana\"\n",
    );
    let before = core
        .open(&key("late"), SIZE, Arc::new(NonInteractive))
        .await;
    assert!(
        matches!(before, Err(ResolveError::NotFound { .. })),
        "{before:?}"
    );
    core.reload(Config::load(dir.path(), &[]));
    let session = core
        .open(&key("late"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("resolved from the files as they are now");
    assert_eq!(core.sessions().len(), 1);
    core.close(session);
}

/// Asks about an unknown server and never hears back.
struct Stuck {
    asked: Arc<Notify>,
}

#[async_trait]
impl Interaction for Stuck {
    async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
        self.asked.notify_one();
        std::future::pending().await
    }

    async fn ask_secret(&self, _request: &SecretRequest) -> Option<Secret> {
        None
    }
}

/// Would accept any server and has no secret; counts the times it was asked about a server.
#[derive(Default)]
struct AcceptsAnything {
    asked: AtomicUsize,
}

#[async_trait]
impl Interaction for AcceptsAnything {
    async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
        self.asked.fetch_add(1, Ordering::SeqCst);
        true
    }

    async fn ask_secret(&self, _request: &SecretRequest) -> Option<Secret> {
        None
    }
}

/// Answers every password question with one the server refuses.
struct WrongPassword;

#[async_trait]
impl Interaction for WrongPassword {
    async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
        false
    }

    async fn ask_secret(&self, _request: &SecretRequest) -> Option<Secret> {
        Some(Secret::new(WRONG_PASSWORD))
    }
}
