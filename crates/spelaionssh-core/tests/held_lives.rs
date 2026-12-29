//! While an update of the app is installed no session starts to connect (SSH-423): it would end
//! with the app, and nobody would have been asked. With a Telnet device of this test's own, on
//! this computer, and a program that is on every one.

use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::QuickTarget;
use spelaionssh_core::local::LocalProgram;
use spelaionssh_core::{
    Config, Core, CoreEvent, FailureKind, KnownHosts, NonInteractive, SessionId, SessionState,
    Subscription, TerminalSize,
};

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

fn core(folder: &std::path::Path) -> Core {
    Core::new(
        Config::load(folder, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: folder.join("known_hosts"),
        },
    )
}

/// A device that answers nothing until it is told to.
fn device() -> TcpListener {
    let device = TcpListener::bind("127.0.0.1:0").unwrap();
    device.set_nonblocking(true).unwrap();
    device
}

fn open(core: &Core, device: &TcpListener) -> SessionId {
    let address = device.local_addr().unwrap();
    core.open_quick(
        &QuickTarget::parse(&format!("telnet://{address}")).unwrap(),
        SIZE,
        Arc::new(NonInteractive),
    )
}

/// The next connection the device gets.
async fn reached(device: &TcpListener) -> TcpStream {
    tokio::time::timeout(LIMIT, async {
        loop {
            match device.accept() {
                Ok((stream, _)) => return stream,
                Err(_) => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
    })
    .await
    .expect("the device is reached")
}

/// The first state `session` goes through that `stop` accepts.
async fn until(
    events: &mut Subscription<CoreEvent>,
    session: SessionId,
    stop: impl Fn(&SessionState) -> bool,
) -> SessionState {
    tokio::time::timeout(LIMIT, async {
        loop {
            match events.recv().await.expect("the core is there") {
                CoreEvent::SessionChanged {
                    session: changed,
                    state,
                } if changed == session && stop(&state) => return state,
                _ => {}
            }
        }
    })
    .await
    .expect("in time")
}

/// Refused because of the update, and nothing else.
fn refused(state: &SessionState) -> bool {
    matches!(state, SessionState::Failed { failure } if failure.kind == FailureKind::UpdateInstalling)
}

fn stopped(state: &SessionState) -> bool {
    !state.is_live()
}

#[tokio::test]
async fn a_session_opened_while_an_update_is_installed_reaches_nothing() {
    let folder = spelaionssh_testing::folder();
    let core = core(folder.path());
    let device = device();
    let mut events = core.subscribe();

    let held = core.hold_new_lives();
    assert!(held.live().is_empty());
    let session = open(&core, &device);
    let state = until(&mut events, session, stopped).await;
    assert!(refused(&state), "{state:?}");
    // One that asks again and again gets no further.
    for _ in 0..3 {
        core.reconnect(session, Arc::new(NonInteractive)).unwrap();
        let state = until(&mut events, session, stopped).await;
        assert!(refused(&state), "{state:?}");
    }
    assert!(core.live().is_empty());
    assert!(device.accept().is_err(), "the device was reached");

    // The installer did not start: the same tab connects.
    drop(held);
    core.reconnect(session, Arc::new(NonInteractive)).unwrap();
    until(&mut events, session, |state| {
        *state == SessionState::Connected
    })
    .await;
    let _stream = reached(&device).await;
    assert_eq!(core.live().len(), 1);
}

#[tokio::test]
async fn a_local_program_does_not_start_while_an_update_is_installed() {
    let folder = spelaionssh_testing::folder();
    let core = core(folder.path());
    let mut events = core.subscribe();
    let _held = core.hold_new_lives();
    let session = core
        .open_local(
            LocalProgram {
                name: "this test".into(),
                program: std::env::current_exe().unwrap().display().to_string(),
                args: vec!["--list".into()],
                env: Vec::new(),
                container: None,
            },
            SIZE,
        )
        .unwrap();
    let state = until(&mut events, session, stopped).await;
    assert!(refused(&state), "{state:?}");
}

#[tokio::test]
async fn a_session_already_live_goes_on_and_is_told_of() {
    let folder = spelaionssh_testing::folder();
    let core = core(folder.path());
    let device = device();
    let mut events = core.subscribe();
    // Held the moment after it opens: it counts, and it connects.
    let session = open(&core, &device);
    let held = core.hold_new_lives();
    assert_eq!(held.live(), core.live());
    assert_eq!(held.live().len(), 1);
    let state = until(&mut events, session, |state| {
        *state == SessionState::Connected || stopped(state)
    })
    .await;
    assert_eq!(state, SessionState::Connected);
}

#[tokio::test]
async fn a_session_connected_again_is_another_life() {
    let folder = spelaionssh_testing::folder();
    let core = core(folder.path());
    let device = device();
    let mut events = core.subscribe();
    let session = open(&core, &device);
    until(&mut events, session, |state| {
        *state == SessionState::Connected
    })
    .await;
    let first = core.live();
    assert_eq!(first.len(), 1);

    drop(reached(&device).await);
    until(&mut events, session, stopped).await;
    assert!(core.live().is_empty());

    core.reconnect(session, Arc::new(NonInteractive)).unwrap();
    until(&mut events, session, |state| {
        *state == SessionState::Connected
    })
    .await;
    let again = core.live();
    assert_eq!(again.len(), 1);
    assert_ne!(again, first, "it is not the one there was");
}
