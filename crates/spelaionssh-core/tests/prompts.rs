//! A session's questions through [`Prompts`], the way the desktop app asks them, against the
//! servers in `testing/docker` (its README has the servers, the variables and the keys). Without
//! its variables a test says it was skipped, and skipped is not tested.
//!
//! Each test writes a personal folder of its own and a window in memory that answers every
//! question as the test says, recording what it was shown. They try to get around the barriers:
//! a window that accepts everything still cannot accept a changed key, and a cancelled question
//! fails the session cleanly, with nothing tried again.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::secrets::{Keychain, KeychainError};
use spelaionssh_core::{
    Answer, Asker, AskerGone, Config, ConnectionKey, Core, CoreEvent, FailureKind, KnownHosts,
    Prompt, PromptId, Prompts, Question, Secret, SessionId, SessionState, Subscription,
    TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
const WINDOW: &str = "main";

/// The servers: the target reached directly, and the target without SFTP, whose key the test's
/// `known_hosts` does not hold at first.
struct Servers {
    target: (String, u16),
    unknown: (String, u16),
    keys: PathBuf,
}

fn servers() -> Option<Servers> {
    let target = env::address(env::SSH_TARGET)?;
    let unknown = env::address(env::SSH_NOSFTP)?;
    let keys = env::keys()?;
    Some(Servers {
        target: split(&target),
        unknown: split(&unknown),
        keys,
    })
}

fn split(addr: &str) -> (String, u16) {
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    (host.to_string(), port.parse().expect("port"))
}

/// A core over a personal folder of its own. Its servers: `password` (the target, asking for
/// its password), `passphrase` (the target, with a key that has a passphrase) and `unknown` (a
/// server whose key nobody stored). With `changed`, the `known_hosts` holds another server's
/// key under the target's name.
struct Fixture {
    core: Core,
    known_hosts: PathBuf,
    _dir: tempfile::TempDir,
}

fn fixture(servers: &Servers, changed: bool) -> Fixture {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let (host, port) = &servers.target;
    let (unknown_host, unknown_port) = &servers.unknown;
    write(
        root,
        "servers/target.toml",
        &server(
            host,
            *port,
            "[\"key\"]",
            Some(&servers.keys.join("id_ed25519")),
        ),
    );
    write(
        root,
        "servers/password.toml",
        &server(host, *port, "[\"password\"]", None),
    );
    write(
        root,
        "servers/passphrase.toml",
        &server(
            host,
            *port,
            "[\"key\"]",
            Some(&servers.keys.join("id_ed25519_pass")),
        ),
    );
    write(
        root,
        "servers/unknown.toml",
        &server(
            unknown_host,
            *unknown_port,
            "[\"key\"]",
            Some(&servers.keys.join("id_ed25519")),
        ),
    );
    let known_hosts = root.join("known_hosts");
    let stored = if changed { "bastion2" } else { "target" };
    std::fs::write(
        &known_hosts,
        format!(
            "{} {}\n",
            name(host, *port),
            host_key(&servers.keys, stored)
        ),
    )
    .expect("known_hosts written");
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts.clone(),
        },
    );
    Fixture {
        core,
        known_hosts,
        _dir: dir,
    }
}

