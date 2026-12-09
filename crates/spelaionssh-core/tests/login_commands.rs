//! Login commands (TERM-11, SSH-73) against testing/docker's `target` (Alpine, whose BusyBox
//! shell asks where the cursor is at every prompt and drops keys sent too soon after its
//! answer). They run once per login the person asked for: opening, and a reconnect on request.
//! A view that attaches or leaves, and time passing, send nothing. Without testing/docker's
//! variables the test says it was skipped, and skipped is not tested.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::{
    Config, ConnectionKey, Core, InputOrigin, KnownHosts, NonInteractive, OutputBatch, SessionId,
    SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
const LIMIT: Duration = Duration::from_secs(30);
/// What each login runs; its output is `login-42` on a line of its own, which the line itself
/// does not hold. In the file each `$` is written `$$`.
const LOGIN: &str = "echo login-$$((40 + 2))";
const ANSWER: &str = "\r\nlogin-42\r\n";

/// A view that answers cursor queries as xterm.js does, the moment it reads one.
#[derive(Default)]
struct Terminal {
    bytes: Mutex<Vec<u8>>,
    core: Mutex<Option<(Core, ViewId, SessionId)>>,
}

struct Sink(Arc<Terminal>);

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        let asks = batch.bytes.windows(4).any(|w| w == b"\x1b[6n");
        self.0.bytes.lock().unwrap().extend(batch.bytes);
        if let Some((core, view, session)) = self.0.core.lock().unwrap().as_ref() {
            core.acknowledge(*view, end);
            if asks {
                core.write(*session, b"\x1b[1;5R".to_vec(), InputOrigin::View(*view));
            }
        }
        Ok(())
    }
    fn screen(&self, _: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
    fn state(&self, _: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
}

/// A view that only watches: it never writes.
struct Quiet;

impl ViewSink for Quiet {
    fn output(&self, _: OutputBatch) -> Result<(), ViewGone> {
        Ok(())
    }
    fn screen(&self, _: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
    fn state(&self, _: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
}

impl Terminal {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes.lock().unwrap()).into_owned()
    }

    fn logins(&self) -> usize {
        self.text().matches(ANSWER).count()
    }

    async fn until(&self, what: &str, done: impl Fn(&Terminal) -> bool) {
        let waited = tokio::time::timeout(LIMIT, async {
            while !done(self) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        assert!(
            waited.is_ok(),
            "timed out waiting for {what}: {:?}",
            self.text()
        );
    }
}

fn fixture() -> Option<(Core, tempfile::TempDir)> {
    let target = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let (host, port) = target.rsplit_once(':').expect("host:port");
    std::fs::create_dir_all(root.join("servers")).unwrap();
    std::fs::write(
        root.join("servers/target.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n[session]\nlogin_commands = [\"{LOGIN}\"]\n",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        ),
    )
    .unwrap();
    let key = std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub"))
        .expect("target's host key");
    let mut fields = key.split_whitespace();
    let known_hosts = root.join("known_hosts");
    std::fs::write(
        &known_hosts,
        format!(
            "[{host}]:{port} {} {}\n",
            fields.next().expect("type"),
            fields.next().expect("key")
        ),
    )
    .unwrap();
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );
    Some((core, dir))
}

fn state(core: &Core, session: SessionId) -> Option<SessionState> {
    core.sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .map(|summary| summary.state)
}

#[tokio::test(flavor = "multi_thread")]
async fn login_commands_run_once_per_login_and_never_on_their_own() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    let session = core
        .open(
            &ConnectionKey::personal(ConnectionId::new("target")),
            SIZE,
            Arc::new(NonInteractive),
        )
        .await
        .expect("the session opens");
    let terminal = Arc::new(Terminal::default());
    let view = core
        .attach(session, Arc::new(Sink(terminal.clone())))
        .expect("the session is there");
    *terminal.core.lock().unwrap() = Some((core.clone(), view, session));

    // The first login runs them, whole: BusyBox's question and its answer do not eat them.
    terminal
        .until("the login command's output", |t| t.logins() == 1)
        .await;
    let text = terminal.text();
    assert!(
        !text.contains("not found"),
        "a line lost its start: {text:?}"
    );

    // Another view comes and goes, and time passes: nothing is sent again.
    let other = core.attach(session, Arc::new(Quiet)).expect("still there");
    core.detach(other);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(terminal.logins(), 1, "{:?}", terminal.text());

    // The shell ends; nothing reconnects on its own, so nothing runs.
    core.write(session, b"exit\r".to_vec(), InputOrigin::View(view));
    tokio::time::timeout(LIMIT, async {
        while !matches!(
            state(&core, session),
            Some(SessionState::Disconnected { .. })
        ) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the session ends with its shell");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(terminal.logins(), 1);

    // The person reconnects: a new login, which runs them once more.
    core.reconnect(session, Arc::new(NonInteractive))
        .expect("the server resolves");
    terminal
        .until("the second login's command output", |t| t.logins() == 2)
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(terminal.logins(), 2, "{:?}", terminal.text());
    core.close(session);
}
