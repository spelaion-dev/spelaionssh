//! The person's own X server (SSH-133): started for the first session with X11 forwarding, or
//! with the app, or by Start; stopped when the app closes, and only if the app started it.
//!
//! The X server is this test binary itself, run with an exact filter that runs only
//! [`stand_in_x_server`]: it notes that it started, then listens on `127.0.0.1:6000 + n` like an
//! X server on a TCP display. The session test needs testing/docker's target (it forwards X11);
//! without its variables it says it was skipped, and skipped is not tested. The others need no
//! server.
//!
//! Each test holds its display's port from the moment it chooses it: bound and not listening,
//! so nothing else can bind it and nothing answers there until the test means it to. Tests run
//! at once, and on Linux a child process another test is starting carries a copy of every
//! socket the test binary has open until it runs its program: a port bound and let go of to
//! "find a free one" can stay taken, or go on answering, for that moment. So the tests that
//! start an X server, which let go of their port for the stand-in to listen on it, take
//! [`STARTS`] first.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, XServerSettings, XServerStart};
use spelaionssh_core::under_way::Work;
use spelaionssh_core::x_server::XServerState;
use spelaionssh_core::{
    Config, ConnectionKey, Core, CoreEvent, KnownHosts, NonInteractive, SessionNotice,
    SessionState, TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);

/// The stand-in X server: run only through the tests' arguments (`stand_in_x_server <mode>
/// <port> <marker>`), never on its own. It appends a line to `marker` when it starts. `listen`
/// then serves the display, and `until_told` does until it is sent a byte; `silent` never answers, and appends a line every 100 ms instead,
/// so a test sees when it stops.
#[test]
#[ignore = "the stand-in program of the X server tests, run by them"]
fn stand_in_x_server() {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|arg| arg == "stand_in_x_server") else {
        return;
    };
    let (Some(mode), Some(port), Some(marker)) =
        (args.get(at + 1), args.get(at + 2), args.get(at + 3))
    else {
        return;
    };
    let note = || {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(marker)
            .unwrap();
        writeln!(file, "started").unwrap();
    };
    note();
    match mode.as_str() {
        "listen" => {
            let port: u16 = port.parse().unwrap();
            let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
            for stream in listener.incoming() {
                drop(stream);
            }
        }
        "until_told" => {
            let port: u16 = port.parse().unwrap();
            let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
            for stream in listener.incoming() {
                let mut said = [0];
                if stream.is_ok_and(|mut stream| stream.read(&mut said).is_ok_and(|n| n > 0)) {
                    return;
                }
            }
        }
        _ => loop {
            std::thread::sleep(Duration::from_millis(100));
            note();
        },
    }
}

/// Held by each test that starts an X server, from before it lets go of its display's port
/// until the stand-in listens there: no other test starts a child process in that time, which
/// could carry a copy of the port and keep it.
static STARTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A display where nothing listens, from `from`, with its port: bound by the socket returned,
/// which does not listen. The port stays the test's while it holds the socket.
fn free_display(from: u16) -> (String, u16, tokio::net::TcpSocket) {
    for number in from..from + 50 {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        if socket.bind(([127, 0, 0, 1], 6000 + number).into()).is_ok() {
            return (format!("127.0.0.1:{number}"), 6000 + number, socket);
        }
    }
    panic!("no free display from {from}");
}

fn answers(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(300))
        .is_ok()
}

fn stand_in(mode: &str, port: u16, marker: &Path, start: XServerStart) -> XServerSettings {
    XServerSettings {
        program: std::env::current_exe().unwrap().display().to_string(),
        args: vec![
            "stand_in_x_server".into(),
            mode.into(),
            port.to_string(),
            marker.display().to_string(),
            "--exact".into(),
            "--include-ignored".into(),
            "--quiet".into(),
        ],
        start,
    }
}

fn lines(marker: &Path) -> usize {
    std::fs::read_to_string(marker)
        .unwrap_or_default()
        .lines()
        .count()
}

fn plain_core(root: &Path) -> Core {
    Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: root.join("app_known_hosts"),
        },
    )
}