fn name(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

fn server(host: &str, port: u16, auth: &str, identity: Option<&Path>) -> String {
    let mut text = format!(
        "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = {auth}\n",
        env::SSH_USER
    );
    if let Some(identity) = identity {
        text.push_str(&format!("identity_file = '{}'\n", identity.display()));
    }
    text
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("folder created");
    std::fs::write(path, text).expect("file written");
}

/// `ssh-ed25519 AAAA…` of `server`'s host key.
fn host_key(keys: &Path, server: &str) -> String {
    let path = keys
        .join("hostkeys")
        .join(server)
        .join("ssh_host_ed25519_key.pub");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut fields = text.split_whitespace();
    format!(
        "{} {}",
        fields.next().expect("key type"),
        fields.next().expect("key")
    )
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

/// How the window in memory answers a question.
type Reply = Box<dyn Fn(&Question) -> Answer + Send + Sync>;

/// A window in memory: it records every question it is shown and answers it at once, as
/// `reply` says, through [`Prompts::answer`] like the app's page.
struct Window {
    prompts: Prompts,
    reply: Reply,
    shown: Mutex<Vec<Prompt>>,
    withdrawn: Mutex<Vec<PromptId>>,
}

impl Window {
    fn new(
        prompts: &Prompts,
        reply: impl Fn(&Question) -> Answer + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Window {
            prompts: prompts.clone(),
            reply: Box::new(reply),
            shown: Mutex::new(Vec::new()),
            withdrawn: Mutex::new(Vec::new()),
        })
    }

    fn shown(&self) -> Vec<Prompt> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Asker for Window {
    fn ask(&self, prompt: &Prompt) -> Result<(), AskerGone> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(prompt.clone());
        // The answer is checked by the core; this window would send anything.
        let _ = self
            .prompts
            .answer(WINDOW, prompt.id, (self.reply)(&prompt.question));
        Ok(())
    }

    fn withdraw(&self, id: PromptId) {
        self.withdrawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(id);
    }
}

/// Opens `id` with `window` answering its questions, and returns the states it went through
/// until it connected or failed.
async fn open(
    core: &Core,
    prompts: &Prompts,
    id: &str,
    window: &Arc<Window>,
) -> (SessionId, Vec<SessionState>) {
    let mut events = core.subscribe();
    let interaction = prompts.interaction(WINDOW, id, window.clone());
    let session = core
        .open(&key(id), SIZE, interaction)
        .await
        .expect("the server resolves");
    let states = settled(&mut events, session).await;
    (session, states)
}

/// Closes `session` and waits until it is gone. A server's sessions share its connection
/// (ADR-021), which closes with its last channel: a session opened before then would find it
/// still up and be asked nothing, where these tests want each one to log in.
async fn close(core: &Core, session: SessionId) {
    let mut events = core.subscribe();
    core.close(session);
    let gone = tokio::time::timeout(LIMIT, async {
        while core
            .sessions()
            .iter()
            .any(|summary| summary.session == session)
        {
            match events.recv().await {
                Some(CoreEvent::SessionRemoved { session: id }) if id == session => return,
                Some(_) => {}
                None => return,
            }
        }
    })
    .await;
    assert!(gone.is_ok(), "the session was not removed");
}

/// The states of `session` until it is connected or failed.
async fn settled(events: &mut Subscription<CoreEvent>, session: SessionId) -> Vec<SessionState> {
    let mut states = Vec::new();
    let waited = tokio::time::timeout(LIMIT, async {
        loop {
            let event = events.recv().await.expect("the core is there");
            let state = match event {
                CoreEvent::SessionOpened {
                    session: id, state, ..
                }
                | CoreEvent::SessionChanged { session: id, state }
                    if id == session =>
                {
                    state
                }
                CoreEvent::SessionOpened { .. }
                | CoreEvent::SessionChanged { .. }
                | CoreEvent::SessionOnConnection { .. }
                | CoreEvent::SessionRemoved { .. }
                | CoreEvent::LegacyAlgorithms { .. }
                | CoreEvent::KeyExchanges { .. }
                | CoreEvent::SessionNotices { .. }
                | CoreEvent::GroupChanged { .. }
                | CoreEvent::SecretNotSaved { .. }
                | CoreEvent::HostKeyOffers { .. }
                | CoreEvent::ServerFigures { .. }
                | CoreEvent::SessionLogFailed { .. }
                | CoreEvent::SessionLog { .. } => continue,
            };
            let done = matches!(state, SessionState::Connected | SessionState::Failed { .. });
            states.push(state);
            if done {
                return;
            }
        }
    })
    .await;
    assert!(waited.is_ok(), "timed out; states so far {states:?}");
    states
}

fn failure_kind(states: &[SessionState]) -> FailureKind {
    match states.last() {
        Some(SessionState::Failed { failure }) => failure.kind.clone(),
        other => panic!("not failed: {other:?} in {states:?}"),
    }
}

/// Nothing happens to a failed session on its own: no reconnect, no question asked again.
async fn stays_failed(core: &Core, session: SessionId, window: &Window, questions: usize) {
    tokio::time::sleep(Duration::from_millis(500)).await;
    let state = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .map(|summary| summary.state);
    assert!(
        matches!(state, Some(SessionState::Failed { .. })),
        "{state:?}"
    );
    assert_eq!(window.shown().len(), questions, "{:?}", window.shown());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_host_key_fails_with_its_file_and_line_and_no_answer_can_accept_it() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers, true);
    let prompts = Prompts::new();
    // A window that says yes to everything, with a secret too, whatever it is asked.
    let window = Window::new(&prompts, |question| match question {
        Question::UnknownHost { .. }
        | Question::AnotherConnection { .. }
        | Question::ToolBeforeConnecting { .. } => Answer::Accept,
        Question::KeyPassphrase { .. }
        | Question::Password { .. }
        | Question::ProxyPassword { .. }
        | Question::Challenge { .. } => Answer::Secret(Secret::new(env::SSH_PASSWORD)),
    });
    let (session, states) = open(&fixture.core, &prompts, "target", &window).await;
    let FailureKind::HostKeyChanged { stored } = failure_kind(&states) else {
        panic!("{states:?}");
    };
    assert_eq!(stored.file, fixture.known_hosts);
    assert_eq!(stored.line, 1);
    // Nothing was asked: a changed key is not a question, so no answer reaches it.
    assert!(window.shown().is_empty(), "{:?}", window.shown());
    // And the old key is where it was: nothing replaced it.
    let text = std::fs::read_to_string(&fixture.known_hosts).expect("known_hosts");
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(
        text.contains(&host_key(&servers.keys, "bastion2")),
        "{text}"
    );
    stays_failed(&fixture.core, session, &window, 0).await;
    close(&fixture.core, session).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_host_is_shown_with_its_fingerprint_and_trusted_only_when_accepted() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers, false);
    let core = &fixture.core;
    let prompts = Prompts::new();

    // Cancelled: the session fails, saying the key was not confirmed, and stores nothing.
    let refusing = Window::new(&prompts, |_| Answer::Cancel);
    let (session, states) = open(core, &prompts, "unknown", &refusing).await;
    assert!(
        matches!(failure_kind(&states), FailureKind::HostKeyRejected { ref hop } if hop.number == 1),
        "{:?}",
        failure_kind(&states)
    );
    let shown = refusing.shown();
    assert_eq!(shown.len(), 1, "{shown:?}");
    let (unknown_host, unknown_port) = &servers.unknown;
    match &shown[0].question {
        Question::UnknownHost {
            hop,
            host,
            port,
            algorithm,
            fingerprint,
            post_quantum,
        } => {
            assert!(!post_quantum, "a classical key is not called post-quantum");
            assert_eq!(*hop, 0);
            assert_eq!(host, unknown_host);
            assert_eq!(port, unknown_port);
            assert_eq!(algorithm, "ssh-ed25519");
            assert!(fingerprint.starts_with("SHA256:"), "{fingerprint}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(shown[0].connection, "unknown");
    stays_failed(core, session, &refusing, 1).await;
    close(core, session).await;
    let text = std::fs::read_to_string(&fixture.known_hosts).expect("known_hosts");
    assert_eq!(text.lines().count(), 1, "nothing stored: {text}");

    // Answered with a secret instead of a yes: it does not fit, so it is a no.
    let confused = Window::new(&prompts, |_| Answer::Secret(Secret::new("yes")));
    let (session, states) = open(core, &prompts, "unknown", &confused).await;
    assert!(
        matches!(failure_kind(&states), FailureKind::HostKeyRejected { ref hop } if hop.number == 1),
        "{:?}",
        failure_kind(&states)
    );
    close(core, session).await;

    // Accepted: it connects, and its key goes to the app's file.
    let accepting = Window::new(&prompts, |_| Answer::Accept);
    let (session, states) = open(core, &prompts, "unknown", &accepting).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    close(core, session).await;
    let text = std::fs::read_to_string(&fixture.known_hosts).expect("known_hosts");
    assert!(
        text.contains(&host_key(&servers.keys, "target-nosftp")),
        "the accepted key is stored: {text}"
    );

    // Known now: nothing is asked again.
    let silent = Window::new(&prompts, |_| Answer::Cancel);
    let (session, states) = open(core, &prompts, "unknown", &silent).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert!(silent.shown().is_empty());
    close(core, session).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_asked_in_the_window_logs_in_and_a_cancelled_one_fails_cleanly() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers, false);
    let core = &fixture.core;
    let prompts = Prompts::new();

    let answering = Window::new(&prompts, |_| Answer::Secret(Secret::new(env::SSH_PASSWORD)));
    let (session, states) = open(core, &prompts, "password", &answering).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    let shown = answering.shown();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(
        shown[0].question,
        Question::Password {
            hop: 0,
            user: env::SSH_USER.into(),
            host: servers.target.0.clone(),
            can_remember: false,
        }
    );
    // No secret in any event, summary or question.
    assert!(!format!("{states:?}{:?}{shown:?}", core.sessions()).contains(env::SSH_PASSWORD));
    close(core, session).await;

    let cancelling = Window::new(&prompts, |_| Answer::Cancel);
    let (session, states) = open(core, &prompts, "password", &cancelling).await;
    assert_eq!(failure_kind(&states), FailureKind::Cancelled);
    stays_failed(core, session, &cancelling, 1).await;
    close(core, session).await;

    // A yes is not a password: it cancels.
    let confused = Window::new(&prompts, |_| Answer::Accept);
    let (session, states) = open(core, &prompts, "password", &confused).await;
    assert_eq!(failure_kind(&states), FailureKind::Cancelled);
    close(core, session).await;
    assert!(prompts.pending(WINDOW).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passphrase_asked_in_the_window_decrypts_the_key_and_a_cancelled_one_fails_cleanly() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers, false);
    let core = &fixture.core;
    let prompts = Prompts::new();

    // Wrong first, then right: the second question says it is a retry.
    let tries = Arc::new(Mutex::new(0));
    let answering = Window::new(&prompts, {
        let tries = tries.clone();
        move |_| {
            let mut tries = tries.lock().unwrap_or_else(PoisonError::into_inner);
            *tries += 1;
            Answer::Secret(Secret::new(if *tries == 1 {
                "not-the-passphrase"
            } else {
                env::KEY_PASSPHRASE
            }))
        }
    });
    let (session, states) = open(core, &prompts, "passphrase", &answering).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    let retries: Vec<bool> = answering
        .shown()
        .iter()
        .map(|prompt| match &prompt.question {
            Question::KeyPassphrase {
                key_file, retry, ..
            } => {
                assert!(key_file.ends_with("id_ed25519_pass"), "{key_file:?}");
                *retry
            }
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(retries, [false, true]);
    close(core, session).await;

    let cancelling = Window::new(&prompts, |_| Answer::Cancel);
    let (session, states) = open(core, &prompts, "passphrase", &cancelling).await;
    assert_eq!(failure_kind(&states), FailureKind::Cancelled);
    stays_failed(core, session, &cancelling, 1).await;
    close(core, session).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_a_session_while_it_asks_withdraws_the_question() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers, false);
    let core = &fixture.core;
    let prompts = Prompts::new();

    /// Shows the question and never answers it, like a person who walked away.
    struct Away {
        shown: tokio::sync::mpsc::UnboundedSender<PromptId>,
        withdrawn: Mutex<Vec<PromptId>>,
    }
    impl Asker for Away {
        fn ask(&self, prompt: &Prompt) -> Result<(), AskerGone> {
            self.shown.send(prompt.id).map_err(|_| AskerGone)
        }
        fn withdraw(&self, id: PromptId) {
            self.withdrawn
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(id);
        }
    }
    let (sender, mut shown) = tokio::sync::mpsc::unbounded_channel();
    let away = Arc::new(Away {
        shown: sender,
        withdrawn: Mutex::new(Vec::new()),
    });
    let session = core
        .open(
            &key("password"),
            SIZE,
            prompts.interaction(WINDOW, "password", away.clone()),
        )
        .await
        .expect("the server resolves");
    let id = tokio::time::timeout(LIMIT, shown.recv())
        .await
        .expect("asked in time")
        .expect("asked");
    assert_eq!(prompts.pending(WINDOW).len(), 1);
    close(core, session).await;
    let waited = tokio::time::timeout(LIMIT, async {
        while away
            .withdrawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "the question was not withdrawn");
    assert_eq!(
        *away
            .withdrawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
        vec![id]
    );
    assert!(prompts.pending(WINDOW).is_empty());
}

/// A key unlocked until the app closes (SSH-134): two sessions with one question, the second
/// connecting with no question at all; after "Lock keys" the next one asks again. No event of
/// the core holds the passphrase.
#[tokio::test(flavor = "multi_thread")]
async fn one_passphrase_opens_two_sessions_until_the_keys_are_locked() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers, false);
    let core = &fixture.core;
    let prompts = Prompts::new();
    let mut all_events = core.subscribe();
    let keeping = Window::new(&prompts, |question| match question {
        Question::KeyPassphrase { can_keep: true, .. } => {
            Answer::SecretUntilClosed(Secret::new(env::KEY_PASSPHRASE))
        }
        other => panic!("only a key's passphrase, offered to keep: {other:?}"),
    });

    let (first, states) = open(core, &prompts, "passphrase", &keeping).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert_eq!(keeping.shown().len(), 1);
    assert_eq!(prompts.unlocked_keys().count(), 1);
    // Each session is gone before the next opens: a server's sessions share its connection
    // (ADR-021), and the next one must log in again to show what the unlocked key does.
    close(core, first).await;

    let (second, states) = open(core, &prompts, "passphrase", &keeping).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert_eq!(keeping.shown().len(), 1, "the second session asked nothing");
    close(core, second).await;

    assert_eq!(prompts.unlocked_keys().lock_all(), 1);
    let (third, states) = open(core, &prompts, "passphrase", &keeping).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert_eq!(keeping.shown().len(), 2, "locked: asked again");
    close(core, third).await;

    // Every event the core emitted, in the form an adapter would serialize it.
    let mut seen = String::new();
    while let Ok(Some(event)) =
        tokio::time::timeout(Duration::from_millis(200), all_events.recv()).await
    {
        seen.push_str(&format!("{event:?}\n"));
    }
    assert!(!seen.is_empty());
    assert!(!seen.contains(env::KEY_PASSPHRASE), "{seen}");
}

/// The setting "lock an unused key after" (SSH-160) drives the time a key unlocked until the app
/// closes may go unused (`unused_key_limit`: one minute is 60 seconds, which the configuration's
/// own test checks). Here the same limit, short: a key used within it opens the next session
/// with no question; once unused for longer, the next session asks for its passphrase again.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_unused_for_longer_than_the_limit_asks_again() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers, false);
    let core = &fixture.core;
    let prompts = Prompts::new();
    let limit = Duration::from_secs(2);
    prompts.unlocked_keys().set_idle_limit(Some(limit));
    let keeping = Window::new(&prompts, |question| match question {
        Question::KeyPassphrase { can_keep: true, .. } => {
            Answer::SecretUntilClosed(Secret::new(env::KEY_PASSPHRASE))
        }
        other => panic!("only a key's passphrase, offered to keep: {other:?}"),
    });

    let (first, states) = open(core, &prompts, "passphrase", &keeping).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert_eq!(keeping.shown().len(), 1);
    close(core, first).await;

    // Within the limit: no question.
    let (second, states) = open(core, &prompts, "passphrase", &keeping).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert_eq!(
        keeping.shown().len(),
        1,
        "used within the limit: nothing asked"
    );
    close(core, second).await;

    // Unused for longer: locked again, and asked.
    tokio::time::sleep(limit + Duration::from_millis(500)).await;
    assert_eq!(prompts.unlocked_keys().count(), 0, "locked after the limit");
    let (third, states) = open(core, &prompts, "passphrase", &keeping).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert_eq!(keeping.shown().len(), 2, "unused for longer: asked again");
    close(core, third).await;
}

