//! Secrets in the keychain (SSH-34): what the core reads and remembers, and every way a value
//! could get out (a message, `Debug`, serde, a log line, a keychain that fails or lies),
//! tried. The end-to-end test logs in to testing/docker's target (`SPELAION_TEST_SSH_TARGET`);
//! the system keychain's own test uses this machine's keychain, and says when there is none.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use spelaion_transport::{
    HostInfo, Interaction, KnownHosts, PasswordAnswer, Secret, SecretRequest, connect,
};
use spelaionssh_config::{Config, ConnectionId, ConnectionKey, ResolvedConnection, SecretRef};
use spelaionssh_core::route::{Plan, plan};
use spelaionssh_core::secrets::{
    Keychain, KeychainError, KeychainInteraction, SecretError, SystemKeychain, read_secrets,
    remember,
};
use spelaionssh_testing as env;

/// What no output may ever hold.
const PASSWORD: &str = "correct-horse-battery-staple";

/// How a test keychain behaves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Behaviour {
    Works,
    /// There is no keychain.
    Missing,
    /// Every call fails.
    Fails,
    /// A write answers success and keeps nothing.
    Forgets,
    /// A write answers success and keeps something else.
    Garbles,
}

struct MemoryKeychain {
    behaviour: Behaviour,
    entries: Mutex<HashMap<String, String>>,
}

impl MemoryKeychain {
    fn new(behaviour: Behaviour) -> Arc<Self> {
        Arc::new(Self {
            behaviour,
            entries: Mutex::default(),
        })
    }

    fn holding(entry: &str, value: &str) -> Arc<Self> {
        let keychain = Self::new(Behaviour::Works);
        keychain
            .entries
            .lock()
            .unwrap()
            .insert(entry.into(), value.into());
        keychain
    }

    fn value(&self, entry: &str) -> Option<String> {
        self.entries.lock().unwrap().get(entry).cloned()
    }
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        self.behaviour != Behaviour::Missing
    }

    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        match self.behaviour {
            Behaviour::Fails => Err(KeychainError::Failed {
                entry: entry.into(),
                message: "the keychain is locked".into(),
            }),
            _ => Ok(self.value(entry).map(Secret::new)),
        }
    }

    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        let mut entries = self.entries.lock().unwrap();
        match self.behaviour {
            Behaviour::Works | Behaviour::Missing => {
                entries.insert(entry.into(), secret.expose().into());
            }
            Behaviour::Fails => {
                return Err(KeychainError::Failed {
                    entry: entry.into(),
                    message: "the keychain is locked".into(),
                });
            }
            Behaviour::Forgets => {}
            Behaviour::Garbles => {
                entries.insert(entry.into(), format!("{}!", secret.expose()));
            }
        }
        Ok(())
    }

    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.entries.lock().unwrap().remove(entry);
        Ok(())
    }
}

/// Fails the test if `text` holds the password, whole or in a long piece.
fn holds_no_password(what: &str, text: &str) {
    assert!(!text.contains(PASSWORD), "{what}: {text}");
    assert!(!text.contains(&PASSWORD[..12]), "{what}: {text}");
}

