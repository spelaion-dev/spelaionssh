//! The core's sessions against the servers in `testing/docker` (its README has the servers,
//! the variables and the keys): `docker compose -f testing/docker/compose.yaml up -d --build
//! --wait`, then load `testing/docker/test.env`. Without its variables a test says it was
//! skipped, and skipped is not tested.
//!
//! Each test writes a personal folder of its own, with the target as a server logging in with
//! testing/docker's key, and a `known_hosts` with the target's host key under the address the
//! test reaches it by. Views are in memory: each records what it was sent, checks that every
//! batch starts where the one before ended, and acknowledges what it got unless told not to.
//! A view's screen is what it got drawn on a `vt100` terminal of the session's size, to
//! compare a view rebuilt on attaching with one that watched from the start.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::{ConnectionId, LogFormat, SessionLogSettings};
use spelaionssh_core::{
    AnotherConnection, BATCH_MAX_BYTES, Config, ConnectStage, ConnectionKey, Core, CoreEvent,
    DisconnectReason, FailureKind, HIGH_WATER_BYTES, HopKeyExchange, HostInfo, HostKeyPart,
    InputOrigin, Interaction, KnownHosts, LoginPart, NonInteractive, OutputBatch,
    RECENT_OUTPUT_DEFAULT_BYTES, ResolveError, Secret, SecretRequest, SessionId, SessionKind,
    SessionState, Subscription, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;
use tokio::sync::{Notify, mpsc};

/// How long anything a server does may take here.
const LIMIT: Duration = Duration::from_secs(20);

const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// A password the target does not take: it must appear in no event.
const WRONG_PASSWORD: &str = "not-the-password-4f1c9a";

/// The servers of a test: the target, reached directly; the target's server allowing one
/// session per connection; and the target without SFTP, whose key the test's `known_hosts`
/// does not hold.
struct Servers {
    target: (String, u16),
    one_session: (String, u16),
    unknown: (String, u16),
    keys: PathBuf,
}

fn servers() -> Option<Servers> {
    let target = env::address(env::SSH_TARGET)?;
    let one_session = env::address(env::SSH_ONE_SESSION)?;
    let unknown = env::address(env::SSH_NOSFTP)?;
    let keys = env::keys()?;
    Some(Servers {
        target: split(&target),
        one_session: split(&one_session),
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
    let (one_host, one_port) = &servers.one_session;
    write(
        root,
        "servers/one.toml",
        &server(one_host, *one_port, "[\"key\"]", Some(&identity)),
    );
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
    // After the mark, which a test finds at line 2.
    lines.push_str(&format!("[{one_host}]:{one_port} {target_key}\n"));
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
    Screen(Vec<u8>),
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

    fn screen(&self, drawing: Vec<u8>) -> Result<(), ViewGone> {
        self.seen.send(Seen::Screen(drawing)).map_err(|_| ViewGone)
    }
}

/// A view attached to a session, and everything it was sent.
struct View {
    core: Core,
    id: ViewId,
    session: SessionId,
    seen: mpsc::UnboundedReceiver<Seen>,
    /// Everything, in the order it came.
    log: Vec<Seen>,
    /// The offset of the first byte it got.
    start: Option<u64>,
    bytes: Vec<u8>,
    /// The core's copy of the screen it got on attaching, and how many of `bytes` came
    /// before it.
    drawing: Option<(usize, Vec<u8>)>,
    /// Whether it acknowledges each batch as it gets it.
    acknowledging: bool,
    /// A terminal that answers the program's queries as xterm.js does, through the view's
    /// input, as it draws what it gets; `None` for a view that answers nothing.
    answering: Option<Answering>,
    /// What it answered, and whether it was drawing its rebuilt screen then.
    answered: Vec<Answer>,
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
            session,
            seen,
            log: Vec::new(),
            start: None,
            bytes: Vec::new(),
            drawing: None,
            acknowledging,
            answering: None,
            answered: Vec::new(),
        }
    }

    /// A view whose terminal answers the program's queries, as the page's does: it draws the
    /// recent output, then the copy of the screen, and acknowledges only once it has drawn
    /// the copy (the page's feed does the same), answering whatever it draws as it goes.
    fn attach_answering(core: &Core, session: SessionId) -> View {
        let mut view = View::attach(core, session, true);
        view.answering = Some(Answering::new(SIZE));
        view
    }

    /// Whether it is still drawing its rebuilt screen: it has not drawn the copy yet.
    fn rebuilding(&self) -> bool {
        self.drawing.is_none()
    }

    /// Answers what `bytes` asks, through the view's input, as xterm.js does while drawing.
    fn answer(&mut self, bytes: &[u8], rebuilding: bool) {
        let Some(answering) = self.answering.as_mut() else {
            return;
        };
        for answer in answering.draw(bytes) {
            self.core
                .write(self.session, answer.clone(), InputOrigin::View(self.id));
            self.answered.push(Answer {
                bytes: answer,
                rebuilding,
            });
        }
    }

    /// The window of this view takes the focus or loses it: a focus report, when the program
    /// asked for them, through the view's input like a key (xterm.js does that).
    fn report_focus(&mut self, focused: bool) {
        let Some(answering) = self.answering.as_ref() else {
            return;
        };
        if answering.focus_reports {
            let report = if focused { b"\x1b[I" } else { b"\x1b[O" }.to_vec();
            self.core
                .write(self.session, report.clone(), InputOrigin::View(self.id));
            self.answered.push(Answer {
                bytes: report,
                rebuilding: self.rebuilding(),
            });
        }
    }

    /// Keys typed in this view, as they are.
    fn type_keys(&self, keys: &str) {
        self.core.write(
            self.session,
            keys.as_bytes().to_vec(),
            InputOrigin::View(self.id),
        );
    }

    /// Where its live stream started: right after the batches before the copy of the screen.
    fn live_from(&self) -> u64 {
        let (before, _) = self
            .drawing
            .as_ref()
            .expect("it got the copy of the screen");
        self.start.unwrap_or(0) + *before as u64
    }

    /// Its screen, as a terminal of `size` shows it after drawing what it got up to `offset`
    /// of the stream (the copy of the screen in its place).
    fn screen_at(&self, offset: u64, size: TerminalSize) -> vt100::Parser {
        self.drawn_up_to(offset, size, true)
    }

    /// The same without the copy: what the replay of the recent output alone would show.
    fn replay_only_at(&self, offset: u64, size: TerminalSize) -> vt100::Parser {
        self.drawn_up_to(offset, size, false)
    }

    fn drawn_up_to(&self, offset: u64, size: TerminalSize, with_copy: bool) -> vt100::Parser {
        let upto = usize::try_from(offset - self.start.unwrap_or(0)).expect("an offset");
        assert!(
            upto <= self.bytes.len(),
            "the view has not got to {offset} yet"
        );
        let (before, drawing) = self
            .drawing
            .as_ref()
            .expect("it got the copy of the screen");
        assert!(upto >= *before, "{offset} is before its live stream");
        let mut terminal = vt100::Parser::new(size.rows, size.cols, 0);
        terminal.process(&self.bytes[..*before]);
        if with_copy {
            terminal.process(drawing);
        }
        terminal.process(&self.bytes[*before..upto]);
        terminal
    }

    async fn until_offset(&mut self, offset: u64) {
        self.until(&format!("offset {offset}"), |view| view.end() >= offset)
            .await;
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
                Seen::Output(_) | Seen::Screen(_) => None,
            })
            .collect()
    }

    fn take(&mut self, seen: Seen) {
        if let Seen::Screen(drawing) = &seen {
            assert!(self.drawing.is_none(), "the copy of the screen comes once");
            self.answer(drawing, true);
            self.drawing = Some((self.bytes.len(), drawing.clone()));
            // An answering view acknowledges what came before the copy only once it has drawn
            // the copy: until then the core takes nothing it sends.
            if self.answering.is_some() && self.acknowledging {
                self.core.acknowledge(self.id, self.end());
            }
        }
        if let Seen::Output(batch) = &seen {
            let rebuilding = self.rebuilding();
            self.answer(&batch.bytes, rebuilding);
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
            if self.acknowledging && !(self.answering.is_some() && rebuilding) {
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

/// Something a view's terminal answered: what, and whether it was drawing its rebuilt screen.
struct Answer {
    bytes: Vec<u8>,
    rebuilding: bool,
}

/// The part of xterm.js that answers a program, through the same input as keys (the page
/// forwards everything a terminal sends, ADR-020): the cursor's position (`CSI 6n`) from what
/// it has drawn, its status (`CSI 5n`), the primary and secondary device attributes (`CSI c`,
/// `CSI > c`), DECRQM (`CSI ? Ps $ p`), the foreground and background colors (OSC 10 and 11),
/// and whether the program asked for focus reports (`CSI ? 1004 h`).
struct Answering {
    terminal: vt100::Parser,
    /// The start of a sequence that has not ended yet, kept for the bytes that end it.
    pending: Vec<u8>,
    focus_reports: bool,
}

impl Answering {
    fn new(size: TerminalSize) -> Answering {
        Answering {
            terminal: vt100::Parser::new(size.rows, size.cols, 0),
            pending: Vec::new(),
            focus_reports: false,
        }
    }

    /// Draws `bytes` and returns what the terminal answers, in order.
    fn draw(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut all = std::mem::take(&mut self.pending);
        all.extend_from_slice(bytes);
        let mut answers = Vec::new();
        let mut drawn = 0;
        let mut at = 0;
        while at < all.len() {
            if all[at] != 0x1b {
                at += 1;
                continue;
            }
            let Some(length) = sequence_length(&all[at..]) else {
                self.terminal.process(&all[drawn..at]);
                self.pending = all[at..].to_vec();
                return answers;
            };
            let end = at + length;
            self.terminal.process(&all[drawn..end]);
            if let Some(answer) = self.answer_to(&all[at..end]) {
                answers.push(answer);
            }
            drawn = end;
            at = end;
        }
        self.terminal.process(&all[drawn..]);
        answers
    }

    fn answer_to(&mut self, sequence: &[u8]) -> Option<Vec<u8>> {
        match sequence.get(1)? {
            b'[' => {
                let (last, rest) = sequence[2..].split_last()?;
                let parameters = String::from_utf8_lossy(rest);
                match (*last, parameters.as_ref()) {
                    (b'n', "6") => {
                        let (row, col) = self.terminal.screen().cursor_position();
                        Some(format!("\x1b[{};{}R", row + 1, col + 1).into_bytes())
                    }
                    (b'n', "5") => Some(b"\x1b[0n".to_vec()),
                    (b'c', "" | "0") => Some(b"\x1b[?1;2c".to_vec()),
                    (b'c', ">" | ">0") => Some(b"\x1b[>0;276;0c".to_vec()),
                    (b'p', mode) if mode.ends_with('$') => {
                        Some(format!("\x1b[{};2$y", mode.trim_end_matches('$')).into_bytes())
                    }
                    (b'h' | b'l', modes) if modes.starts_with('?') => {
                        if modes[1..].split(';').any(|mode| mode == "1004") {
                            self.focus_reports = *last == b'h';
                        }
                        None
                    }
                    _ => None,
                }
            }
            b']' => {
                let body = String::from_utf8_lossy(&sequence[2..]);
                let body = body.trim_end_matches('\x07').trim_end_matches("\x1b\\");
                match body {
                    "10;?" => Some(b"\x1b]10;rgb:e6e6/e6e6/e6e6\x1b\\".to_vec()),
                    "11;?" => Some(b"\x1b]11;rgb:1414/1414/1414\x1b\\".to_vec()),
                    _ => None,
                }
            }
            // DECRQSS: the cursor's style and the attributes it knows, nothing else.
            b'P' => {
                let body = String::from_utf8_lossy(&sequence[2..]);
                match body.trim_end_matches("\x1b\\").strip_prefix("$q")? {
                    " q" => Some(b"\x1bP1$r2 q\x1b\\".to_vec()),
                    "m" => Some(b"\x1bP1$r0m\x1b\\".to_vec()),
                    _ => Some(b"\x1bP0$r\x1b\\".to_vec()),
                }
            }
            _ => None,
        }
    }
}

/// How long the escape sequence at the start of `bytes` is, or `None` while it has not ended.
fn sequence_length(bytes: &[u8]) -> Option<usize> {
    match bytes.get(1)? {
        b'[' => bytes[2..]
            .iter()
            .position(|byte| (0x40..=0x7e).contains(byte))
            .map(|last| last + 3),
        b']' | b'P' | b'_' | b'^' => {
            let body = &bytes[2..];
            body.iter()
                .enumerate()
                .find_map(|(index, &byte)| match byte {
                    0x07 => Some(index + 3),
                    0x1b if body.get(index + 1) == Some(&b'\\') => Some(index + 4),
                    _ => None,
                })
        }
        _ => Some(2),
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
            CoreEvent::SessionOnConnection { .. }
            | CoreEvent::LegacyAlgorithms { .. }
            | CoreEvent::KeyExchanges { .. }
            | CoreEvent::SessionNotices { .. }
            | CoreEvent::SessionRemoved { .. }
            | CoreEvent::GroupChanged { .. }
            | CoreEvent::SecretNotSaved { .. }
            | CoreEvent::HostKeyOffers { .. }
            | CoreEvent::ServerFigures { .. }
            | CoreEvent::SessionLogFailed { .. }
            | CoreEvent::SessionLog { .. } => None,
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
    // What queued up while the session was held comes in batches, not one per SSH packet of
    // a few KB (SSH-161: the app's channel carries one message per batch).
    let largest = fast
        .log
        .iter()
        .filter_map(|seen| match seen {
            Seen::Output(batch) if batch.offset >= held => Some(batch.bytes.len()),
            Seen::Output(_) | Seen::State(_) | Seen::Screen(_) => None,
        })
        .max()
        .unwrap_or(0);
    assert!(
        largest >= 64 * 1024,
        "the largest batch after the hold was {largest} bytes"
    );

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

/// The screens of a view rebuilt on attaching and of one that watched from the start, at the
/// same point of the stream: the same text and attributes in every cell, the same cursor,
/// the same screen in use and the same input modes.
fn assert_same_screen(rebuilt: &vt100::Screen, watched: &vt100::Screen, when: &str) {
    assert_eq!(
        rebuilt.alternate_screen(),
        watched.alternate_screen(),
        "{when}: the screen in use"
    );
    let (rows, cols) = watched.size();
    for row in 0..rows {
        for col in 0..cols {
            assert_eq!(
                rebuilt.cell(row, col),
                watched.cell(row, col),
                "{when}: row {}, column {}\nrebuilt:\n{}\nwatched:\n{}",
                row + 1,
                col + 1,
                rebuilt.contents(),
                watched.contents()
            );
        }
    }
    assert_eq!(
        rebuilt.cursor_position(),
        watched.cursor_position(),
        "{when}: the cursor"
    );
    assert_eq!(
        rebuilt.hide_cursor(),
        watched.hide_cursor(),
        "{when}: the cursor shown"
    );
    assert_eq!(
        rebuilt.input_mode_formatted(),
        watched.input_mode_formatted(),
        "{when}: the input modes"
    );
}

/// Waits until both views have got the stream up to the same point, and returns it.
async fn same_point(one: &mut View, other: &mut View) -> u64 {
    one.drain();
    other.drain();
    let point = one.end().max(other.end());
    one.until_offset(point).await;
    other.until_offset(point).await;
    point
}

/// Attaches a view and waits for its rebuilt screen; returns it with where its live stream
/// starts, once `watcher` has got that far.
async fn attach_rebuilt(core: &Core, session: SessionId, watcher: &mut View) -> (View, u64) {
    let mut rebuilt = View::attach(core, session, true);
    rebuilt
        .until("the copy of the screen", |view| view.drawing.is_some())
        .await;
    let live_from = rebuilt.live_from();
    watcher.until_offset(live_from).await;
    (rebuilt, live_from)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_attached_to_a_shell_is_rebuilt_as_one_that_watched_from_the_start() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let session = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut watcher = View::attach(core, session, true);
    watcher.until_connected().await;
    command_bar(
        core,
        session,
        "printf '\\033[1;31mred\\033[0m \\033[4;32munderlined\\033[0m \\033[7minverse\\033[0m\\n'; \
         ls -la /etc | head -n 30; echo shell-$((2+2))",
    );
    watcher.until_text("shell-4").await;
    let (mut rebuilt, live_from) = attach_rebuilt(core, session, &mut watcher).await;
    assert_same_screen(
        rebuilt.screen_at(live_from, SIZE).screen(),
        watcher.screen_at(live_from, SIZE).screen(),
        "on attaching",
    );

    // The live stream goes on drawing both the same.
    command_bar(
        core,
        session,
        "printf '\\033[1mbold\\033[0m\\n'; echo then-$((3+3))",
    );
    watcher.until_text("then-6").await;
    rebuilt.until_text("then-6").await;
    let point = same_point(&mut watcher, &mut rebuilt).await;
    assert_same_screen(
        rebuilt.screen_at(point, SIZE).screen(),
        watcher.screen_at(point, SIZE).screen(),
        "afterwards",
    );
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_attached_to_vim_is_rebuilt_and_the_shell_is_back_when_vim_quits() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let session = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut watcher = View::attach(core, session, true);
    watcher.until_connected().await;
    command_bar(
        core,
        session,
        "echo before-$((1+1)); for n in $(seq 1 40); do echo \"line $n of the file\"; done \
         > /tmp/rebuild.txt; vim -u NONE -i NONE -N /tmp/rebuild.txt",
    );
    watcher.until_text("before-2").await;
    watcher.until_text("rebuild.txt\"").await;
    let (mut rebuilt, live_from) = attach_rebuilt(core, session, &mut watcher).await;
    let on_attaching = rebuilt.screen_at(live_from, SIZE);
    assert!(on_attaching.screen().alternate_screen(), "vim is on");
    assert_same_screen(
        on_attaching.screen(),
        watcher.screen_at(live_from, SIZE).screen(),
        "vim, on attaching",
    );

    // Typed into vim: both draw it the same.
    core.write(
        session,
        b"ggOtyped into vim\x1b".to_vec(),
        InputOrigin::CommandBar,
    );
    watcher.until_text("typed into vim").await;
    rebuilt.until_text("typed into vim").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let point = same_point(&mut watcher, &mut rebuilt).await;
    assert_same_screen(
        rebuilt.screen_at(point, SIZE).screen(),
        watcher.screen_at(point, SIZE).screen(),
        "vim, after typing",
    );

    // vim quits: the shell's screen is behind it on the rebuilt view too.
    core.write(session, b":q!\r".to_vec(), InputOrigin::CommandBar);
    // Only once it has left the alternate screen: what is typed before goes to vim.
    watcher.until_text("\x1b[?1049l").await;
    command_bar(core, session, "echo after-$((2+1))");
    watcher.until_text("after-3").await;
    rebuilt.until_text("after-3").await;
    let point = same_point(&mut watcher, &mut rebuilt).await;
    let back = rebuilt.screen_at(point, SIZE);
    assert!(!back.screen().alternate_screen());
    assert!(
        back.screen().contents().contains("before-2"),
        "{}",
        back.screen().contents()
    );
    assert_same_screen(
        back.screen(),
        watcher.screen_at(point, SIZE).screen(),
        "after vim quit",
    );
    core.close(session);
}

/// Lets a view take what has arrived and answer it, and the program take the answers.
async fn settle(view: &mut View) {
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(300)).await;
        view.drain();
    }
}

/// What a file holds, as `cat` printed it between `echo BEGIN-2` and `echo END-3`.
fn printed_between(text: &str) -> &str {
    let begin = "BEGIN-2\r\n";
    let from = text.rfind(begin).expect("BEGIN-2 printed") + begin.len();
    let to = from + text[from..].find("END-3").expect("END-3 printed");
    &text[from..to]
}

/// ADR-020's second rule against what experiment 3 lost: vim, started with its defaults so
/// that it asks the terminal things (its version, the cursor's position, the colors, the
/// cursor's style) and turns focus reports on, with views that answer as xterm.js does. Two
/// views rebuilt on attaching answer every query of the replay again while they draw it, the
/// views that do not speak report losing the focus and send keys, and vim's buffer holds
/// exactly what was typed in the speaking view each time.
#[tokio::test(flavor = "multi_thread")]
async fn vim_keeps_exactly_what_the_speaking_view_typed_while_other_views_answer_and_rebuild() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let session = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut first = View::attach_answering(core, session);
    first.until_connected().await;
    command_bar(
        core,
        session,
        "rm -f /tmp/speaking.txt; echo ready-$((2+3)); vim -n -i NONE /tmp/speaking.txt",
    );
    first.until_text("ready-5").await;
    first.until_text("speaking.txt").await;
    settle(&mut first).await;
    assert!(
        first.answered.len() >= 2,
        "vim asked the terminal things as it started: {:?}",
        answered_text(&first)
    );
    first.type_keys("ityped in the first view\x1b");
    first.until_text("typed in the first view").await;
    settle(&mut first).await;

    // A second view attaches in another window: it speaks now. It answers vim's queries again
    // as it draws the replay; the first one's window loses the focus.
    first.report_focus(false);
    let mut second = View::attach_answering(core, session);
    second
        .until("its rebuilt screen", |view| view.drawing.is_some())
        .await;
    second.report_focus(true);
    // Keys from a view that does not speak: they would delete the line if they reached vim.
    first.type_keys("dd");
    second.type_keys("otyped in the second view\x1b");
    second.until_text("typed in the second view").await;
    settle(&mut second).await;
    first.drain();

    // A third one, rebuilt from the replay and the copy of the screen.
    second.report_focus(false);
    let mut third = View::attach_answering(core, session);
    third
        .until("its rebuilt screen", |view| view.drawing.is_some())
        .await;
    third.report_focus(true);
    first.type_keys("dd");
    second.type_keys("ggdG");
    third.type_keys("otyped in the third view\x1b");
    third.until_text("typed in the third view").await;
    settle(&mut third).await;

    // Saved and printed from the command bar, which the rule does not touch.
    core.write(session, b":wq\r".to_vec(), InputOrigin::CommandBar);
    third.until_text("\x1b[?1049l").await;
    command_bar(
        core,
        session,
        "echo BEGIN-$((1+1)); cat /tmp/speaking.txt; echo END-$((1+2))",
    );
    third.until_text("END-3").await;
    assert_eq!(
        printed_between(&third.text()),
        "typed in the first view\r\ntyped in the second view\r\ntyped in the third view\r\n",
        "vim's buffer holds exactly what the speaking views typed"
    );

    // What makes the test mean something: the rebuilt views did answer while they drew.
    for (name, view) in [("second", &second), ("third", &third)] {
        assert!(
            view.answered.iter().any(|answer| answer.rebuilding),
            "the {name} view answered nothing while it drew its rebuilt screen: {:?}",
            answered_text(view)
        );
    }
    core.close(session);
}

fn answered_text(view: &View) -> Vec<String> {
    view.answered
        .iter()
        .map(|answer| {
            format!(
                "{}{}",
                if answer.rebuilding {
                    "(rebuilding) "
                } else {
                    ""
                },
                String::from_utf8_lossy(&answer.bytes).escape_debug()
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_attached_to_htop_after_more_than_the_buffer_is_rebuilt_and_the_shell_is_back() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    // A larger screen: each of htop's redraws is larger, and the buffer fills sooner.
    let size = TerminalSize {
        cols: 160,
        rows: 48,
    };
    let session = core
        .open(&key("target"), size, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut watcher = View::attach(core, session, true);
    watcher.until_connected().await;
    command_bar(core, session, "echo before-$((1+1))");
    watcher.until_text("before-2").await;
    let htop_from = watcher.end();
    command_bar(core, session, "htop");
    watcher.until_text("F10").await;

    // More of htop's output than the buffer holds: Ctrl-L makes it redraw the whole screen
    // (left to itself it writes about 10 KB a second).
    let enough = htop_from + RECENT_OUTPUT_DEFAULT_BYTES as u64 + 64 * 1024;
    let redrawn = tokio::time::timeout(Duration::from_secs(120), async {
        while watcher.end() < enough {
            // One at a time: each waits for the screen clear its redraw starts with, or the
            // keys pile up in front of the `q` that ends it.
            let from = watcher.bytes.len();
            core.write(session, vec![0x0c], InputOrigin::CommandBar);
            watcher
                .until("htop to redraw", |view| {
                    contains(&view.bytes[from..], "\x1b[H\x1b[2J")
                })
                .await;
        }
    })
    .await;
    assert!(
        redrawn.is_ok(),
        "htop wrote {} bytes in two minutes",
        watcher.end() - htop_from
    );

    let (mut rebuilt, live_from) = attach_rebuilt(core, session, &mut watcher).await;
    assert!(
        rebuilt.start.expect("it got the replay") > htop_from,
        "the buffer no longer holds htop's start"
    );
    // What experiment 3 found: the replay alone leaves the view on the wrong screen.
    assert!(
        !rebuilt
            .replay_only_at(live_from, size)
            .screen()
            .alternate_screen()
    );
    let on_attaching = rebuilt.screen_at(live_from, size);
    assert!(on_attaching.screen().alternate_screen(), "htop is on");
    assert_same_screen(
        on_attaching.screen(),
        watcher.screen_at(live_from, size).screen(),
        "htop, on attaching",
    );

    // htop quits: the shell's screen is behind it on the rebuilt view too.
    core.write(session, b"q".to_vec(), InputOrigin::CommandBar);
    // Only once it has left the alternate screen: what is typed before goes to htop.
    watcher.until_text("\x1b[?1049l").await;
    command_bar(core, session, "echo after-$((2+1))");
    watcher.until_text("after-3").await;
    rebuilt.until_text("after-3").await;
    let point = same_point(&mut watcher, &mut rebuilt).await;
    let back = rebuilt.screen_at(point, size);
    assert!(!back.screen().alternate_screen());
    assert!(
        back.screen().contents().contains("before-2"),
        "{}",
        back.screen().contents()
    );
    assert_same_screen(
        back.screen(),
        watcher.screen_at(point, size).screen(),
        "after htop quit",
    );
    core.close(session);
}

/// How many SSH connections the server allowing one session per connection has, as its own
/// `netstat` counts them, typed in `view`'s shell.
async fn connections_on_the_server(core: &Core, session: SessionId, view: &mut View, n: u32) {
    command_bar(
        core,
        session,
        &format!("echo count$((0+{n}))x$(netstat -tn | grep ':2222 ' | grep -c ESTABLISHED)y"),
    );
    // The output only (what is typed shows `count$((0+n))`), up to the `y` after the number.
    let start = format!("count{n}x");
    view.until(&start, |view| {
        let text = view.text();
        text.rfind(&start)
            .is_some_and(|at| text[at + start.len()..].contains('y'))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_terminal_on_a_full_server_asks_and_opens_a_second_connection_only_on_yes() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let first_person = Arc::new(Another::answering(true));
    let first = core
        .open(&key("one"), SIZE, first_person.clone())
        .await
        .expect("the server resolves");
    let mut first_view = View::attach(core, first, true);
    first_view.until_connected().await;
    assert!(
        first_person.asked().is_empty(),
        "the first connection opens unasked"
    );

    // A second terminal: the server refuses one more session on that connection, the person
    // is asked, and says yes.
    let yes = Arc::new(Another::answering(true));
    let second = core
        .open(&key("one"), SIZE, yes.clone())
        .await
        .expect("the server resolves");
    let mut second_view = View::attach(core, second, true);
    second_view.until_connected().await;
    let asked = yes.asked();
    assert_eq!(asked.len(), 1, "asked once");
    assert_eq!(asked[0].limit, 1);
    let numbers: Vec<Option<u32>> = core
        .sessions()
        .iter()
        .map(|summary| summary.connection_number)
        .collect();
    assert_eq!(
        numbers,
        [Some(1), Some(2)],
        "each session says its connection"
    );
    connections_on_the_server(core, first, &mut first_view, 1).await;
    assert!(first_view.has_text("count1x2y"), "{}", first_view.text());

    // Nobody to ask (the MCP server, the command line): the refusal at once, clearly.
    let refused = core
        .open(&key("one"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the server resolves");
    let mut refused_view = View::attach(core, refused, true);
    refused_view
        .until_state("failed", |state| {
            matches!(state, SessionState::Failed { .. })
        })
        .await;
    let Some(SessionState::Failed { failure }) = refused_view.states().last().cloned() else {
        unreachable!()
    };
    assert!(
        matches!(&failure.kind, FailureKind::SessionRefused { hop, open: 1 } if hop.number == 1),
        "{:?}",
        failure.kind
    );
    assert!(
        failure.message.contains("refused one more session"),
        "{}",
        failure.message
    );
    core.close(refused);

    // The second terminal closes, and its connection with it; the first goes on.
    core.close(second);
    second_view
        .until_state("closed", |state| *state == SessionState::Closed)
        .await;
    let gone = tokio::time::timeout(LIMIT, async {
        let mut n = 2;
        loop {
            connections_on_the_server(core, first, &mut first_view, n).await;
            if first_view.has_text(&format!("count{n}x1y")) {
                break;
            }
            n += 1;
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await;
    assert!(
        gone.is_ok(),
        "the second connection stayed: {}",
        first_view.text()
    );
    core.close(first);
}

/// A TCP relay to a server that the test can cut, the way a network dies: no connection is
/// closed, nothing more gets through either way. Connections made after the cut get through.
struct Relay {
    port: u16,
    cut: Arc<std::sync::Mutex<Vec<Arc<AtomicBool>>>>,
}

impl Relay {
    async fn to(server: &(String, u16)) -> Relay {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port for the relay");
        let port = listener.local_addr().expect("its address").port();
        let cut: Arc<std::sync::Mutex<Vec<Arc<AtomicBool>>>> = Arc::default();
        let target = format!("{}:{}", server.0, server.1);
        let connections = cut.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let Ok(server) = tokio::net::TcpStream::connect(&target).await else {
                    continue;
                };
                let dead = Arc::new(AtomicBool::new(false));
                connections.lock().unwrap().push(dead.clone());
                let (client_read, client_write) = client.into_split();
                let (server_read, server_write) = server.into_split();
                tokio::spawn(pump(client_read, server_write, dead.clone()));
                tokio::spawn(pump(server_read, client_write, dead));
            }
        });
        Relay { port, cut }
    }

    /// The network dies under every connection made so far.
    fn cut(&self) {
        for dead in self.cut.lock().unwrap().iter() {
            dead.store(true, Ordering::SeqCst);
        }
    }
}

async fn pump(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    dead: Arc<AtomicBool>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buffer = vec![0; 16 * 1024];
    loop {
        let read = match from.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        if dead.load(Ordering::SeqCst) {
            // Held open, and nothing more is passed on: a dead network, not a closed one.
            std::future::pending::<()>().await;
        }
        if to.write_all(&buffer[..read]).await.is_err() {
            break;
        }
    }
    let _ = to.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_network_loses_the_session_and_it_reconnects_only_when_asked() {
    let Some(servers) = servers() else { return };
    let relay = Relay::to(&servers.target).await;
    let fixture = fixture(&servers);
    let core = &fixture.core;
    // The target through the relay, giving up after two keepalives a second apart go
    // unanswered.
    let root = fixture._dir.path();
    let identity = servers.keys.join("id_ed25519");
    let file = format!(
        "{}keepalive_interval = 1\nkeepalive_count = 2\n",
        server("127.0.0.1", relay.port, "[\"key\"]", Some(&identity))
    );
    write(root, "servers/relay.toml", &file);
    let known_hosts = root.join("known_hosts");
    let mut lines = std::fs::read_to_string(&known_hosts).expect("known_hosts");
    lines.push_str(&format!(
        "[127.0.0.1]:{} {}\n",
        relay.port,
        host_key(&servers.keys, "target")
    ));
    std::fs::write(&known_hosts, lines).expect("known_hosts written");
    core.reload(Config::load(root, &[]));

    let session = core
        .open(&key("relay"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the relay resolves");
    let mut view = View::attach(core, session, true);
    view.until_connected().await;
    view.type_line(session, "echo before-$((1+1))");
    view.until_text("before-2").await;

    // The network dies: the keepalives go unanswered, and the session is lost, with why.
    relay.cut();
    view.until_state("lost", |state| {
        matches!(
            state,
            SessionState::Disconnected {
                reason: DisconnectReason::Lost { .. }
            }
        )
    })
    .await;

    // What is typed now has nowhere to go: it is dropped, and never sent later.
    view.type_line(session, "echo typed-$((3+3))-while-down");
    command_bar(core, session, "echo bar-$((4+4))-while-down");
    // Nothing reconnects on its own.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    view.drain();
    assert!(
        matches!(
            view.states().last(),
            Some(SessionState::Disconnected { .. })
        ),
        "{:?}",
        view.states()
    );

    // Asked to: the same session, the same view, the output going on below the old.
    core.reconnect(session, Arc::new(NonInteractive))
        .expect("the relay resolves");
    view.until_connected().await;
    view.type_line(session, "echo after-$((2+3))");
    view.until_text("after-5").await;
    assert!(view.has_text("before-2"), "the old output is kept");
    assert!(
        !view.has_text("typed-6") && !view.has_text("bar-8"),
        "something typed while down was sent: {}",
        view.text()
    );
    let states = view.states();
    every_step_is_allowed(&states);
    let lost = states
        .iter()
        .position(|state| matches!(state, SessionState::Disconnected { .. }))
        .expect("lost");
    assert!(
        matches!(states[lost + 1], SessionState::Connecting { .. }),
        "{states:?}"
    );
    assert_eq!(core.sessions().len(), 1, "the same session");

    // A connected session is not reconnected.
    core.reconnect(session, Arc::new(NonInteractive))
        .expect("the relay resolves");
    tokio::time::sleep(Duration::from_millis(500)).await;
    view.drain();
    assert_eq!(view.states(), states);
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_session_tries_again_only_when_asked() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let session = core
        .open(&key("unreachable"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("it resolves");
    let mut view = View::attach(core, session, true);
    let failed = |state: &SessionState| matches!(state, SessionState::Failed { .. });
    view.until_state("failed", failed).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    view.drain();
    let once = view.states();
    assert!(failed(once.last().unwrap()), "it stays failed: {once:?}");

    core.reconnect(session, Arc::new(NonInteractive))
        .expect("it resolves");
    view.until("a second failure", |view| {
        view.states().iter().filter(|state| failed(state)).count() == 2
    })
    .await;
    let twice = view.states();
    every_step_is_allowed(&twice);
    assert!(
        matches!(twice[once.len()], SessionState::Connecting { .. }),
        "{twice:?}"
    );

    // A session that is gone, or a connection that no longer resolves, is an answer here.
    core.close(session);
    view.until_state("closed", |state| *state == SessionState::Closed)
        .await;
    assert!(core.reconnect(session, Arc::new(NonInteractive)).is_ok());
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
            assert!(
                matches!(
                    &failure.kind,
                    FailureKind::Unreachable {
                        place: spelaionssh_core::FailedPlace::Hop { hop },
                        ..
                    } if hop.number == 1
                ),
                "{:?}",
                failure.kind
            );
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
    assert!(
        matches!(&failure.kind, FailureKind::Authentication { hop, tried, .. } if hop.number == 1 && !tried.is_empty()),
        "{:?}",
        failure.kind
    );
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
    let FailureKind::HostKeyRevoked { stored } = &failure.kind else {
        panic!("{failure:?}");
    };
    // The file and line of the `@revoked` mark, for the person to read.
    assert_eq!(stored.line, 2);
    assert!(stored.file.ends_with("known_hosts"), "{stored:?}");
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

/// Answers the question of a second connection, and keeps what it was asked.
struct Another {
    yes: bool,
    asked: std::sync::Mutex<Vec<AnotherConnection>>,
}

impl Another {
    fn answering(yes: bool) -> Self {
        Self {
            yes,
            asked: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn asked(&self) -> Vec<AnotherConnection> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait]
impl Interaction for Another {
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

/// A local port that leads to bastion2's `port`: each connection to it is a new stream over one
/// route to bastion1, made by the transport. The configuration cannot send a server through a
/// bastion yet (network profiles), and bastion2 is not reachable from here otherwise.
async fn through_bastion1(bastion: &(String, u16), keys: &Path, port: u16) -> u16 {
    let spec = spelaion_transport::RouteSpec {
        hops: vec![spelaion_transport::HopSpec {
            host: bastion.0.clone(),
            port: bastion.1,
            user: env::SSH_USER.into(),
            auth: vec![spelaion_transport::AuthMethod::Key],
            identity_file: Some(keys.join("id_ed25519")),
            password: None,
            command: None,
            certificate: None,
        }],
        ..Default::default()
    };
    let known = KnownHosts {
        team_files: Vec::new(),
        user_file: None,
        app_file: keys.join("known_hosts"),
    };
    let route = spelaion_transport::Route::connect(&spec, &known, Arc::new(NonInteractive))
        .await
        .expect("bastion1 reached");
    let route = Arc::new(route);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a local port");
    let local = listener.local_addr().expect("its address").port();
    tokio::spawn(async move {
        while let Ok((mut accepted, _)) = listener.accept().await {
            let route = Arc::clone(&route);
            tokio::spawn(async move {
                let target = spelaion_transport::Target {
                    host: "bastion2".into(),
                    port,
                };
                if let Ok(mut stream) = route.stream(&target).await {
                    let _ = tokio::io::copy_bidirectional(&mut accepted, &mut stream).await;
                }
            });
        }
    });
    local
}

/// A core whose servers are bastion2's listeners, each reached by a local port that leads
/// there through bastion1, with the `legacy_algorithms` switch on (ADR-019): `legacy` is
/// 2210, which speaks only legacy key exchanges and ciphers, and `modern` is bastion2's own
/// port, which offers better. Both have bastion2's host key.
async fn legacy_fixture() -> Option<Fixture> {
    let bastion = split(&env::address(env::SSH_BASTION)?);
    let keys = env::keys()?;
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let identity = keys.join("id_ed25519");
    let bastion2 = host_key(&keys, "bastion2");
    let mut lines = String::new();
    for (id, listener) in [("legacy", 2210), ("modern", 22)] {
        let local = through_bastion1(&bastion, &keys, listener).await;
        let mut text = server("127.0.0.1", local, "[\"key\"]", Some(&identity));
        text.push_str("legacy_algorithms = true\n");
        write(root, &format!("servers/{id}.toml"), &text);
        lines.push_str(&format!("[127.0.0.1]:{local} {bastion2}\n"));
    }
    let known_hosts = root.join("known_hosts");
    std::fs::write(&known_hosts, lines).expect("known_hosts written");
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );
    Some(Fixture { core, _dir: dir })
}

/// Opens `id` and returns the events of its session until its terminal was refused: bastion2
/// is a jump server, which refuses a terminal, so the session ends `Failed` there, after its
/// connection agreed its algorithms.
async fn events_of(
    core: &Core,
    id: &str,
    events: &mut Subscription<CoreEvent>,
) -> (SessionId, Vec<CoreEvent>) {
    let session = core
        .open(&key(id), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the server resolves");
    let mut seen = Vec::new();
    events_until(events, &mut seen, "its terminal refused", |event| {
        matches!(
            event,
            CoreEvent::SessionChanged {
                session: id,
                state: SessionState::Failed { failure },
            } if *id == session && failure.stage == ConnectStage::Opening
        )
    })
    .await;
    let seen = seen
        .into_iter()
        .filter(|event| match event {
            CoreEvent::SessionOpened { session: id, .. }
            | CoreEvent::SessionChanged { session: id, .. }
            | CoreEvent::LegacyAlgorithms { session: id, .. }
            | CoreEvent::KeyExchanges { session: id, .. }
            | CoreEvent::SessionNotices { session: id, .. }
            | CoreEvent::SessionOnConnection { session: id, .. }
            | CoreEvent::SecretNotSaved { session: id, .. }
            | CoreEvent::HostKeyOffers { session: id, .. }
            | CoreEvent::ServerFigures { session: id, .. }
            | CoreEvent::SessionLogFailed { session: id, .. }
            | CoreEvent::SessionLog { session: id, .. }
            | CoreEvent::SessionRemoved { session: id } => *id == session,
            CoreEvent::GroupChanged { .. } => false,
        })
        .collect();
    (session, seen)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_with_a_legacy_algorithm_names_it_and_one_that_uses_none_says_nothing() {
    let Some(fixture) = legacy_fixture().await else {
        return;
    };
    let core = &fixture.core;
    let mut events = core.subscribe();

    // Old equipment: the first legacy key exchange and cipher in the app's order, named once,
    // as soon as the connection is up and before its terminal is asked for.
    let (legacy, seen) = events_of(core, "legacy", &mut events).await;
    let expected = vec![
        "diffie-hellman-group14-sha1".to_string(),
        "aes256-cbc".to_string(),
    ];
    let named: Vec<usize> = seen
        .iter()
        .enumerate()
        .filter(|(_, event)| matches!(event, CoreEvent::LegacyAlgorithms { .. }))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(named.len(), 1, "announced once: {seen:?}");
    assert_eq!(
        seen[named[0]],
        CoreEvent::LegacyAlgorithms {
            session: legacy,
            algorithms: expected.clone(),
        }
    );
    let opening = seen
        .iter()
        .position(|event| {
            matches!(
                event,
                CoreEvent::SessionChanged {
                    state: SessionState::Connecting {
                        stage: ConnectStage::Opening
                    },
                    ..
                }
            )
        })
        .expect("its terminal was asked for");
    assert!(named[0] < opening, "before the terminal: {seen:?}");
    let listed = core.sessions();
    let summary = listed
        .iter()
        .find(|summary| summary.session == legacy)
        .expect("listed");
    assert_eq!(
        summary.legacy_algorithms, expected,
        "a window that comes later learns it"
    );
    // Every session over SSH says its key exchange and whether it is post-quantum (AUTH-10),
    // once, before its terminal: the old server's is not.
    let old = vec![classical_keys("diffie-hellman-group14-sha1", false)];
    assert_eq!(key_exchanges(&seen), vec![(old.clone(), true)], "{seen:?}");
    assert_eq!(summary.key_exchanges, old);

    // The switch on and a server that offers better: nothing legacy is used, nothing is said.
    let (modern, seen) = events_of(core, "modern", &mut events).await;
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, CoreEvent::LegacyAlgorithms { .. })),
        "{seen:?}"
    );
    let listed = core.sessions();
    let summary = listed
        .iter()
        .find(|summary| summary.session == modern)
        .expect("listed");
    assert!(summary.legacy_algorithms.is_empty());
    // A server that offers better: the exchange is post-quantum, and said all the same.
    let new = vec![classical_keys("mlkem768x25519-sha256", true)];
    assert_eq!(key_exchanges(&seen), vec![(new.clone(), true)], "{seen:?}");
    assert_eq!(summary.key_exchanges, new);
    core.close(legacy);
    core.close(modern);
}

/// The one hop of a session to testing/docker with its exchange `name`: its servers' host
/// keys and `id_ed25519` are classical (ADR-029).
fn classical_keys(name: &str, post_quantum: bool) -> HopKeyExchange {
    HopKeyExchange {
        hop: 1,
        name: name.into(),
        post_quantum,
        host_key: HostKeyPart::Key {
            algorithm: "ssh-ed25519".into(),
            post_quantum: false,
        },
        login: LoginPart::Key {
            algorithm: "ssh-ed25519".into(),
            post_quantum: false,
        },
    }
}

/// Each announcement of a session's key exchanges among `seen`, and whether it came before
/// the session's terminal was asked for.
fn key_exchanges(seen: &[CoreEvent]) -> Vec<(Vec<HopKeyExchange>, bool)> {
    let opening = seen.iter().position(|event| {
        matches!(
            event,
            CoreEvent::SessionChanged {
                state: SessionState::Connecting {
                    stage: ConnectStage::Opening
                },
                ..
            }
        )
    });
    seen.iter()
        .enumerate()
        .filter_map(|(at, event)| match event {
            CoreEvent::KeyExchanges { exchanges, .. } => Some((
                exchanges.clone(),
                opening.is_some_and(|opening| at < opening),
            )),
            _ => None,
        })
        .collect()
}

/// The notice of a session's key exchange (AUTH-10) for the exchanges this app now offers: a
/// server whose only post-quantum exchange is sntrup761 (OpenSSH 9.0 to 9.8) is said to be
/// post-quantum, and one with none (curve25519 alone) is said not to be, both before the
/// session's terminal and in its summary.
#[tokio::test(flavor = "multi_thread")]
async fn the_notice_says_post_quantum_for_sntrup761_and_not_for_curve25519_alone() {
    let (Some(sntrup), Some(classical), Some(keys)) = (
        env::address(env::SSH_SNTRUP),
        env::address(env::SSH_CLASSICAL_KEX),
        env::keys(),
    ) else {
        return;
    };
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let identity = keys.join("id_ed25519");
    let target = host_key(&keys, "target");
    let mut lines = String::new();
    for (id, addr) in [("sntrup", &sntrup), ("classical", &classical)] {
        let (host, port) = split(addr);
        write(
            root,
            &format!("servers/{id}.toml"),
            &server(&host, port, "[\"key\"]", Some(&identity)),
        );
        lines.push_str(&format!(
            "[{host}]:{port} {target}
"
        ));
    }
    let known_hosts = root.join("known_hosts");
    std::fs::write(&known_hosts, lines).expect("known_hosts written");
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );
    let mut events = core.subscribe();
    for (id, kex, post_quantum) in [
        ("sntrup", "sntrup761x25519-sha512", true),
        ("classical", "curve25519-sha256", false),
    ] {
        let session = core
            .open(&key(id), SIZE, Arc::new(NonInteractive))
            .await
            .expect("the server resolves");
        let mut seen = Vec::new();
        events_until(&mut events, &mut seen, "connected", |event| {
            matches!(
                event,
                CoreEvent::SessionChanged {
                    session: changed,
                    state: SessionState::Connected,
                } if *changed == session
            )
        })
        .await;
        let mine: Vec<CoreEvent> = seen
            .into_iter()
            .filter(|event| match event {
                CoreEvent::KeyExchanges { session: id, .. }
                | CoreEvent::SessionChanged { session: id, .. } => *id == session,
                _ => false,
            })
            .collect();
        let expected = vec![classical_keys(kex, post_quantum)];
        assert_eq!(
            key_exchanges(&mine),
            vec![(expected.clone(), true)],
            "{id}: {mine:?}"
        );
        let listed = core.sessions();
        let summary = listed
            .iter()
            .find(|summary| summary.session == session)
            .expect("listed");
        assert_eq!(summary.key_exchanges, expected, "{id}");
        assert!(summary.legacy_algorithms.is_empty(), "{id}");
        core.close(session);
    }
}

/// What is typed at a hidden prompt, which the log must never hold.
const TYPED_SECRET: &str = "typed-secret-8e2d71";

/// A session log (TERM-8, SEC-2): the output is in the file, as text without its control
/// sequences, and what was typed at a hidden prompt never is. A server named `../x` writes its
/// log inside the log folder all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_log_holds_the_output_and_never_what_was_typed() {
    let Some(servers) = servers() else { return };
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let logs = root.join("logs");
    let identity = servers.keys.join("id_ed25519");
    let (host, port) = &servers.target;
    let logged = format!(
        "{}[session]\nlog = true\n",
        server(host, *port, "[\"key\"]", Some(&identity))
    );
    write(root, "servers/target.toml", &logged);
    write(
        root,
        "servers/escape.toml",
        &format!("name = \"../x\"\n{logged}"),
    );
    let name = if *port == 22 {
        host.clone()
    } else {
        format!("[{host}]:{port}")
    };
    let known_hosts = root.join("known_hosts");
    std::fs::write(
        &known_hosts,
        format!("{name} {}\n", host_key(&servers.keys, "target")),
    )
    .expect("known_hosts written");
    let config = Config::load(root, &[]).with_session_log(SessionLogSettings {
        every_session: false,
        directory: logs.display().to_string(),
        file_name: "{name}.log".into(),
        format: LogFormat::Text,
    });
    let core = Core::new(
        config,
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );

    let session = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut view = View::attach(&core, session, true);
    view.until_connected().await;
    view.type_line(session, "printf '\\033[1;32mgreen-%s\\033[0m\\n' $((40+2))");
    view.until_text("green-42").await;
    view.type_line(
        session,
        "read -rsp 'secret-please: ' SECRET; echo \"read-${#SECRET}-chars\"",
    );
    view.until_text("secret-please: ").await;
    view.type_line(session, TYPED_SECRET);
    view.until_text(&format!("read-{}-chars", TYPED_SECRET.len()))
        .await;
    core.close(session);
    view.until_state("closed", |state| *state == SessionState::Closed)
        .await;

    let file = logs.join("target.log");
    let text = written(&file, &format!("read-{}-chars", TYPED_SECRET.len())).await;
    assert!(text.contains("green-42"), "{text}");
    assert!(
        !text.contains('\u{1b}'),
        "control sequences in the text log: {text:?}"
    );
    assert!(
        !text.contains(TYPED_SECRET),
        "the typed secret is in the log: {text}"
    );
    // The view got the same output, and the secret never came back from the server either.
    assert!(!view.text().contains(TYPED_SECRET));

    let escape = core
        .open(&key("escape"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the server named ../x resolves");
    let mut view = View::attach(&core, escape, true);
    view.until_connected().await;
    view.type_line(escape, "echo escaped-$((40+2))");
    view.until_text("escaped-42").await;
    core.close(escape);
    view.until_state("closed", |state| *state == SessionState::Closed)
        .await;
    let inside = logs.join(".._x.log");
    written(&inside, "escaped-42").await;
    assert!(!root.join("x.log").exists());
    let files: Vec<String> = std::fs::read_dir(&logs)
        .expect("the log folder")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(files.len(), 2, "{files:?}");
}

/// The text of the log `file` once it holds `needle`: the file is written by a thread of its
/// own, and flushed when the session's life ends.
async fn written(file: &Path, needle: &str) -> String {
    let waited = tokio::time::timeout(LIMIT, async {
        loop {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            if text.contains(needle) {
                return text;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    waited.unwrap_or_else(|_| {
        panic!(
            "{} never held {needle}: {:?}",
            file.display(),
            std::fs::read_to_string(file)
        )
    })
}

/// What a flooding session's view got and when: its batches' sizes and arrival times. It
/// acknowledges each at once, so only the pace of the session holds it back.
struct Timed {
    core: Core,
    view: std::sync::OnceLock<ViewId>,
    seen: mpsc::UnboundedSender<(std::time::Instant, usize)>,
}

impl ViewSink for Timed {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let at = std::time::Instant::now();
        if let Some(view) = self.view.get() {
            self.core.acknowledge(*view, batch.end());
        }
        self.seen
            .send((at, batch.bytes.len()))
            .map_err(|_| ViewGone)
    }

    fn state(&self, _: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }

    fn screen(&self, _: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
}

/// The batches that arrived while a key had been written less than `window` before, and how
/// long that was, from `from` on: the time covered by `[key, key + window]` for each key.
fn paced_while_typing(
    keys: &[std::time::Instant],
    batches: &[(std::time::Instant, usize)],
    from: std::time::Instant,
    window: Duration,
) -> (usize, Duration) {
    let counted = batches
        .iter()
        .filter(|(at, _)| {
            *at >= from
                && keys
                    .iter()
                    .any(|key| *key <= *at && at.duration_since(*key) < window)
        })
        .count();
    let end = batches.last().map(|(at, _)| *at).unwrap_or(from);
    let mut covered = Duration::ZERO;
    let mut reached = from;
    for key in keys {
        let start = (*key).max(reached);
        let stop = (*key + window).min(end);
        if stop > start {
            covered += stop - start;
            reached = stop;
        }
    }
    (counted, covered)
}

/// SSH-112: while the person types into one session, another that floods sends at most one
/// batch of 128 KiB per frame, so the key does not wait behind its batches; the session typed
/// into is not held back; and once typing stops, the flood goes back to full speed.
#[tokio::test(flavor = "multi_thread")]
async fn while_one_session_is_typed_into_another_floods_at_a_gentler_pace() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers);
    let core = &fixture.core;
    let flooding = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let typed = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the target resolves");
    let mut waiting = View::attach(core, flooding, true);
    waiting.until_connected().await;
    let mut typing = View::attach(core, typed, true);
    typing.until_connected().await;

    let (sender, mut batches) = mpsc::unbounded_channel();
    let sink = Arc::new(Timed {
        core: core.clone(),
        view: std::sync::OnceLock::new(),
        seen: sender,
    });
    let timed = core
        .attach(flooding, sink.clone())
        .expect("the session exists");
    let _ = sink.view.set(timed);
    core.detach(waiting.id);
    command_bar(
        core,
        flooding,
        "head -c 400000000 /dev/zero | tr '\0' x; echo",
    );
    let started = tokio::time::timeout(LIMIT, async {
        let mut total = 0;
        while total < 4 * BATCH_MAX_BYTES {
            total += batches.recv().await.expect("the view is there").1;
        }
    })
    .await;
    assert!(started.is_ok(), "the flood did not start");

    // A key every 40 ms into the other session, for two seconds.
    let typing_started = std::time::Instant::now();
    let mut keys = Vec::new();
    let mut paced = Vec::new();
    while typing_started.elapsed() < Duration::from_secs(2) {
        core.write(typed, b"x".to_vec(), InputOrigin::View(typing.id));
        keys.push(std::time::Instant::now());
        let next = tokio::time::Instant::now() + Duration::from_millis(40);
        while let Ok(Some(batch)) = tokio::time::timeout_at(next, batches.recv()).await {
            // A batch already on its way when the first key came is not the new pace's.
            if typing_started.elapsed() > Duration::from_millis(100) {
                paced.push(batch);
            }
        }
        typing.drain();
    }
    let largest = paced.iter().map(|(_, len)| *len).max().unwrap_or(0);
    assert!(
        largest <= 128 * 1024,
        "a batch of {largest} bytes while another session was typed into"
    );
    // At most one batch a frame. Counted, not timed one gap at a time: on a loaded machine
    // the test's own task can see a batch late and the next on time, which says nothing of
    // the pace. Only the time a key had been written less than 200 ms before counts (inside
    // the core's 250 ms window), so a stretch where this task could not type is left out.
    let (counted, covered) = paced_while_typing(
        &keys,
        &paced,
        typing_started + Duration::from_millis(100),
        Duration::from_millis(200),
    );
    assert!(
        covered >= Duration::from_millis(500),
        "keys were written for only {covered:?} of the two seconds"
    );
    let frames = covered.as_secs_f64() / 0.016;
    // With the pace turned off, 419 batches came in 1.9 s of typing, over twice this bound
    // (185 there), each also over 128 KiB.
    let bound = (frames * 1.5).ceil() as usize + 5;
    assert!(
        counted <= bound,
        "{counted} batches in {covered:?} of typing ({frames:.0} frames) while another session was typed into"
    );
    assert!(counted >= 10, "{counted} batches in {covered:?} of typing");
    // The session typed into echoed every key meanwhile.
    typing
        .until("the keys' echo", |view| {
            view.text().matches('x').count() >= 40
        })
        .await;

    // Typing stopped: past the window, batches come back to back again.
    tokio::time::sleep(Duration::from_millis(400)).await;
    while batches.try_recv().is_ok() {}
    let mut free = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(1), async {
        while let Some(batch) = batches.recv().await {
            free.push(batch);
        }
    })
    .await;
    let fastest = free
        .windows(2)
        .map(|pair| pair[1].0.duration_since(pair[0].0))
        .min()
        .unwrap_or(Duration::MAX);
    let biggest = free.iter().map(|(_, len)| *len).max().unwrap_or(0);
    assert!(
        fastest < Duration::from_millis(14) || biggest > 128 * 1024,
        "the flood stayed slow once typing stopped: {} batches, {fastest:?} apart at the least, {biggest} bytes at the most",
        free.len()
    );
    core.close(flooding);
    core.close(typed);
}
