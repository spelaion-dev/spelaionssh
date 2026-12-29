//! A session's connection log (TERM-12, SSH-156) against testing/docker (its README has the
//! servers, the variables and the keys): what each hop did is there, in order, with why the
//! session stopped; and no password, passphrase or wrong answer the person typed is in it.
//! Without testing/docker's variables each test says it was skipped, and skipped is not tested.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::{
    Config, Core, CoreEvent, HostInfo, Interaction, KnownHosts, LogLine, Secret, SecretRequest,
    SessionId, SessionState, Subscription, TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
const WRONG: &str = "wrong-answer-7c1e";

/// Answers each secret question from `answers`, in order; trusts no unknown key.
struct Answers {
    answers: Vec<&'static str>,
    next: AtomicUsize,
}

impl Answers {
    fn new(answers: &[&'static str]) -> Arc<Self> {
        Arc::new(Self {
            answers: answers.to_vec(),
            next: AtomicUsize::new(0),
        })
    }
}

#[async_trait]
impl Interaction for Answers {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("every key is pinned: {host:?}");
    }

    async fn ask_secret(&self, _request: &SecretRequest) -> Option<Secret> {
        let index = self.next.fetch_add(1, Ordering::SeqCst);
        self.answers.get(index).map(|answer| Secret::new(*answer))
    }
}

async fn until(events: &mut Subscription<CoreEvent>, session: SessionId) -> SessionState {
    tokio::time::timeout(LIMIT, async {
        loop {
            if let CoreEvent::SessionChanged {
                session: changed,
                state,
            } = events.recv().await.expect("the core is there")
                && changed == session
                && matches!(state, SessionState::Connected | SessionState::Failed { .. })
            {
                return state;
            }
        }
    })
    .await
    .expect("in time")
}

fn text(log: &[LogLine]) -> String {
    log.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn a_sessions_log_tells_each_hop_and_holds_no_password_passphrase_or_wrong_answer() {
    let (Some(target), Some(keys)) = (env::address(env::SSH_TARGET), env::keys()) else {
        return;
    };
    let (host, port) = target.rsplit_once(':').unwrap();
    let dir = spelaionssh_testing::folder();
    std::fs::create_dir_all(dir.path().join("servers")).unwrap();
    std::fs::write(
        dir.path().join("servers/password.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"password\"]\n",
            env::SSH_USER
        ),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("servers/passphrase.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\n",
            env::SSH_USER,
            keys.join("id_ed25519_pass").display()
        ),
    )
    .unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(keys.join("known_hosts")),
            app_file: dir.path().join("known_hosts"),
        },
    );
    let mut events = core.subscribe();
    let key = |id: &str| ConnectionKey::personal(ConnectionId::new(id));

    // A wrong password: the session fails; reconnected with the right one, it connects.
    let password = core
        .open(&key("password"), SIZE, Answers::new(&[WRONG]))
        .await
        .unwrap();
    assert!(matches!(
        until(&mut events, password).await,
        SessionState::Failed { .. }
    ));
    core.reconnect(password, Answers::new(&[env::SSH_PASSWORD]))
        .unwrap();
    assert_eq!(until(&mut events, password).await, SessionState::Connected);

    // A wrong passphrase, then the right one.
    let passphrase = core
        .open(
            &key("passphrase"),
            SIZE,
            Answers::new(&[WRONG, env::KEY_PASSPHRASE]),
        )
        .await
        .unwrap();
    assert_eq!(
        until(&mut events, passphrase).await,
        SessionState::Connected
    );

    let password_log = text(&core.session_log(password));
    let passphrase_log = text(&core.session_log(passphrase));
    for log in [&password_log, &passphrase_log] {
        assert!(log.contains("hop 1: reaching"), "{log}");
        assert!(log.contains("host key"), "{log}");
        assert!(log.contains("connection 1"), "{log}");
        for secret in [env::SSH_PASSWORD, env::KEY_PASSPHRASE, WRONG] {
            assert!(!log.contains(secret), "a secret in the log:\n{log}");
        }
    }
    // The first life failed and said why, before the second connected.
    let failed = password_log.find("not connected:").expect("why it failed");
    let reached = password_log.rfind("connection 1").unwrap();
    assert!(failed < reached, "{password_log}");
    // Each line was also announced, in the order it was kept.
    let mut announced = Vec::new();
    while let Some(event) = events.try_recv() {
        if let CoreEvent::SessionLog { session, line } = event
            && session == passphrase
        {
            announced.push(line);
        }
    }
    let kept = core.session_log(passphrase);
    assert!(kept.ends_with(&announced), "{announced:?}");
    core.close(password);
    core.close(passphrase);
    tokio::time::timeout(LIMIT, async {
        while !matches!(events.recv().await, Some(CoreEvent::SessionRemoved { session }) if session == password) {}
    })
    .await
    .expect("removed");
    assert!(
        core.session_log(password).is_empty(),
        "gone with its session"
    );
}

#[tokio::test]
async fn password_helper_stderr_never_reaches_log_events_or_exported_lines() {
    #[cfg(windows)]
    let command = "echo diagnostic-marker-713 1>&2 && exit 4";
    #[cfg(not(windows))]
    let command = "echo diagnostic-marker-713 >&2; exit 4";

    let dir = spelaionssh_testing::folder();
    std::fs::create_dir(dir.path().join("servers")).unwrap();
    std::fs::write(
        dir.path().join("servers/helper.toml"),
        format!(
            "schema_version = 1\nhost = 'localhost'\nuser = 'u'\nauth = ['password']\npassword = {{ secret = 'cmd:{command}' }}\n"
        ),
    )
    .unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("known_hosts"),
        },
    );
    let mut events = core.subscribe();
    let session = core
        .open(
            &ConnectionKey::personal(ConnectionId::new("helper")),
            SIZE,
            Answers::new(&[]),
        )
        .await
        .unwrap();
    tokio::time::timeout(LIMIT, async {
        loop {
            if let CoreEvent::SessionLog {
                session: from,
                line,
            } = events.recv().await.unwrap()
                && from == session
            {
                assert!(!line.text.contains("diagnostic-marker-713"));
                if line.text.contains("exited with") {
                    break;
                }
            }
        }
    })
    .await
    .expect("helper exit status is logged");
    let export = text(&core.session_log(session));
    assert!(export.contains("exited with"));
    assert!(!export.contains("diagnostic-marker-713"));
}