/// Waits for `condition`, for at most `LIMIT`.
async fn until(what: &str, condition: impl Fn() -> bool) {
    let waited = tokio::time::timeout(LIMIT, async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "{what}, in time");
}

/// The first session with X11 forwarding starts the X server and is forwarded to it; the next
/// one finds it running. Stopping it ends it, since the app started it.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_x11_session_starts_it_and_the_app_stops_what_it_started() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let starts = STARTS.lock().await;
    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let (display, port, reserved) = free_display(140);
    let marker = root.join("started.txt");
    let (host, ssh_port) = target.rsplit_once(':').unwrap();
    std::fs::create_dir_all(root.join("servers")).unwrap();
    std::fs::write(
        root.join("servers/target.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {ssh_port}\nuser = \"{}\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n\n[session]\nx11 = true\n\
             command = 'sleep 1'\n",
            env::SSH_USER,
            keys.join("id_ed25519").display(),
        ),
    )
    .unwrap();
    let host_key =
        std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub")).unwrap();
    let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
    let known: PathBuf = root.join("known_hosts");
    std::fs::write(&known, format!("[{host}]:{ssh_port} {}\n", typed.join(" "))).unwrap();
    let core = Core::new(
        Config::load(root, &[]).with_x11_display(&display),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: root.join("app_known_hosts"),
        },
    );
    core.x_server()
        .set(
            stand_in("listen", port, &marker, XServerStart::FirstSession),
            display.clone(),
        )
        .await;
    assert_eq!(core.x_server().status().await.state, XServerState::Off);
    assert_eq!(
        lines(&marker),
        0,
        "nothing starts before a session needs it"
    );
    // For the stand-in to listen on.
    drop(reserved);

    for round in 0..2 {
        let mut events = core.subscribe();
        let key = ConnectionKey::personal(ConnectionId::new("target"));
        let session = core
            .open(
                &key,
                TerminalSize { cols: 80, rows: 24 },
                Arc::new(NonInteractive),
            )
            .await
            .expect("it resolves");
        let notices = tokio::time::timeout(LIMIT, async {
            loop {
                match events.recv().await.expect("events") {
                    CoreEvent::SessionNotices {
                        session: id,
                        notices,
                    } if id == session => return notices,
                    CoreEvent::SessionChanged {
                        session: id,
                        state: SessionState::Failed { failure },
                    } if id == session => panic!("{failure:?}"),
                    _ => {}
                }
            }
        })
        .await
        .expect("the session's notices");
        assert_eq!(
            notices,
            [SessionNotice::X11Forwarded {
                display: display.clone()
            }],
            "round {round}"
        );
        // Told with the session it was started for, the first.
        if round == 0 {
            let work = core.under_way();
            let [Work::Session(life), Work::XServer(_, Some(of))] = work[..] else {
                panic!("{work:?}");
            };
            assert_eq!(of, life);
        }
        core.close(session);
    }
    assert_eq!(lines(&marker), 1, "started once, for the first session");
    assert_eq!(core.x_server().status().await.state, XServerState::Started);
    drop(starts);

    assert!(core.x_server().stop().await);
    until("the X server it started is gone", || !answers(port)).await;
    assert_eq!(core.x_server().status().await.state, XServerState::Off);
}