/// A personal server `id` in a temporary personal folder, password in the keychain.
fn personal_server(dir: &Path, id: &str, host: &str, port: u16) -> ResolvedConnection {
    let file = dir.join("servers").join(format!("{id}.toml"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"password\"]\npassword = {{ secret = \"keychain\" }}\n",
            env::SSH_USER
        ),
    )
    .unwrap();
    Config::load(dir, &[])
        .resolve_with(&ConnectionKey::personal(ConnectionId::new(id)), &|_| None)
        .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn the_configuration_names_the_servers_own_entry_and_holds_no_value() {
    let dir = spelaionssh_testing::folder();
    let connection = personal_server(dir.path(), "lab/web", "web.lab", 22);
    let spelaionssh_config::ResolvedEndpoint::Ssh { server } = &connection.endpoint else {
        panic!("not SSH");
    };
    assert_eq!(
        server.password,
        Some(SecretRef::Keychain {
            entry: "ssh~/lab/web/password".into()
        })
    );
}

#[test]
fn a_stored_password_is_read_into_the_route_and_never_shown() {
    let dir = spelaionssh_testing::folder();
    let connection = personal_server(dir.path(), "web", "h", 22);
    let keychain = MemoryKeychain::holding("ssh~/web/password", PASSWORD);
    let read = read_secrets(&connection, dir.path(), keychain.as_ref()).unwrap();
    assert_eq!(
        read.secrets.server.as_ref().map(Secret::expose),
        Some(PASSWORD)
    );
    // Found: nothing to remember.
    assert_eq!(read.remember_in, [None]);
    holds_no_password("the secrets read", &format!("{read:?}"));

    let plan = plan(&connection, read.secrets);
    let Plan::Connection { route } = &plan else {
        panic!("an SSH server is a connection");
    };
    assert_eq!(
        route.hops[0].password.as_ref().map(Secret::expose),
        Some(PASSWORD)
    );
    holds_no_password("the plan", &format!("{plan:?}"));
}

#[test]
fn an_empty_entry_is_asked_and_remembered_there() {
    let dir = spelaionssh_testing::folder();
    let connection = personal_server(dir.path(), "web", "h", 22);
    let read = read_secrets(
        &connection,
        dir.path(),
        MemoryKeychain::new(Behaviour::Works).as_ref(),
    )
    .unwrap();
    assert!(read.secrets.server.is_none());
    assert_eq!(read.remember_in, [Some("ssh~/web/password".to_owned())]);
}

#[test]
fn no_keychain_is_a_clear_error_that_names_the_other_ways() {
    let dir = spelaionssh_testing::folder();
    let connection = personal_server(dir.path(), "web", "h", 22);
    let error = read_secrets(
        &connection,
        dir.path(),
        MemoryKeychain::new(Behaviour::Missing).as_ref(),
    )
    .unwrap_err();
    assert_eq!(
        error,
        SecretError::Keychain {
            whose: spelaionssh_core::secrets::SecretWhose::Hop {
                number: 1,
                host: "h".into()
            },
            source: KeychainError::Unavailable
        }
    );
    let message = error.to_string();
    assert!(
        message.starts_with("hop 1 (h): no system keychain"),
        "{message}"
    );
    for way in ["no system keychain", "a key", "an agent", "prompt"] {
        assert!(message.contains(way), "{way} in {message}");
    }
}

#[test]
fn a_failing_keychain_names_the_entry_and_never_a_value() {
    let dir = spelaionssh_testing::folder();
    let connection = personal_server(dir.path(), "web", "h", 22);
    let error = read_secrets(
        &connection,
        dir.path(),
        MemoryKeychain::new(Behaviour::Fails).as_ref(),
    )
    .unwrap_err();
    let message = error.to_string();
    assert!(message.contains("ssh~/web/password"), "{message}");
    assert!(message.contains("locked"), "{message}");

    let secret = Secret::new(PASSWORD);
    for behaviour in [
        Behaviour::Fails,
        Behaviour::Forgets,
        Behaviour::Garbles,
        Behaviour::Missing,
    ] {
        let keychain = MemoryKeychain::new(behaviour);
        let error = remember(keychain.as_ref(), "ssh~/web/password", &secret).unwrap_err();
        holds_no_password("the error", &format!("{error} {error:?}"));
    }
}

#[test]
fn a_write_that_is_not_kept_is_an_error_read_back() {
    let secret = Secret::new(PASSWORD);
    let works = MemoryKeychain::new(Behaviour::Works);
    remember(works.as_ref(), "e", &secret).unwrap();
    assert_eq!(works.value("e").as_deref(), Some(PASSWORD));

    for behaviour in [Behaviour::Forgets, Behaviour::Garbles] {
        let keychain = MemoryKeychain::new(behaviour);
        assert_eq!(
            remember(keychain.as_ref(), "e", &secret),
            Err(KeychainError::NotKept { entry: "e".into() })
        );
    }
    assert_eq!(
        remember(
            MemoryKeychain::new(Behaviour::Missing).as_ref(),
            "e",
            &secret
        ),
        Err(KeychainError::Unavailable)
    );
}

/// Picks the inherent method when `T` is serializable, and the trait's otherwise.
struct Probe<T>(std::marker::PhantomData<T>);

trait Otherwise {
    fn serializable(&self) -> bool {
        false
    }
}

impl<T> Otherwise for Probe<T> {}

impl<T: serde::Serialize> Probe<T> {
    fn serializable(&self) -> bool {
        true
    }
}

#[test]
fn nothing_that_holds_a_secret_can_be_serialized() {
    assert!(Probe::<String>(std::marker::PhantomData).serializable());
    assert!(!Probe::<Secret>(std::marker::PhantomData).serializable());
    assert!(
        !Probe::<spelaionssh_core::route::RouteSecrets>(std::marker::PhantomData).serializable()
    );
    assert!(
        !Probe::<spelaionssh_core::secrets::ReadSecrets>(std::marker::PhantomData).serializable()
    );
    assert!(!Probe::<Plan>(std::marker::PhantomData).serializable());
}

/// The person: answers a password question with `answer`, asking to remember it, and records
/// the questions.
struct Person {
    answer: &'static str,
    asked: Mutex<Vec<SecretRequest>>,
}

#[async_trait]
impl Interaction for Person {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("the target's key is pinned: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        panic!("asked through ask_secret: {request:?}");
    }

    async fn ask_password(&self, request: &SecretRequest) -> Option<PasswordAnswer> {
        self.asked.lock().unwrap().push(request.clone());
        Some(PasswordAnswer {
            password: Secret::new(self.answer),
            remember: true,
        })
    }
}

#[tokio::test]
async fn the_interaction_offers_to_remember_only_where_the_keychain_is_the_reference() {
    let keychain = MemoryKeychain::new(Behaviour::Works);
    let person: Arc<dyn Interaction> = Arc::new(Person {
        answer: PASSWORD,
        asked: Mutex::default(),
    });
    let interaction = KeychainInteraction::new(
        person.clone(),
        keychain.clone(),
        vec![None, Some("ssh~/web/password".into())],
    );
    assert!(!interaction.password_kept(0));
    assert!(interaction.password_kept(1));
    assert!(!interaction.password_kept(2));
    interaction
        .remember_password(0, &Secret::new("not kept"))
        .await;
    interaction
        .remember_password(1, &Secret::new(PASSWORD))
        .await;
    assert_eq!(
        keychain.value("ssh~/web/password").as_deref(),
        Some(PASSWORD)
    );
    assert_eq!(keychain.entries.lock().unwrap().len(), 1);
    assert!(interaction.failures().is_empty());

    // No keychain: nothing offered. A keychain that does not keep it: the failure is kept for
    // the window, and holds no value.
    // Of a hop that is another server by now, it is not.
    let changed = KeychainInteraction::new(
        person.clone(),
        keychain.clone(),
        vec![None, Some("ssh~/web/password".into())],
    )
    .only_while(|hop| hop != 1);
    changed.remember_password(1, &Secret::new("not kept")).await;
    assert_eq!(
        keychain.value("ssh~/web/password").as_deref(),
        Some(PASSWORD)
    );
    assert!(changed.failures().is_empty());

    let missing = KeychainInteraction::new(
        person.clone(),
        MemoryKeychain::new(Behaviour::Missing),
        vec![Some("e".into())],
    );
    assert!(!missing.password_kept(0));
    let forgetful = KeychainInteraction::new(
        person,
        MemoryKeychain::new(Behaviour::Forgets),
        vec![Some("e".into())],
    );
    forgetful.remember_password(0, &Secret::new(PASSWORD)).await;
    let failures = forgetful.failures();
    assert_eq!(failures, [KeychainError::NotKept { entry: "e".into() }]);
    holds_no_password("the failures", &format!("{failures:?}"));
    assert!(forgetful.failures().is_empty(), "taken once");
}

/// Every log record of the process, from every crate (russh logs through `log`).
fn captured_logs() -> &'static Mutex<Vec<String>> {
    static LOGS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    static INSTALLED: OnceLock<()> = OnceLock::new();
    struct Capture;
    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            if let Some(logs) = LOGS.get() {
                logs.lock().unwrap().push(format!(
                    "{} {}: {}",
                    record.level(),
                    record.target(),
                    record.args()
                ));
            }
        }
        fn flush(&self) {}
    }
    let logs = LOGS.get_or_init(Mutex::default);
    INSTALLED.get_or_init(|| {
        log::set_boxed_logger(Box::new(Capture)).expect("the only logger");
        log::set_max_level(log::LevelFilter::Trace);
    });
    logs
}

