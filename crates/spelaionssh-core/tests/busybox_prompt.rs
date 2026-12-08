//! Typing at a BusyBox prompt as it appears (SSH-184). BusyBox's `ash` asks the terminal where
//! its cursor is at every prompt, and drops the keys that reach it right after the answer. A
//! view here answers as xterm.js does, at once, and types one key per write the moment the
//! prompt shows: every key must reach the shell, in order, and nothing else. Against
//! testing/docker's `target` (Alpine, BusyBox 1.37); without its variables the test says it was
//! skipped.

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

/// A view that answers cursor queries as xterm.js does, the moment it reads one.
#[derive(Default)]
struct Terminal {
    bytes: Mutex<Vec<u8>>,
    answers: Mutex<u32>,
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
                *self.0.answers.lock().unwrap() += 1;
                core.write(*session, b"\x1b[1;5R".to_vec(), InputOrigin::View(*view));
            }
        }
        Ok(())
    }
    fn screen(&self, drawing: Vec<u8>) -> Result<(), ViewGone> {
        self.0.bytes.lock().unwrap().extend(drawing);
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

    async fn until(&self, what: &str, done: impl Fn(&str) -> bool) {
        let waited = tokio::time::timeout(LIMIT, async {
            while !done(&self.text()) {
                tokio::time::sleep(Duration::from_millis(2)).await;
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
             identity_file = '{}'\n",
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

#[tokio::test(flavor = "multi_thread")]
async fn keys_typed_as_the_prompt_appears_all_reach_busybox_s_shell() {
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
    // Three prompts in a row, each typed into the moment it shows.
    for (round, line) in [
        "echo first-$((6*7))",
        "echo second-$((7*8))",
        "echo third-$((8*9))",
    ]
    .into_iter()
    .enumerate()
    {
        terminal
            .until("the shell's prompt and its question", |text| {
                text.matches("\x1b[6n").count() > round
            })
            .await;
        for byte in format!("{line}\r").bytes() {
            core.write(session, vec![byte], InputOrigin::View(view));
        }
    }
    for answer in ["first-42", "second-56", "third-72"] {
        terminal
            .until(answer, |text| text.contains(&format!("{answer}\r\n")))
            .await;
    }
    let text = terminal.text();
    assert!(
        !text.contains("not found"),
        "a line lost its start: {text:?}"
    );
    assert!(
        !text.contains("syntax error"),
        "a line lost its start: {text:?}"
    );
    assert!(*terminal.answers.lock().unwrap() >= 3);
    core.close(session);
}