/// The one the app started is named before an update, which stops it, for as long as it runs; one
/// it did not start is not. None starts while the update is installed (SSH-429).
#[tokio::test(flavor = "multi_thread")]
async fn one_the_app_started_is_under_way_until_it_ends() {
    let dir = spelaionssh_testing::folder();
    let marker = dir.path().join("started.txt");
    let core = plain_core(dir.path());
    let starts = STARTS.lock().await;
    let (display, port, reserved) = free_display(350);
    core.x_server()
        .set(
            stand_in("listen", port, &marker, XServerStart::Never),
            display,
        )
        .await;
    let held = core.hold_new_work();
    let why = core.x_server().start().await.unwrap_err();
    assert!(why.contains("update"), "{why}");
    assert_eq!(lines(&marker), 0);
    drop((held, reserved));

    core.x_server().start().await.unwrap();
    drop(starts);
    let first = core.under_way();
    assert!(matches!(first[..], [Work::XServer(_, None)]), "{first:?}");
    // Asked for again, it is the same.
    core.x_server().start().await.unwrap();
    assert_eq!(core.under_way(), first);
    core.x_server().stop().await;
    assert!(core.under_way().is_empty());

    // One that answers, and that the person closes: nobody asks for its state meanwhile.
    let starts = STARTS.lock().await;
    let (display, port, reserved) = free_display(350);
    core.x_server()
        .set(
            stand_in("until_told", port, &marker, XServerStart::Never),
            display,
        )
        .await;
    drop(reserved);
    core.x_server().start().await.unwrap();
    drop(starts);
    let second = core.under_way();
    assert!(matches!(second[..], [Work::XServer(..)]), "{second:?}");
    assert_ne!(second, first);
    let mut told = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    told.write_all(b"q").unwrap();
    until("it is not under way", || core.under_way().is_empty()).await;
}

/// An X server the app did not start is used and never stopped, and nothing else is started.
#[tokio::test(flavor = "multi_thread")]
async fn one_already_running_is_left_alone() {
    let dir = spelaionssh_testing::folder();
    let (display, port, reserved) = free_display(200);
    // The X server that was there before: the port the test chose, never let go of.
    let listener = reserved.listen(16).unwrap();
    let marker = dir.path().join("started.txt");
    let core = plain_core(dir.path());
    core.x_server()
        .set(
            stand_in("listen", port, &marker, XServerStart::FirstSession),
            display.clone(),
        )
        .await;
    let status = core.x_server().start().await.unwrap();
    assert_eq!(status.state, XServerState::AlreadyRunning);
    assert_eq!(status.display.as_deref(), Some(display.as_str()));
    assert_eq!(lines(&marker), 0, "nothing was started");
    assert!(!core.x_server().stop().await, "not the app's to stop");
    assert!(answers(port), "still running");
    drop(listener);
}

/// One that never answers is stopped at the limit, and says so.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_does_not_answer_in_time_is_stopped() {
    let dir = spelaionssh_testing::folder();
    // Held to the end: nothing answers at the display, whatever runs meanwhile.
    let (display, port, _reserved) = free_display(260);
    let marker = dir.path().join("started.txt");
    let core = plain_core(dir.path());
    core.x_server()
        .set(
            stand_in("silent", port, &marker, XServerStart::Never),
            display.clone(),
        )
        .await;
    let _starts = STARTS.lock().await;
    let why = core.x_server().start().await.unwrap_err();
    assert!(
        why.contains(&format!("did not answer at {display} within 10 s")),
        "{why}"
    );
    // It was killed: its heartbeat stops.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let after = lines(&marker);
    assert!(after > 1, "it ran");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(lines(&marker), after, "it no longer runs");
    assert_eq!(core.x_server().status().await.state, XServerState::Off);
}

/// "With the app" starts it when asked at the app's start; the others do not. Dropping the core
/// stops what it started.
#[tokio::test(flavor = "multi_thread")]
async fn with_the_app_starts_it_and_dropping_the_core_stops_it() {
    let dir = spelaionssh_testing::folder();
    let starts = STARTS.lock().await;
    let (display, port, reserved) = free_display(320);
    let marker = dir.path().join("started.txt");
    let core = plain_core(dir.path());
    for start in [XServerStart::Never, XServerStart::FirstSession] {
        core.x_server()
            .set(stand_in("listen", port, &marker, start), display.clone())
            .await;
        assert!(
            core.x_server().start_with_app().await.is_none(),
            "{start:?}"
        );
    }
    core.x_server()
        .set(
            stand_in("listen", port, &marker, XServerStart::WithApp),
            display.clone(),
        )
        .await;
    // For the stand-in to listen on.
    drop(reserved);
    let status = core.x_server().start_with_app().await.unwrap().unwrap();
    assert_eq!(status.state, XServerState::Started);
    assert!(answers(port));
    drop(starts);
    drop(core);
    until("the X server is gone with the core", || !answers(port)).await;
}