/// The target of testing/docker, its key pinned: `(host, port, known_hosts)`, or `None` (said
/// loudly).
fn target(dir: &Path) -> Option<(String, u16, KnownHosts)> {
    let addr = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    let port: u16 = port.parse().expect("port");
    let key = std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub"))
        .expect("the target's host key");
    let typed: Vec<&str> = key.split_whitespace().take(2).collect();
    let known: PathBuf = dir.join("known_hosts");
    std::fs::write(&known, format!("[{host}]:{port} {}\n", typed.join(" "))).unwrap();
    Some((
        host.to_owned(),
        port,
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: dir.join("app_known_hosts"),
        },
    ))
}

/// Config → core → transport against a real server: the password asked once, remembered in
/// the keychain only once accepted, read from it the next time without asking; a wrong one
/// not remembered; and no log line nor error message, at any level, holds either.
#[tokio::test]
async fn end_to_end_a_password_is_asked_once_remembered_and_never_logged() {
    let logs = captured_logs();
    let dir = spelaionssh_testing::folder();
    let Some((host, port, known)) = target(dir.path()) else {
        return;
    };
    let connection = personal_server(dir.path(), "web", &host, port);
    let keychain = MemoryKeychain::new(Behaviour::Works);
    let limit = Duration::from_secs(20);

    // The wrong password first: refused, and not remembered.
    let wrong = Arc::new(Person {
        answer: PASSWORD,
        asked: Mutex::default(),
    });
    let read = read_secrets(&connection, dir.path(), keychain.as_ref()).unwrap();
    let interaction = Arc::new(KeychainInteraction::new(
        wrong.clone(),
        keychain.clone(),
        read.remember_in,
    ));
    let Plan::Connection { route } = plan(&connection, read.secrets) else {
        panic!("an SSH server is a connection");
    };
    let error = tokio::time::timeout(limit, connect(&route, &known, interaction, |_| {}))
        .await
        .expect("in time")
        .expect_err("a wrong password is refused");
    holds_no_password("the error", &format!("{error} {error:?}"));
    drop(route);
    assert_eq!(keychain.value("ssh~/web/password"), None);
    assert!(matches!(
        wrong.asked.lock().unwrap().as_slice(),
        [SecretRequest::Password {
            can_remember: true,
            ..
        }]
    ));

    // The right one: asked, accepted, remembered.
    let right = Arc::new(Person {
        answer: env::SSH_PASSWORD,
        asked: Mutex::default(),
    });
    let read = read_secrets(&connection, dir.path(), keychain.as_ref()).unwrap();
    let interaction = Arc::new(KeychainInteraction::new(
        right.clone(),
        keychain.clone(),
        read.remember_in,
    ));
    let Plan::Connection { route } = plan(&connection, read.secrets) else {
        panic!("an SSH server is a connection");
    };
    let opened = tokio::time::timeout(limit, connect(&route, &known, interaction.clone(), |_| {}))
        .await
        .expect("in time")
        .expect("the right password logs in");
    // The route is up: its secrets go.
    drop(route);
    opened.close().await;
    assert!(interaction.failures().is_empty());
    assert_eq!(
        keychain.value("ssh~/web/password").as_deref(),
        Some(env::SSH_PASSWORD)
    );
    assert_eq!(right.asked.lock().unwrap().len(), 1);

    // The next time it is read from the keychain: nobody is asked.
    let nobody = Arc::new(Person {
        answer: "never",
        asked: Mutex::default(),
    });
    let read = read_secrets(&connection, dir.path(), keychain.as_ref()).unwrap();
    assert_eq!(read.remember_in, [None]);
    let interaction = Arc::new(KeychainInteraction::new(
        nobody.clone(),
        keychain.clone(),
        read.remember_in,
    ));
    let Plan::Connection { route } = plan(&connection, read.secrets) else {
        panic!("an SSH server is a connection");
    };
    tokio::time::timeout(limit, connect(&route, &known, interaction, |_| {}))
        .await
        .expect("in time")
        .expect("the remembered password logs in")
        .close()
        .await;
    assert!(nobody.asked.lock().unwrap().is_empty());

    let logs = logs.lock().unwrap();
    assert!(!logs.is_empty(), "the login was logged at all");
    for line in logs.iter() {
        holds_no_password("a log line", line);
        assert!(!line.contains(env::SSH_PASSWORD), "a log line: {line}");
    }
}

