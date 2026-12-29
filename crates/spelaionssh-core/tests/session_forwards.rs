//! A server's forwards that start with its sessions (FWD-2, SSH-174), against testing/docker's
//! target: `with_session = true` starts with the first session that connects, on its
//! connection; a second session does not start it again; it stops when the last session
//! closes. A forward without the field does not start. The service it reaches is the target's
//! echo service, on the target's own loopback (127.0.0.1:7777). Without testing/docker's
//! variables the test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::forwards::{ForwardState, ForwardSummary};
use spelaionssh_core::{
    Config, Core, KnownHosts, NonInteractive, SessionId, SessionState, TerminalSize,
};
use spelaionssh_testing as env;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `ssh-ed25519 AAAA…` of `server`'s host key.
fn host_key(keys: &Path, server: &str) -> String {
    let path = keys
        .join("hostkeys")
        .join(server)
        .join("ssh_host_ed25519_key.pub");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut fields = text.split_whitespace();
    format!("{} {}", fields.next().unwrap(), fields.next().unwrap())
}

/// Waits until `check` holds, looking again every 50 ms.
async fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    tokio::time::timeout(LIMIT, async {
        loop {
            if let Some(value) = check() {
                return value;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what} in time"))
}

async fn connected(core: &Core, session: SessionId) {
    until("the session connected", || {
        core.sessions()
            .iter()
            .any(|summary| summary.session == session && summary.state == SessionState::Connected)
            .then_some(())
    })
    .await;
}

/// Sends a line through `127.0.0.1:port` and expects it back.
async fn echoes(port: u16, line: &[u8]) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(line).await.unwrap();
    let mut back = vec![0u8; line.len()];
    tokio::time::timeout(LIMIT, stream.read_exact(&mut back))
        .await
        .expect("the echo in time")
        .unwrap();
    assert_eq!(back, line);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forward_starts_with_the_first_session_and_stops_with_the_last() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let (host, port) = target.rsplit_once(':').unwrap();
    write(
        dir.path(),
        "servers/web.toml",
        &format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n\n\
             [[forwards]]\ntype = \"local\"\nport = 0\nto_host = \"127.0.0.1\"\nto_port = 7777\n\
             with_session = true\n\n\
             [[forwards]]\ntype = \"dynamic\"\nport = 0\n",
            env::SSH_USER,
            keys.join("id_ed25519").display(),
        ),
    );
    let known_hosts = dir.path().join("known_hosts");
    std::fs::write(
        &known_hosts,
        format!("[{host}]:{port} {}\n", host_key(&keys, "target")),
    )
    .unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );
    let web = ConnectionKey::personal(ConnectionId::new("web"));
    let listening = |core: &Core| -> Option<(ForwardSummary, u16)> {
        core.forwards()
            .list()
            .into_iter()
            .find_map(|summary| match summary.state {
                ForwardState::Listening { port } => {
                    let port = u16::try_from(port).ok()?;
                    Some((summary, port))
                }
                ForwardState::Opening | ForwardState::Failed { .. } | ForwardState::Stopped => None,
            })
    };

    // The first session connects: its server's with-session forward starts, the other not.
    let first = core
        .open(&web, SIZE, Arc::new(NonInteractive))
        .await
        .unwrap();
    connected(&core, first).await;
    let (forward, local) = until("the forward listening", || listening(&core)).await;
    echoes(local, b"started with its session\n").await;
    assert_eq!(core.forwards().list().len(), 1, "only the with-session one");

    // A second session does not start it again.
    let second = core
        .open(&web, SIZE, Arc::new(NonInteractive))
        .await
        .unwrap();
    connected(&core, second).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(core.forwards().list().len(), 1, "started once");

    // Closing one of them leaves it running; closing the last stops it.
    core.close(first);
    until("the first session gone", || {
        (!core.sessions().iter().any(|s| s.session == first)).then_some(())
    })
    .await;
    assert!(
        core.forwards()
            .state(forward.id)
            .is_some_and(|s| s.is_live())
    );
    echoes(local, b"still running\n").await;
    core.close(second);
    until("the forward stopped", || {
        (core.forwards().state(forward.id) == Some(ForwardState::Stopped)).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        TcpStream::connect(("127.0.0.1", local)).await.is_err(),
        "nothing listens"
    );

    // A new session starts it again, as a new forward.
    let third = core
        .open(&web, SIZE, Arc::new(NonInteractive))
        .await
        .unwrap();
    connected(&core, third).await;
    let (again, local) = until("the forward listening again", || listening(&core)).await;
    assert_ne!(again.id, forward.id);
    echoes(local, b"started again\n").await;
    core.close(third);
    until("the forward stopped again", || {
        (core.forwards().state(again.id) == Some(ForwardState::Stopped)).then_some(())
    })
    .await;
}
