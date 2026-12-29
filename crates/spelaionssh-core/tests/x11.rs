//! X11 forwarding (SSH-72, TERM-7) against testing/docker's target, which forwards X11 and has
//! `xauth` and `xset`. The X server is the test's own: it listens on `127.0.0.1:6000 + n` and
//! records the first packet of each connection that reaches it, then closes it.
//!
//! The barrier: a program on the server that presents the made-up cookie the session gave it
//! reaches the display, and with another cookie than the made-up one; a program with a wrong
//! cookie, or none, never does. With no X server the session still opens, and says why. Without
//! testing/docker's variables the test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::{
    Config, ConnectionKey, Core, CoreEvent, KnownHosts, NonInteractive, OutputBatch, SessionId,
    SessionNotice, SessionState, TerminalSize, ViewGone, ViewSink,
};
use spelaionssh_testing as env;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize {
    cols: 120,
    rows: 24,
};

struct Output(mpsc::UnboundedSender<Vec<u8>>);

impl ViewSink for Output {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        self.0.send(batch.bytes).map_err(|_| ViewGone)
    }
    fn state(&self, _: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
    fn screen(&self, _: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
}

/// The test's X server: a listener on the first free display from 40, recording the first
/// packet of each connection. A connection that sends nothing (the session checking that the
/// display answers) is not one. Its display's name and what it heard.
async fn x_server() -> (String, Arc<Mutex<Vec<Vec<u8>>>>) {
    let heard: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    for number in 40..90u16 {
        let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", 6000 + number)).await else {
            continue;
        };
        let record = heard.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let record = record.clone();
                tokio::spawn(async move {
                    let mut packet = vec![0u8; 512];
                    if let Ok(Ok(n)) =
                        tokio::time::timeout(Duration::from_secs(5), stream.read(&mut packet)).await
                        && n > 0
                    {
                        packet.truncate(n);
                        record.lock().unwrap().push(packet);
                    }
                });
            }
        });
        return (format!("127.0.0.1:{number}"), heard);
    }
    panic!("no free display between 40 and 89");
}

/// A display where nothing listens, and the socket that holds its port: bound, not listening,
/// so nothing else can listen there while the test holds it. A port bound and let go of could
/// be taken in between, or go on answering for a moment from a copy in a child process that
/// another test is starting.
fn silent_display() -> (String, tokio::net::TcpSocket) {
    for number in 90..140u16 {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        if socket.bind(([127, 0, 0, 1], 6000 + number).into()).is_ok() {
            return (format!("127.0.0.1:{number}"), socket);
        }
    }
    panic!("no free display between 90 and 139");
}

fn core(root: &Path, keys: &Path, target: &str, command: &str, display: &str) -> Core {
    let (host, port) = target.rsplit_once(':').unwrap();
    std::fs::create_dir_all(root.join("servers")).unwrap();
    std::fs::write(
        root.join("servers/target.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n\n[session]\nx11 = true\n\
             command = '''{}'''\n",
            env::SSH_USER,
            keys.join("id_ed25519").display(),
            command.replace('$', "$$"),
        ),
    )
    .unwrap();
    let host_key =
        std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub")).unwrap();
    let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
    let known = root.join("known_hosts");
    std::fs::write(&known, format!("[{host}]:{port} {}\n", typed.join(" "))).unwrap();
    Core::new(
        Config::load(root, &[]).with_x11_display(display),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: root.join("app_known_hosts"),
        },
    )
}