/// This machine's keychain: written, read back, deleted. Without one (a Linux with no Secret
/// Service, as CI's) it says so and is skipped, which is not tested.
#[test]
fn the_system_keychain_keeps_reads_and_forgets_an_entry() {
    let keychain = SystemKeychain;
    if !keychain.available() {
        eprintln!(
            "SKIPPED: the_system_keychain_keeps_reads_and_forgets_an_entry: no system keychain \
             here. Skipped is not tested."
        );
        return;
    }
    let entry = format!(
        "ssh~/spelaionssh-test-{}-{}/password",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    assert_eq!(keychain.get(&entry), Ok(None));
    remember(&keychain, &entry, &Secret::new(PASSWORD)).unwrap();
    assert_eq!(
        keychain.get(&entry).unwrap().as_ref().map(Secret::expose),
        Some(PASSWORD)
    );
    // Written again with another value: the new one.
    remember(&keychain, &entry, &Secret::new("another")).unwrap();
    assert_eq!(
        keychain.get(&entry).unwrap().as_ref().map(Secret::expose),
        Some("another")
    );
    keychain.delete(&entry).unwrap();
    assert_eq!(keychain.get(&entry), Ok(None));
    // Deleting what is not there is not an error.
    keychain.delete(&entry).unwrap();
}

/// Waits for `session` to be connected, or fails; returns every event seen on the way.
async fn until_connected(
    events: &mut spelaionssh_core::Subscription<spelaionssh_core::CoreEvent>,
    session: spelaionssh_core::SessionId,
) -> Vec<spelaionssh_core::CoreEvent> {
    use spelaionssh_core::{CoreEvent, SessionState};
    let mut seen = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(20), events.recv())
            .await
            .expect("in time")
            .expect("the core is there");
        seen.push(event.clone());
        if let CoreEvent::SessionChanged { session: id, state } = &event
            && *id == session
        {
            match state {
                SessionState::Connected => return seen,
                SessionState::Failed { failure } => panic!("failed: {}", failure.message),
                _ => {}
            }
        }
    }
}

