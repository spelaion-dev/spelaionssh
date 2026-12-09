//! Telnet sessions (ADR-012, TERM-9) against the Telnet server of `testing/docker` (BusyBox
//! `telnetd` with a login prompt; its README). The test types what a person would: the app
//! types no Telnet password. Without its variables a test says it was skipped, and skipped is
//! not tested.
//!
//! The routes to a Telnet device through hops and proxies are tested in the transport
//! (`crates/spelaion-transport/tests/stream.rs`): the configuration does not read network
//! profiles yet, so a session here reaches the device directly.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::{
    Config, ConnectionKey, Core, DisconnectReason, FailureKind, InputOrigin, KnownHosts,
    NonInteractive, OutputBatch, SessionId, SessionKind, SessionState, TerminalSize, ViewGone,
    ViewId, ViewSink,
};
use spelaionssh_testing as env;
use tokio::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// A core over a personal folder with the Telnet device as `device` (UTF-8), as `latin1` (ISO-8859-1), as `klingon` (an encoding that does not exist) and as
/// `nothing` (a port nothing listens on).
struct Fixture {
    core: Core,
    _dir: tempfile::TempDir,
}

fn fixture() -> Option<Fixture> {
    let addr = env::address(env::TELNET)?;
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let device = |terminal: &str| {
        format!(
            "schema_version = 1\nprotocol = \"telnet\"\nhost = \"{host}\"\nport = {port}\n\n[terminal]\n{terminal}\n"
        )
    };
    write(root, "servers/device.toml", &device("type = \"vt220\""));
    write(
        root,
        "servers/latin1.toml",
        &device("encoding = \"iso-8859-1\""),
    );
    write(
        root,
        "servers/klingon.toml",
        &device("encoding = \"klingon-8\""),
    );
    write(
        root,
        "servers/nothing.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"127.0.0.1\"\nport = 1\n",
    );
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: root.join("known_hosts"),
        },
    );
    Some(Fixture { core, _dir: dir })
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("folder created");
    std::fs::write(path, text).expect("file written");
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

enum Seen {
    State(SessionState),
    Output(Vec<u8>, u64),
}

struct Memory {
    seen: mpsc::UnboundedSender<Seen>,
}

impl ViewSink for Memory {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        self.seen
            .send(Seen::Output(batch.bytes, end))
            .map_err(|_| ViewGone)
    }

    fn screen(&self, _drawing: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }

    fn state(&self, state: &SessionState) -> Result<(), ViewGone> {
        self.seen
            .send(Seen::State(state.clone()))
            .map_err(|_| ViewGone)
    }
}

/// A terminal in memory: it keeps what it was sent, acknowledges it, and types as a person.
struct Terminal {
    core: Core,
    session: SessionId,
    view: ViewId,
    seen: mpsc::UnboundedReceiver<Seen>,
    text: Vec<u8>,
    /// How far `until` has searched.
    searched: usize,
    states: Vec<SessionState>,
}

impl Terminal {
    async fn open(core: &Core, id: &str) -> Terminal {
        let session = core
            .open(&key(id), SIZE, Arc::new(NonInteractive))
            .await
            .expect("the device resolves");
        let (sender, seen) = mpsc::unbounded_channel();
        let view = core
            .attach(session, Arc::new(Memory { seen: sender }))
            .expect("the session exists");
        Terminal {
            core: core.clone(),
            session,
            view,
            seen,
            text: Vec::new(),
            searched: 0,
            states: Vec::new(),
        }
    }

    fn take(&mut self, seen: Seen) {
        match seen {
            Seen::State(state) => self.states.push(state),
            Seen::Output(bytes, end) => {
                self.text.extend_from_slice(&bytes);
                self.core.acknowledge(self.view, end);
            }
        }
    }

    /// Waits for `needle` in what arrived since the last match.
    async fn until(&mut self, needle: &str) {
        let waited = tokio::time::timeout(LIMIT, async {
            loop {
                if let Some(at) = self.text[self.searched..]
                    .windows(needle.len())
                    .position(|w| w == needle.as_bytes())
                {
                    self.searched += at + needle.len();
                    return;
                }
                let seen = self.seen.recv().await.expect("the view is there");
                self.take(seen);
            }
        })
        .await;
        assert!(
            waited.is_ok(),
            "timed out waiting for {needle:?}; states {:?}; got {:?}",
            self.states,
            String::from_utf8_lossy(&self.text)
        );
    }