/// A keychain in memory: the test's, never the system's.
#[derive(Default)]
struct MemoryKeychain {
    entries: Mutex<std::collections::HashMap<String, String>>,
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(entry)
            .map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(entry.into(), secret.expose().into());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(entry);
        Ok(())
    }
}

/// SSH-163 (SpelaionDB's ADR-090): a key's passphrase remembered in the keychain opens the key
/// with no question after a restart (new prompts, nothing unlocked in memory, the same
/// keychain); the keys page says it is there; "Forget passphrase" deletes the entry, and the
/// next session asks again. No event of the core holds the passphrase.
#[tokio::test(flavor = "multi_thread")]
async fn a_passphrase_remembered_in_the_keychain_opens_the_key_after_a_restart() {
    let Some(servers) = servers() else { return };
    let fixture = fixture(&servers, false);
    let core = &fixture.core;
    let keychain = Arc::new(MemoryKeychain::default());
    let key_file = servers.keys.join("id_ed25519_pass");
    let entry = format!(
        "key:{}",
        std::fs::canonicalize(&key_file)
            .expect("the key file")
            .display()
    );
    let mut all_events = core.subscribe();
    let remembering = |prompts: &Prompts| {
        Window::new(prompts, |question| match question {
            Question::KeyPassphrase {
                can_remember: true, ..
            } => Answer::SecretToRemember(Secret::new(env::KEY_PASSPHRASE)),
            other => panic!("only a key's passphrase, offered to remember: {other:?}"),
        })
    };

    let prompts = Prompts::with_keychain(keychain.clone());
    let window = remembering(&prompts);
    let (first, states) = open(core, &prompts, "passphrase", &window).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert_eq!(window.shown().len(), 1);
    close(core, first).await;
    assert_eq!(
        keychain
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&entry)
            .map(String::as_str),
        Some(env::KEY_PASSPHRASE),
        "written to key:<canonical path> once it unlocked the key"
    );

    // A restart: new prompts, nothing unlocked, the same keychain.
    let restarted = Prompts::with_keychain(keychain.clone());
    let window = remembering(&restarted);
    let (second, states) = open(core, &restarted, "passphrase", &window).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert!(
        window.shown().is_empty(),
        "the keychain opened it: nothing asked"
    );
    close(core, second).await;
    assert!(
        core.keys(&restarted)
            .iter()
            .any(|key| key.path == key_file && key.in_keychain),
        "the keys page says it is in the keychain"
    );

    // "Forget passphrase": the entry is gone, and the next session asks.
    restarted
        .forget_passphrase_in_keychain(&key_file)
        .expect("forgotten");
    assert!(
        keychain
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&entry)
            .is_none(),
        "the entry is gone"
    );
    let after = Prompts::with_keychain(keychain.clone());
    let window = remembering(&after);
    let (third, states) = open(core, &after, "passphrase", &window).await;
    assert_eq!(states.last(), Some(&SessionState::Connected), "{states:?}");
    assert_eq!(window.shown().len(), 1, "forgotten: asked again");
    close(core, third).await;

    let mut seen = String::new();
    while let Ok(Some(event)) =
        tokio::time::timeout(Duration::from_millis(200), all_events.recv()).await
    {
        seen.push_str(&format!("{event:?}\n"));
    }
    assert!(!seen.contains(env::KEY_PASSPHRASE), "{seen}");
}