/// Through the core's sessions: the password asked, remembered in the keychain once accepted;
/// and a keychain that does not keep it is told to the window as an event, the session going on.
#[tokio::test]
async fn a_session_remembers_an_accepted_password_or_says_it_did_not() {
    use spelaionssh_core::{Core, CoreEvent, TerminalSize};
    let dir = spelaionssh_testing::folder();
    let Some((host, port, known)) = target(dir.path()) else {
        return;
    };
    personal_server(dir.path(), "web", &host, port);
    let size = TerminalSize { cols: 80, rows: 24 };
    let key = ConnectionKey::personal(ConnectionId::new("web"));

    for (behaviour, kept) in [(Behaviour::Works, true), (Behaviour::Forgets, false)] {
        let keychain = MemoryKeychain::new(behaviour);
        let core = Core::with_keychain(
            Config::load(dir.path(), &[]),
            known.clone(),
            keychain.clone(),
        );
        let mut events = core.subscribe();
        let person = Arc::new(Person {
            answer: env::SSH_PASSWORD,
            asked: Mutex::default(),
        });
        let session = core.open(&key, size, person.clone()).await.unwrap();
        let seen = until_connected(&mut events, session).await;
        assert_eq!(person.asked.lock().unwrap().len(), 1);
        let not_saved: Vec<&String> = seen
            .iter()
            .filter_map(|event| match event {
                CoreEvent::SecretNotSaved {
                    session: id,
                    message,
                } if *id == session => Some(message),
                _ => None,
            })
            .collect();
        if kept {
            assert!(not_saved.is_empty(), "{not_saved:?}");
            assert_eq!(
                keychain.value("ssh~/web/password").as_deref(),
                Some(env::SSH_PASSWORD)
            );
        } else {
            assert_eq!(not_saved.len(), 1, "{seen:?}");
            assert!(
                not_saved[0].contains("nothing was saved"),
                "{}",
                not_saved[0]
            );
            assert!(!not_saved[0].contains(env::SSH_PASSWORD));
        }
        core.close(session);
    }
}

/// Answers the password once the server's file says another user.
struct Slow {
    dir: PathBuf,
}

