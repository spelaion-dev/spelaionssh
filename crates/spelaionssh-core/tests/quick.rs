//! Quick connect (CONN-5, SSH-38) against testing/docker (its README has the servers, the
//! variables and the keys): `user@host:port` opens an SSH session and `telnet://` a Telnet one,
//! with no file saved, and a quick session that failed reconnects from the same target. Without
//! testing/docker's variables each test says it was skipped, and skipped is not tested.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::QuickTarget;
use spelaionssh_core::{
    Config, Core, CoreEvent, HostInfo, InputOrigin, Interaction, KnownHosts, NonInteractive,
    Secret, SecretRequest, SessionId, SessionKind, SessionState, Subscription, TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// Answers every password question with `password`; trusts no unknown key.
struct Password(&'static str);

#[async_trait]
impl Interaction for Password {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("every key is pinned: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        match request {
            SecretRequest::Password { .. } | SecretRequest::Challenge { .. } => {
                Some(Secret::new(self.0))
            }
            other => panic!("only a password is asked: {other:?}"),
        }
    }
}

fn core(dir: &std::path::Path, keys: Option<&std::path::Path>) -> Core {
    Core::new(
        Config::load(dir, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: keys.map(|keys| keys.join("known_hosts")),
            app_file: dir.join("known_hosts"),
        },
    )
}

/// The states `session` goes through until one `stop` accepts.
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

#[tokio::test]
async fn a_quick_ssh_connection_opens_saves_nothing_and_reconnects_from_its_target() {
    let (Some(target), Some(keys)) = (env::address(env::SSH_TARGET), env::keys()) else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let core = core(dir.path(), Some(&keys));
    let quick = QuickTarget::parse(&format!("{}@{target}", env::SSH_USER)).unwrap();
    let mut events = core.subscribe();
    // The agent first, then the password: where an agent holds the test key (CI), it logs in.
    let session = core.open_quick(&quick, SIZE, Arc::new(Password(env::SSH_PASSWORD)));
    let connected = until(&mut events, session, |state| {
        matches!(state, SessionState::Failed { .. } | SessionState::Connected)
    })
    .await;
    assert_eq!(connected, SessionState::Connected);
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .unwrap();
    assert_eq!(summary.kind, SessionKind::Ssh);
    assert_eq!(summary.connection, None, "no saved connection");
    assert_eq!(summary.name, quick.text());

    // The shell ends; reconnected as the person asks, from the same target.
    core.write(session, b"exit\n".to_vec(), InputOrigin::CommandBar);
    let ended = until(&mut events, session, |state| {
        matches!(
            state,
            SessionState::Disconnected { .. } | SessionState::Failed { .. }
        )
    })
    .await;
    assert!(
        matches!(ended, SessionState::Disconnected { .. }),
        "{ended:?}"
    );
    core.reconnect(session, Arc::new(Password(env::SSH_PASSWORD)))
        .unwrap();
    let again = until(&mut events, session, |state| {
        matches!(state, SessionState::Failed { .. } | SessionState::Connected)
    })
    .await;
    assert_eq!(again, SessionState::Connected);
    core.close(session);
    let files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(files.is_empty(), "nothing was saved: {files:?}");
}

#[tokio::test]
async fn a_quick_telnet_connection_opens_a_telnet_session() {
    let Some(address) = env::address(env::TELNET) else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let core = core(dir.path(), None);
    let quick = QuickTarget::parse(&format!("telnet://{address}")).unwrap();
    let mut events = core.subscribe();
    let session = core.open_quick(&quick, SIZE, Arc::new(NonInteractive));
    let state = until(&mut events, session, |state| {
        matches!(state, SessionState::Failed { .. } | SessionState::Connected)
    })
    .await;
    assert_eq!(state, SessionState::Connected);
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .unwrap();
    assert_eq!(summary.kind, SessionKind::Telnet);
    core.close(session);
}
