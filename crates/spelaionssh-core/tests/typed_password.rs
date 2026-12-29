//! A password typed at a hop's prompt serves the same entry's other connections while one it
//! logged in is up (ADR-025, SSH-186), against testing/docker: the shell on the server's port
//! that allows one session, the files on its other port, the password typed once. Then what
//! must forget it (the last connection closing, "Lock keys") and what must never get it
//! (another entry), and nothing of it in what the core tells. The route actor's own tests
//! (`src/routes.rs`) try an agent, the app's own work, a quick connection, another hop, a
//! refused password and a lost connection. Without testing/docker's variables a test says it
//! was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::files::RemotePath;
use spelaionssh_core::{
    Answer, Asker, AskerGone, Config, ConnectionKey, Core, CoreEvent, KnownHosts, Prompt, Prompts,
    Question, Secret, SessionId, SessionState, Subscription, TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
const WINDOW: &str = "main";

fn split(address: &str) -> (String, u16) {
    let (host, port) = address.rsplit_once(':').expect("host:port");
    (host.to_owned(), port.parse().expect("a port"))
}

/// `ssh-ed25519 AAAA…` of the target's host key: the one-session server has the same.
fn host_key(keys: &Path) -> String {
    let path = keys.join("hostkeys/target/ssh_host_ed25519_key.pub");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

/// A window in memory: it types testing/docker's password at every password prompt, opens a
/// second connection when asked, and records every question.
struct Window {
    prompts: Prompts,
    shown: Mutex<Vec<Question>>,
}

impl Asker for Window {
    fn ask(&self, prompt: &Prompt) -> Result<(), AskerGone> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(prompt.question.clone());
        let answer = match &prompt.question {
            Question::Password { .. } => Answer::Secret(Secret::new(env::SSH_PASSWORD)),
            Question::AnotherConnection { .. } => Answer::Accept,
            _ => Answer::Cancel,
        };
        let _ = self.prompts.answer(WINDOW, prompt.id, answer);
        Ok(())
    }

    fn withdraw(&self, _: spelaionssh_core::PromptId) {}
}

impl Window {
    fn passwords_asked(&self) -> usize {
        self.questions()
            .iter()
            .filter(|question| matches!(question, Question::Password { .. }))
            .count()
    }

    fn questions(&self) -> Vec<Question> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

struct Setup {
    core: Core,
    prompts: Prompts,
    window: Arc<Window>,
    _dir: spelaionssh_testing::Folder,
}

/// A core whose entries `split` (the shell on the one-session port, the files on the other)
/// and `twin` (the same server and user, another entry) log in with a typed password.
fn setup() -> Option<Setup> {
    let target = split(&env::address(env::SSH_TARGET)?);
    let one_session = split(&env::address(env::SSH_ONE_SESSION)?);
    let keys = env::keys()?;
    assert_eq!(one_session.0, target.0, "the same host");
    let dir = spelaionssh_testing::folder();
    let servers = dir.path().join("servers");
    std::fs::create_dir_all(&servers).unwrap();
    let file = |files_port: Option<u16>| {
        let files = files_port
            .map(|port| format!("[files]\nport = {port}\n"))
            .unwrap_or_default();
        format!(
            "schema_version = 1\nhost = \"{}\"\nport = {}\nuser = \"{}\"\nauth = [\"password\"]\n{files}",
            one_session.0,
            one_session.1,
            env::SSH_USER,
        )
    };
    std::fs::write(servers.join("split.toml"), file(Some(target.1))).unwrap();
    std::fs::write(servers.join("twin.toml"), file(None)).unwrap();
    let known = dir.path().join("known_hosts");
    let key = host_key(&keys);
    std::fs::write(
        &known,
        format!(
            "[{}]:{} {key}\n[{}]:{} {key}\n",
            target.0, target.1, one_session.0, one_session.1
        ),
    )
    .unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known,
        },
    );
    let prompts = Prompts::new();
    let window = Arc::new(Window {
        prompts: prompts.clone(),
        shown: Mutex::new(Vec::new()),
    });
    Some(Setup {
        core,
        prompts,
        window,
        _dir: dir,
    })
}

impl Setup {
    fn interaction(&self, id: &str) -> Arc<dyn spelaionssh_core::Interaction> {
        self.prompts.interaction(WINDOW, id, self.window.clone())
    }

    async fn shell(&self, id: &str) -> SessionId {
        let session = self
            .core
            .open(&key(id), SIZE, self.interaction(id))
            .await
            .expect("the server resolves");
        assert_eq!(
            settled(&self.core, session).await,
            SessionState::Connected,
            "asked {:?}",
            self.window.questions()
        );
        session
    }

    async fn files(&self, id: &str) -> spelaionssh_core::files::Files {
        self.core
            .open_files(&key(id), self.interaction(id))
            .await
            .unwrap_or_else(|error| panic!("{error}; asked {:?}", self.window.questions()))
    }

