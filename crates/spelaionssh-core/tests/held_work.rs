//! While an update of the app is installed nothing that would end with the app starts (SSH-423,
//! SSH-424), as nobody would have been asked. With a device of this test's own, on this computer,
//! which says nothing, and a program that is on every one. The transfers and the files open for
//! editing are in `edits_slow_server.rs`, which has a server of its own.

use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, ConnectionKey, QuickTarget};
use spelaionssh_core::forwards::{Forward, ForwardState, OpenForwardError};
use spelaionssh_core::local::LocalProgram;
use spelaionssh_core::runner::{Asking, Confirmation, RunId, RunOptions, RunState, StartError};
use spelaionssh_core::under_way::{UpdateInstalling, Work};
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

    let held = core.hold_new_work();
    assert!(held.under_way().is_empty());
    let session = open(&core, &device);
    let state = until(&mut events, session, stopped).await;
    assert!(refused(&state), "{state:?}");
    // One that asks again and again gets no further.
    for _ in 0..3 {
        core.reconnect(session, Arc::new(NonInteractive)).unwrap();
        let state = until(&mut events, session, stopped).await;
        assert!(refused(&state), "{state:?}");
    }
    assert!(core.under_way().is_empty());
    assert!(device.accept().is_err(), "the device was reached");

    // The installer did not start: the same tab connects.
    drop(held);
    core.reconnect(session, Arc::new(NonInteractive)).unwrap();
    until(&mut events, session, |state| {
        *state == SessionState::Connected
    })
    .await;
    let _stream = reached(&device).await;
    assert_eq!(core.under_way().len(), 1);
}

#[tokio::test]
async fn a_local_program_does_not_start_while_an_update_is_installed() {
    let folder = spelaionssh_testing::folder();
    let core = core(folder.path());
    let mut events = core.subscribe();
    let _held = core.hold_new_work();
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
    let held = core.hold_new_work();
    assert_eq!(held.under_way(), core.under_way());
    assert_eq!(held.under_way().len(), 1);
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
    let first = core.under_way();
    assert_eq!(first.len(), 1);

    drop(reached(&device).await);
    until(&mut events, session, stopped).await;
    assert!(core.under_way().is_empty());

    core.reconnect(session, Arc::new(NonInteractive)).unwrap();
    until(&mut events, session, |state| {
        *state == SessionState::Connected
    })
    .await;
    let again = core.under_way();
    assert_eq!(again.len(), 1);
    assert_ne!(again, first, "it is not the one there was");
}

/// `web`, an SSH server that is the silent `device`: what connects to it goes on connecting.
fn silent_server(folder: &std::path::Path, device: &TcpListener) -> ConnectionKey {
    std::fs::create_dir_all(folder.join("servers")).unwrap();
    std::fs::write(
        folder.join("servers/web.toml"),
        format!(
            "schema_version = 1\nhost = \"127.0.0.1\"\nport = {}\nuser = \"u\"\n",
            device.local_addr().unwrap().port()
        ),
    )
    .unwrap();
    ConnectionKey::personal(ConnectionId::new("web"))
}

/// Waits until `done`.
async fn becomes(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(LIMIT, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what} in time"));
}

fn run(core: &Core, server: &ConnectionKey) -> Result<RunId, StartError> {
    core.start_run(
        std::slice::from_ref(server),
        "uptime",
        RunOptions::default(),
        Confirmation::Servers,
        nobody(),
    )
}

fn nobody() -> Asking {
    Arc::new(
        |_: &ConnectionKey| -> Arc<dyn spelaionssh_core::Interaction> { Arc::new(NonInteractive) },
    )
}

#[tokio::test]
async fn no_run_starts_while_an_update_is_installed() {
    let folder = spelaionssh_testing::folder();
    let device = device();
    let web = silent_server(folder.path(), &device);
    let core = core(folder.path());
    let over = run(&core, &web).unwrap();
    core.runs().stop(over);
    becomes("the end of the run", || {
        core.runs().get(over).unwrap().state == RunState::Ended
    })
    .await;
    let going_on = run(&core, &web).unwrap();
    let of_it = core.under_way();
    assert!(matches!(of_it[..], [Work::Run(id, _)] if id == going_on));

    let held = core.hold_new_work();
    assert_eq!(held.under_way(), of_it);
    assert_eq!(
        run(&core, &web),
        Err(StartError::UpdateInstalling(UpdateInstalling))
    );
    let again = || core.run_again(over, 0, Confirmation::Servers, nobody());
    assert_eq!(again(), Err(StartError::UpdateInstalling(UpdateInstalling)));
    assert_eq!(core.runs().get(over).unwrap().state, RunState::Ended);
    assert_eq!(core.under_way(), of_it);

    // It was not installed.
    drop(held);
    assert_eq!(again(), Ok(()));
}

/// The person was told of a run: it ends, and starts again on a server.
#[tokio::test]
async fn a_run_started_again_is_another_thing_under_way() {
    let folder = spelaionssh_testing::folder();
    let device = device();
    let web = silent_server(folder.path(), &device);
    let core = core(folder.path());
    let id = run(&core, &web).unwrap();
    let told = core.under_way();
    core.runs().stop(id);
    becomes("the end of the run", || core.under_way().is_empty()).await;
    core.run_again(id, 0, Confirmation::Servers, nobody())
        .unwrap();
    let now = core.under_way();
    assert!(matches!(now[..], [Work::Run(same, _)] if same == id));
    assert_ne!(now, told);
}

#[tokio::test]
async fn no_forward_starts_while_an_update_is_installed() {
    let folder = spelaionssh_testing::folder();
    let device = device();
    let web = silent_server(folder.path(), &device);
    let core = core(folder.path());
    let open = || {
        let (core, web) = (core.clone(), web.clone());
        tokio::spawn(async move {
            core.open_forward(&web, Forward::Dynamic { port: 0 }, Arc::new(NonInteractive))
                .await
        })
    };
    let opening = open();
    becomes("a forward", || !core.forwards().list().is_empty()).await;
    let id = core.forwards().list()[0].id;

    let held = core.hold_new_work();
    assert_eq!(held.under_way(), [Work::Forward(id)]);
    assert_eq!(
        open().await.unwrap(),
        Err(OpenForwardError::UpdateInstalling(UpdateInstalling))
    );
    assert_eq!(core.forwards().state(id), Some(ForwardState::Opening));
    assert_eq!(core.forwards().list().len(), 1);

    // Stopped, it is not under way any more; and another can start once it was not installed.
    core.forwards().stop(id);
    assert!(core.under_way().is_empty());
    drop(held);
    let another = open();
    becomes("another forward", || core.under_way().len() == 1).await;
    opening.abort();
    another.abort();
}
