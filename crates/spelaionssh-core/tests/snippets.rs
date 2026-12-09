//! Snippets (WORK-9, SSH-73) against testing/docker's `target`, reached as two servers with
//! different hosts (`127.0.0.1` and `localhost`): a snippet with `${server.host}` sent to every
//! member of an input group reaches each with its own host. Without testing/docker's variables
//! the test says it was skipped, and skipped is not tested.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::snippets::SnippetFor;
use spelaionssh_core::{
    Config, ConnectionKey, Core, InputOrigin, Joining, KnownHosts, NonInteractive, OutputBatch,
    Sending, SessionId, SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

const SIZE: TerminalSize = TerminalSize {
    cols: 120,
    rows: 24,
};
const LIMIT: Duration = Duration::from_secs(30);

/// A view that answers cursor queries as xterm.js does.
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

impl Terminal {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes.lock().unwrap()).into_owned()
    }

    async fn until(&self, what: &str) {
        let waited = tokio::time::timeout(LIMIT, async {
            while !self.text().contains(what) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        assert!(
            waited.is_ok(),
            "timed out waiting for {what:?}: {:?}",
            self.text()
        );
    }
}

/// A core with `by-ip` (the target at `127.0.0.1`) and `by-name` (at `localhost`).
fn fixture() -> Option<(Core, tempfile::TempDir, u16)> {
    let target = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let (_, port) = target.rsplit_once(':').expect("host:port");
    let port: u16 = port.parse().expect("a port");
    std::fs::create_dir_all(root.join("servers")).unwrap();
    for (id, host) in [("by-ip", "127.0.0.1"), ("by-name", "localhost")] {
        std::fs::write(
            root.join(format!("servers/{id}.toml")),
            format!(
                "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\n",
                env::SSH_USER,
                keys.join("id_ed25519").display()
            ),
        )
        .unwrap();
    }
    let key = std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub"))
        .expect("target's host key");
    let mut fields = key.split_whitespace();
    let (kind, key) = (fields.next().expect("type"), fields.next().expect("key"));
    let known_hosts = root.join("known_hosts");
    std::fs::write(
        &known_hosts,
        format!("[127.0.0.1]:{port} {kind} {key}\n[localhost]:{port} {kind} {key}\n"),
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
    Some((core, dir, port))
}

async fn open(core: &Core, id: &str) -> (SessionId, Arc<Terminal>) {
    let session = core
        .open(
            &ConnectionKey::personal(ConnectionId::new(id)),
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
    (session, terminal)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_snippet_with_the_host_reaches_every_member_of_a_group_with_its_own_host() {
    let Some((core, _dir, port)) = fixture() else {
        return;
    };
    let (by_ip, ip_terminal) = open(&core, "by-ip").await;
    let (by_name, name_terminal) = open(&core, "by-name").await;
    // Both at their prompts.
    ip_terminal.until("$ ").await;
    name_terminal.until("$ ").await;
    let group = core.join(None, by_ip, Joining::NotAsked).expect("a group");
    core.join(Some(group), by_name, Joining::NotAsked)
        .expect("joins it");
    let members: Vec<SessionId> = core
        .groups()
        .into_iter()
        .find(|found| found.group == group)
        .expect("the group")
        .members;
    assert_eq!(members.len(), 2);

    // `$$` is a `$` for the shell: its own arithmetic shows the line ran there, as a whole.
    let line = "echo at-${server.host}:${server.port}-$$((6*7))";
    let preview = core.preview_snippet(&members, line).expect("a preview");
    let lines: Vec<&str> = preview
        .iter()
        .map(|one| match &one.line {
            SnippetFor::Line(line) => line.as_str(),
            SnippetFor::Refused { .. } => panic!("a personal server's values go as written"),
        })
        .collect();
    assert!(lines.contains(&format!("echo at-127.0.0.1:{port}-$((6*7))").as_str()));
    assert!(lines.contains(&format!("echo at-localhost:{port}-$((6*7))").as_str()));

    let sent = core
        .send_snippet(&members, line, Sending::NotAsked)
        .expect("sent");
    assert_eq!(sent.sent.len(), 2);
    ip_terminal
        .until(&format!("\r\nat-127.0.0.1:{port}-42\r\n"))
        .await;
    name_terminal
        .until(&format!("\r\nat-localhost:{port}-42\r\n"))
        .await;
    // Each got its own line once, and not the other's: the group repeated nothing.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let (ip_text, name_text) = (ip_terminal.text(), name_terminal.text());
    assert!(!ip_text.contains("at-localhost"), "{ip_text:?}");
    assert!(!name_text.contains("at-127.0.0.1"), "{name_text:?}");
    assert_eq!(ip_text.matches("-42\r\n").count(), 1, "{ip_text:?}");
    assert_eq!(name_text.matches("-42\r\n").count(), 1, "{name_text:?}");
    core.close(by_ip);
    core.close(by_name);
}