    async fn until_state(&mut self, what: &str, matches: impl Fn(&SessionState) -> bool) {
        let waited = tokio::time::timeout(LIMIT, async {
            while !self.states.last().is_some_and(&matches) {
                let seen = self.seen.recv().await.expect("the view is there");
                self.take(seen);
            }
        })
        .await;
        assert!(
            waited.is_ok(),
            "timed out waiting for {what}: {:?}",
            self.states
        );
    }

    /// Types `line` and Enter, as xterm.js sends it: a bare CR.
    fn type_line(&self, line: &str) {
        self.core.write(
            self.session,
            format!("{line}\r").into_bytes(),
            InputOrigin::View(self.view),
        );
    }

    async fn log_in(&mut self) {
        self.until("login: ").await;
        self.type_line(env::SSH_USER);
        self.until("Password: ").await;
        self.type_line(env::SSH_PASSWORD);
        // The shell answers with something the command line itself does not contain.
        self.type_line("echo logged-$((20 + 1))");
        self.until("logged-21").await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_telnet_session_logs_in_tells_its_size_and_resizes() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    let mut terminal = Terminal::open(core, "device").await;
    terminal
        .until_state("connected", |state| *state == SessionState::Connected)
        .await;
    let summary = core.sessions().into_iter().next().expect("listed");
    assert_eq!(summary.kind, SessionKind::Telnet);
    terminal.log_in().await;

    // The window size was negotiated (NAWS). BusyBox's telnetd never asks for the terminal
    // type (TTYPE): that answer is tested byte by byte in `src/telnet.rs`.
    terminal.type_line("echo size=$(stty size | tr ' ' x)");
    terminal.until("size=24x80").await;

    core.resize(
        terminal.view,
        TerminalSize {
            cols: 132,
            rows: 40,
        },
    );
    terminal.type_line("echo now=$(stty size | tr ' ' x)");
    terminal.until("now=40x132").await;

    // Logging out ends the session: the device closed the connection.
    terminal.type_line("exit");
    terminal
        .until_state("ended", |state| {
            matches!(
                state,
                SessionState::Disconnected {
                    reason: DisconnectReason::Ended { .. }
                }
            )
        })
        .await;
    core.close(terminal.session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_in_latin1_is_read_and_typed_in_its_encoding() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    let mut terminal = Terminal::open(core, "latin1").await;
    terminal.log_in().await;
    // The device sends 0xF1: the terminal gets "ñ" in UTF-8.
    terminal.type_line("printf 'got-\\361-\\n'");
    terminal.until("got-ñ-").await;
    // Typed "ñ" (UTF-8 from the terminal) reaches the device as the single byte 0xF1.
    terminal.type_line("printf 'ñ' | od -An -tx1 | tr -d ' ' | sed 's/^/typed-/'");
    terminal.until("typed-f1").await;
    core.close(terminal.session);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_encoding_or_a_device_that_does_not_answer_is_a_failure_saying_so() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;

    let mut terminal = Terminal::open(core, "klingon").await;
    terminal
        .until_state("failed", |state| {
            matches!(state, SessionState::Failed { .. })
        })
        .await;
    let Some(SessionState::Failed { failure }) = terminal.states.last() else {
        unreachable!()
    };
    assert!(
        matches!(&failure.kind, FailureKind::UnknownEncoding { encoding } if encoding == "klingon-8"),
        "{:?}",
        failure.kind
    );
    assert!(failure.message.contains("klingon-8"), "{}", failure.message);
    core.close(terminal.session);

    let mut terminal = Terminal::open(core, "nothing").await;
    terminal
        .until_state("failed", |state| {
            matches!(state, SessionState::Failed { .. })
        })
        .await;
    let Some(SessionState::Failed { failure }) = terminal.states.last() else {
        unreachable!()
    };
    assert!(
        matches!(
            &failure.kind,
            FailureKind::Unreachable {
                place: spelaionssh_core::FailedPlace::Device { .. },
                ..
            }
        ),
        "{:?}",
        failure.kind
    );
    assert!(
        failure.message.starts_with("could not reach 127.0.0.1:1"),
        "{}",
        failure.message
    );
    core.close(terminal.session);
}