#[async_trait]
impl Interaction for Slow {
    async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
        false
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        self.ask_password(request)
            .await
            .map(|answer| answer.password)
    }

    async fn ask_password(&self, _request: &SecretRequest) -> Option<PasswordAnswer> {
        let file = self.dir.join("servers/web.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        let other = text.replace(env::SSH_USER, "another");
        assert_ne!(other, text);
        std::fs::write(&file, other).unwrap();
        Some(PasswordAnswer {
            password: Secret::new(env::SSH_PASSWORD),
            remember: true,
        })
    }
}

/// A password typed for a server whose entry is another's by the time it is accepted is not
/// saved there: the session goes on.
#[tokio::test]
async fn a_password_typed_while_its_server_became_another_is_not_remembered() {
    use spelaionssh_core::{Core, TerminalSize};
    let dir = spelaionssh_testing::folder();
    let Some((host, port, known)) = target(dir.path()) else {
        return;
    };
    personal_server(dir.path(), "web", &host, port);
    let keychain = MemoryKeychain::new(Behaviour::Works);
    let core = Core::with_keychain(Config::load(dir.path(), &[]), known, keychain.clone());
    let mut events = core.subscribe();
    let person = Arc::new(Slow {
        dir: dir.path().to_path_buf(),
    });
    let key = ConnectionKey::personal(ConnectionId::new("web"));
    let size = TerminalSize { cols: 80, rows: 24 };
    let session = core.open(&key, size, person).await.unwrap();
    until_connected(&mut events, session).await;
    assert_eq!(keychain.value("ssh~/web/password"), None);
    core.close(session);
}

/// Says yes to everything it is asked and keeps passphrases: what a wrapper must hand on.
struct Agreeable {
    remembered: Mutex<Vec<String>>,
}

#[async_trait]
impl Interaction for Agreeable {
    async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
        true
    }

    async fn ask_secret(&self, _request: &SecretRequest) -> Option<Secret> {
        Some(Secret::new("asked"))
    }

    fn passphrases_kept(&self) -> bool {
        true
    }

    async fn remembered_passphrase(&self, _key: &Path) -> Option<Secret> {
        Some(Secret::new("remembered"))
    }

    async fn remember_passphrase(&self, key: &Path, _passphrase: &Secret) {
        self.remembered
            .lock()
            .unwrap()
            .push(format!("remember {}", key.display()));
    }

    async fn forget_passphrase(&self, key: &Path) {
        self.remembered
            .lock()
            .unwrap()
            .push(format!("forget {}", key.display()));
    }

    async fn confirm_another_connection(
        &self,
        _request: &spelaion_transport::AnotherConnection,
    ) -> bool {
        true
    }
}

/// The wrapper hands every question it does not answer itself to the session's interaction:
/// a default answer here would silently say no in the person's place.
#[tokio::test]
async fn the_keychain_wrapper_hands_on_every_other_question() {
    let inner = Arc::new(Agreeable {
        remembered: Mutex::default(),
    });
    let wrapper = KeychainInteraction::new(
        inner.clone(),
        MemoryKeychain::new(Behaviour::Works),
        Vec::new(),
    );
    let host = HostInfo {
        hop: 0,
        host: "h".into(),
        port: 22,
        algorithm: "ssh-ed25519".into(),
        fingerprint: "SHA256:x".into(),
        post_quantum: false,
    };
    assert!(wrapper.confirm_unknown_host(&host).await);
    let request = SecretRequest::Password {
        hop: 0,
        user: "u".into(),
        host: "h".into(),
        can_remember: false,
    };
    assert_eq!(
        wrapper
            .ask_secret(&request)
            .await
            .as_ref()
            .map(Secret::expose),
        Some("asked")
    );
    assert_eq!(
        wrapper
            .ask_password(&request)
            .await
            .map(|answer| answer.password.expose().to_owned())
            .as_deref(),
        Some("asked")
    );
    assert!(wrapper.passphrases_kept());
    let key = Path::new("id_ed25519");
    assert_eq!(
        wrapper
            .remembered_passphrase(key)
            .await
            .as_ref()
            .map(Secret::expose),
        Some("remembered")
    );
    wrapper.remember_passphrase(key, &Secret::new("p")).await;
    wrapper.forget_passphrase(key).await;
    assert_eq!(inner.remembered.lock().unwrap().len(), 2);
    assert!(
        wrapper
            .confirm_another_connection(&spelaion_transport::AnotherConnection {
                host: "h".into(),
                port: 22,
                user: "u".into(),
                limit: 10,
            })
            .await
    );
}