    /// Waits until no typed password is kept.
    async fn forgotten(&self) {
        tokio::time::timeout(LIMIT, async {
            while self.core.typed_passwords().count() > 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("forgotten in time");
    }
}

/// Waits for `session` to connect, or fail.
async fn settled(core: &Core, session: SessionId) -> SessionState {
    let mut events = core.subscribe();
    if let Some(summary) = core.sessions().into_iter().find(|s| s.session == session)
        && matches!(
            summary.state,
            SessionState::Connected | SessionState::Failed { .. }
        )
    {
        return summary.state;
    }
    tokio::time::timeout(LIMIT, async {
        loop {
            match events.recv().await.expect("the core is there") {
                CoreEvent::SessionOpened {
                    session: id, state, ..
                }
                | CoreEvent::SessionChanged { session: id, state }
                    if id == session
                        && matches!(
                            state,
                            SessionState::Connected | SessionState::Failed { .. }
                        ) =>
                {
                    return state;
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
                | CoreEvent::SessionLog { .. } => {}
            }
        }
    })
    .await
    .expect("connected or failed in time")
}

/// Every event told so far, as the page would get it and as a log would print it.
fn told(events: &mut Subscription<CoreEvent>) -> String {
    let mut text = String::new();
    while let Some(event) = events.try_recv() {
        text.push_str(&serde_json::to_string(&event).expect("an event serializes"));
        text.push_str(&format!("{event:?}\n"));
    }
    text
}

/// The item's "done when": the shell asks for the password once, and the files on another
/// port open with nothing more asked. Then closing the last connection forgets it, and the next
/// connection asks again. Nothing of it is in an event, the connection log, or the keys page's
/// count.
#[tokio::test(flavor = "multi_thread")]
async fn the_password_typed_for_the_shell_opens_the_files_on_another_port() {
    let Some(setup) = setup() else { return };
    let mut events = setup.core.subscribe();
    let session = setup.shell("split").await;
    assert_eq!(setup.window.passwords_asked(), 1);

    let files = setup.files("split").await;
    assert_eq!(
        setup.window.questions().len(),
        1,
        "{:?}",
        setup.window.questions()
    );
    assert_eq!(files.connection_number(), 2, "a connection of its own");
    let home = files
        .real_path(&RemotePath::from("."))
        .await
        .expect("the home folder");
    files.list_all(&home).await.expect("listed");

    let by_server = setup.core.typed_passwords().by_server();
    assert_eq!(by_server.len(), 1);
    assert_eq!(
        (by_server[0].connection.clone(), by_server[0].passwords),
        (key("split"), 1)
    );

    // Nothing the core tells or keeps to show holds it.
    let mut shown = told(&mut events);
    for line in setup.core.session_log(session) {
        shown.push_str(&format!("{line}\n"));
        shown.push_str(&serde_json::to_string(&line).unwrap());
    }
    shown.push_str(&format!(
        "{:?} {:?}",
        setup.core.typed_passwords(),
        by_server
    ));
    assert!(
        shown.contains("password"),
        "the log says how it logged in: {shown}"
    );
    assert!(!shown.contains(env::SSH_PASSWORD), "{shown}");

    // The shell closes: the files' connection is still up, so it stays.
    setup.core.close(session);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(setup.core.typed_passwords().count(), 1);
    // The files close, the last connection it logged in: it is forgotten.
    drop(files);
    setup.forgotten().await;
    let again = setup.files("split").await;
    assert_eq!(setup.window.passwords_asked(), 2, "asked again");
    drop(again);
    setup.forgotten().await;
}

/// ADR-021's second connection: asked whether to open it, and not for the password again.
#[tokio::test(flavor = "multi_thread")]
async fn the_second_connection_asks_only_whether_to_open_it() {
    let Some(setup) = setup() else { return };
    let first = setup.shell("split").await;
    let second = setup.shell("split").await;
    let questions = setup.window.questions();
    assert!(
        matches!(
            questions.as_slice(),
            [
                Question::Password { .. },
                Question::AnotherConnection { .. }
            ]
        ),
        "{questions:?}"
    );
    setup.core.close(first);
    setup.core.close(second);
    setup.forgotten().await;
}

/// "Lock keys" forgets it while its connection is up: the files ask again.
#[tokio::test(flavor = "multi_thread")]
async fn lock_keys_forgets_it_while_its_connection_is_up() {
    let Some(setup) = setup() else { return };
    let session = setup.shell("split").await;
    assert_eq!(setup.core.typed_passwords().forget_all(), 1);
    let files = setup.files("split").await;
    assert_eq!(setup.window.passwords_asked(), 2, "asked after Lock keys");
    drop(files);
    setup.core.close(session);
    setup.forgotten().await;
}

/// Another entry that reaches the same server as the same user never gets it.
#[tokio::test(flavor = "multi_thread")]
async fn another_entry_for_the_same_server_and_user_is_asked() {
    let Some(setup) = setup() else { return };
    let split = setup.shell("split").await;
    let twin = setup.shell("twin").await;
    assert_eq!(setup.window.passwords_asked(), 2);
    let names: Vec<String> = setup
        .core
        .typed_passwords()
        .by_server()
        .into_iter()
        .map(|server| server.name)
        .collect();
    assert_eq!(names, ["split", "twin"], "each its own");
    setup.core.close(split);
    setup.core.close(twin);
    setup.forgotten().await;
}