/// Opens the server, runs its command until it prints `DONE`, and returns its output and the
/// notices the session announced.
async fn run(core: &Core) -> (String, Vec<SessionNotice>) {
    let mut events = core.subscribe();
    let key = ConnectionKey::personal(ConnectionId::new("target"));
    let session: SessionId = core
        .open(&key, SIZE, Arc::new(NonInteractive))
        .await
        .expect("the server resolves");
    let (sender, mut received) = mpsc::unbounded_channel();
    core.attach(session, Arc::new(Output(sender)))
        .expect("the session exists");
    let mut notices = Vec::new();
    let mut text = String::new();
    let done = tokio::time::timeout(LIMIT, async {
        loop {
            tokio::select! {
                Some(bytes) = received.recv() => {
                    text.push_str(&String::from_utf8_lossy(&bytes));
                    if text.contains("DONE-") {
                        return;
                    }
                }
                Some(event) = events.recv() => match event {
                    CoreEvent::SessionNotices { session: id, notices: said } if id == session => {
                        notices = said;
                    }
                    CoreEvent::SessionChanged {
                        session: id,
                        state: SessionState::Failed { failure },
                    } if id == session => panic!("the session failed: {failure:?}"),
                    CoreEvent::SessionOpened { .. }
                    | CoreEvent::SessionChanged { .. }
                    | CoreEvent::SessionNotices { .. }
                    | CoreEvent::SessionOnConnection { .. }
                    | CoreEvent::SessionRemoved { .. }
                    | CoreEvent::LegacyAlgorithms { .. }
                    | CoreEvent::KeyExchanges { .. }
                    | CoreEvent::GroupChanged { .. }
                    | CoreEvent::SecretNotSaved { .. }
                    | CoreEvent::HostKeyOffers { .. }
                    | CoreEvent::ServerFigures { .. }
                    | CoreEvent::SessionLogFailed { .. }
                    | CoreEvent::SessionLog { .. } => {}
                },
            }
        }
    })
    .await;
    assert!(done.is_ok(), "the command's end in time; got {text:?}");
    // The notices are announced before the terminal opens, so before any output: when the
    // output is read first, they are already waiting among the events.
    while let Some(event) = events.try_recv() {
        if let CoreEvent::SessionNotices {
            session: id,
            notices: said,
        } = event
            && id == session
        {
            notices = said;
        }
    }
    core.close(session);
    (text, notices)
}

/// The cookie in an X11 connection's first packet (big- or little-endian), as `(name, data)`.
fn cookie(packet: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let read = |at: usize| {
        let bytes = [packet[at], packet[at + 1]];
        usize::from(if packet[0] == b'B' {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    };
    let (name, data) = (read(6), read(8));
    let data_at = 12 + name.div_ceil(4) * 4;
    (
        packet[12..12 + name].to_vec(),
        packet[data_at..data_at + data].to_vec(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_made_up_cookie_reaches_the_display_and_it_never_does_itself() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (display, heard) = x_server().await;

    // A wrong cookie, and none: nothing reaches the display.
    let dir = spelaionssh_testing::folder();
    let wrong = "echo display=$DISPLAY; \
                 xauth -f /tmp/spelaion-bad add \"$DISPLAY\" MIT-MAGIC-COOKIE-1 0123456789abcdef0123456789abcdef; \
                 XAUTHORITY=/tmp/spelaion-bad xset -q >/dev/null 2>&1; \
                 XAUTHORITY=/dev/null xset -q >/dev/null 2>&1; \
                 rm -f /tmp/spelaion-bad; echo DONE-$((1+1))";
    let core_wrong = core(dir.path(), &keys, &target, wrong, &display);
    let (text, notices) = run(&core_wrong).await;
    assert!(
        text.contains("display=localhost:1"),
        "sshd gave a display: {text:?}"
    );
    assert_eq!(
        notices,
        [SessionNotice::X11Forwarded {
            display: display.clone()
        }]
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        heard.lock().unwrap().is_empty(),
        "a wrong cookie, or none, reached the display"
    );

    // The cookie sshd wrote for the session: it reaches the display, as another cookie.
    let dir = spelaionssh_testing::folder();
    let right = "xauth list \"$DISPLAY\"; xset -q >/dev/null 2>&1; echo DONE-$((1+1))";
    let core_right = core(dir.path(), &keys, &target, right, &display);
    let (text, _) = run(&core_right).await;
    let made_up = text
        .split_whitespace()
        .skip_while(|word| *word != "MIT-MAGIC-COOKIE-1")
        .nth(1)
        .expect("xauth lists the made-up cookie")
        .to_owned();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let packets = heard.lock().unwrap().clone();
    assert_eq!(packets.len(), 1, "one connection reached the display");
    let (name, data) = cookie(&packets[0]);
    let data_hex: String = data.iter().map(|b| format!("{b:02x}")).collect();
    assert_ne!(
        data_hex, made_up,
        "the made-up cookie never reaches the display"
    );
    assert!(
        name.is_empty() || name == b"MIT-MAGIC-COOKIE-1",
        "the display's own cookie, or none: {name:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_x_server_the_session_opens_and_says_why() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (display, _held) = silent_display();
    let dir = spelaionssh_testing::folder();
    let core = core(
        dir.path(),
        &keys,
        &target,
        "echo display=${DISPLAY:-none}; echo DONE-$((1+1))",
        &display,
    );
    let (text, notices) = run(&core).await;
    assert!(
        text.contains("display=none"),
        "nothing was asked of the server: {text:?}"
    );
    match notices.as_slice() {
        [
            SessionNotice::X11Unavailable {
                display: Some(said),
                why,
            },
        ] => {
            assert_eq!(said, &display);
            assert!(why.contains(&display), "{why}");
        }
        other => panic!("{other:?}"),
    }
}
