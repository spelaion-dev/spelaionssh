//! A server's character encoding (`terminal.encoding`) on SSH sessions, against the target of
//! `testing/docker` (its README). Telnet's is tested in `tests/telnet.rs`. Without its variables
//! a test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::{
    Config, ConnectionKey, Core, FailureKind, InputOrigin, KnownHosts, NonInteractive, OutputBatch,
    SessionId, SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;
use tokio::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// A core whose personal folder has the target as `latin1` (ISO-8859-1), `utf8` (no encoding
/// written) and `klingon` (an encoding that does not exist), logging in with testing/docker's
/// key, its host key stored.
struct Fixture {
    core: Core,
    _dir: tempfile::TempDir,
}

fn fixture() -> Option<Fixture> {
    let addr = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    let port: u16 = port.parse().expect("port");
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let server = |terminal: &str| {
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\n{terminal}",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        )
    };
    write(
        root,
        "servers/latin1.toml",
        &server("\n[terminal]\nencoding = \"iso-8859-1\"\n"),
    );
    write(root, "servers/utf8.toml", &server(""));
    write(
        root,
        "servers/klingon.toml",
        &server("\n[terminal]\nencoding = \"klingon-8\"\n"),
    );
    let name = if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    };
    let key_file = keys
        .join("hostkeys")
        .join("target")
        .join("ssh_host_ed25519_key.pub");
    let key = std::fs::read_to_string(&key_file).expect("the target's host key");
    let mut fields = key.split_whitespace();
    let line = format!(
        "{name} {} {}\n",
        fields.next().expect("type"),
        fields.next().expect("key")
    );
    std::fs::write(root.join("known_hosts"), line).expect("known_hosts");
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

/// A terminal in memory that keeps and acknowledges what it gets, and types as a person.
struct Terminal {
    core: Core,
    session: SessionId,
    view: ViewId,
    seen: mpsc::UnboundedReceiver<Seen>,
    text: Vec<u8>,
    searched: usize,
    states: Vec<SessionState>,
}

impl Terminal {
    async fn open(core: &Core, id: &str) -> Terminal {
        let session = core
            .open(
                &ConnectionKey::personal(ConnectionId::new(id)),
                SIZE,
                Arc::new(NonInteractive),
            )
            .await
            .expect("the server resolves");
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

    /// Waits for `needle` (UTF-8) in what arrived since the last match.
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

    fn type_line(&self, line: &str) {
        self.core.write(
            self.session,
            format!("{line}\n").into_bytes(),
            InputOrigin::View(self.view),
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_in_latin1_is_read_and_typed_in_its_encoding() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    let mut terminal = Terminal::open(core, "latin1").await;
    terminal
        .until_state("connected", |state| *state == SessionState::Connected)
        .await;
    // The server sends 0xF1: the terminal gets "ñ" in UTF-8.
    terminal.type_line("printf 'got-\\361-\\n'");
    terminal.until("got-ñ-").await;
    // Typed "ñ" (UTF-8 from the terminal) reaches the server as the single byte 0xF1.
    terminal.type_line("printf 'ñ' | od -An -tx1 | tr -d ' ' | sed 's/^/typed-/'");
    terminal.until("typed-f1").await;
    core.close(terminal.session);
}

#[tokio::test(flavor = "multi_thread")]
async fn utf8_passes_through_untouched() {
    let Some(fixture) = fixture() else { return };
    let core = &fixture.core;
    let mut terminal = Terminal::open(core, "utf8").await;
    terminal
        .until_state("connected", |state| *state == SessionState::Connected)
        .await;
    terminal.type_line("printf 'ñ' | od -An -tx1 | tr -d ' ' | sed 's/^/typed-/'");
    terminal.until("typed-c3b1").await;
    core.close(terminal.session);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_encoding_fails_the_session_naming_it() {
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
}
