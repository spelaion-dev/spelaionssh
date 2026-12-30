//! Secret references (SSH-83), from a server's or a profile's file to the value read: every
//! kind, a named secret shared by servers, SpelaionDB's entry names, programs that fail, and
//! the names no file may use.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use spelaion_transport::Secret;
use spelaionssh_config::{Config, ConnectionId, ConnectionKey, ResolveError, ResolvedConnection};
use spelaionssh_core::secrets::{
    Keychain, KeychainError, ProgramFailure, Programs, SecretError, SystemPrograms,
    read_secrets_with,
};

/// A keychain in memory.
#[derive(Default)]
struct MemoryKeychain(Mutex<HashMap<String, String>>);

impl MemoryKeychain {
    fn with(entries: &[(&str, &str)]) -> Self {
        let keychain = Self::default();
        for (entry, value) in entries {
            keychain
                .0
                .lock()
                .unwrap()
                .insert((*entry).into(), (*value).into());
        }
        keychain
    }
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(self.0.lock().unwrap().get(entry).cloned().map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        self.0
            .lock()
            .unwrap()
            .insert(entry.into(), secret.expose().into());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.0.lock().unwrap().remove(entry);
        Ok(())
    }
}

/// Programs that answer from a table, and record what they were asked to run.
#[derive(Default)]
struct FakePrograms {
    ran: Mutex<Vec<String>>,
}

impl Programs for FakePrograms {
    fn run(&self, program: &str, args: &[&str]) -> Result<Secret, ProgramFailure> {
        self.ran
            .lock()
            .unwrap()
            .push(format!("{program} {}", args.join(" ")));
        Ok(Secret::new("from-1password"))
    }
    fn run_shell(&self, command: &str) -> Result<Secret, ProgramFailure> {
        self.ran.lock().unwrap().push(format!("shell {command}"));
        Ok(Secret::new("from-command"))
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn server(root: &Path, id: &str, reference: &str) {
    write(
        root,
        &format!("servers/{id}.toml"),
        &format!(
            "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nauth = [\"password\"]\npassword = {{ secret = \"{reference}\" }}\n"
        ),
    );
}

fn resolve(config: &Config, id: &str) -> Result<ResolvedConnection, ResolveError> {
    config.resolve_with(&ConnectionKey::personal(ConnectionId::new(id)), &|_| None)
}

fn environment(name: &str) -> Option<String> {
    (name == "WEB_PASSWORD").then(|| "from-env".into())
}

/// The server's password, read.
fn read(
    connection: &ResolvedConnection,
    keychain: &dyn Keychain,
    programs: &dyn Programs,
) -> Result<Option<String>, SecretError> {
    read_secrets_with(connection, Path::new(""), keychain, &environment, programs)
        .map(|read| read.secrets.server.map(|secret| secret.expose().to_owned()))
}

#[test]
fn every_kind_of_reference_is_read() {
    let dir = spelaionssh_testing::folder();
    for (id, reference) in [
        ("own", "keychain"),
        ("named", "keychain:directory"),
        ("prompt", "prompt"),
        ("env", "env:WEB_PASSWORD"),
        ("op", "op://Infra/web/password"),
        ("cmd", "cmd: pass show web"),
    ] {
        server(dir.path(), id, reference);
    }
    let config = Config::load(dir.path(), &[]);
    let keychain = MemoryKeychain::with(&[
        ("ssh~/own/password", "from-own-entry"),
        ("directory", "from-named-entry"),
    ]);
    let programs = FakePrograms::default();
    for (id, expected) in [
        ("own", Some("from-own-entry")),
        ("named", Some("from-named-entry")),
        // Asked every time through the session's interaction: nothing is read.
        ("prompt", None),
        ("env", Some("from-env")),
        ("op", Some("from-1password")),
        ("cmd", Some("from-command")),
    ] {
        let connection = resolve(&config, id).unwrap_or_else(|error| panic!("{id}: {error}"));
        assert_eq!(
            read(&connection, &keychain, &programs).unwrap().as_deref(),
            expected,
            "{id}"
        );
    }
    assert_eq!(
        *programs.ran.lock().unwrap(),
        ["op read op://Infra/web/password", "shell pass show web"]
    );
    // A prompt is never remembered.
    let prompt = resolve(&config, "prompt").unwrap();
    let read = read_secrets_with(&prompt, dir.path(), &keychain, &environment, &programs).unwrap();
    assert_eq!(read.remember_in, [None]);
}

#[test]
fn one_named_secret_serves_every_server_that_names_it_and_changes_once() {
    let dir = spelaionssh_testing::folder();
    server(dir.path(), "web-1", "keychain:directory");
    server(dir.path(), "web-2", "keychain:directory");
    let config = Config::load(dir.path(), &[]);
    let keychain = MemoryKeychain::default();
    let programs = FakePrograms::default();
    let web_1 = resolve(&config, "web-1").unwrap();
    let web_2 = resolve(&config, "web-2").unwrap();
    // Empty: both would ask, and remember into the one entry.
    for connection in [&web_1, &web_2] {
        let read =
            read_secrets_with(connection, dir.path(), &keychain, &environment, &programs).unwrap();
        assert_eq!(read.remember_in, [Some("directory".to_owned())]);
    }
    keychain.set("directory", &Secret::new("first")).unwrap();
    for connection in [&web_1, &web_2] {
        assert_eq!(
            read(connection, &keychain, &programs).unwrap().as_deref(),
            Some("first")
        );
    }
    // Changed in one place.
    keychain.set("directory", &Secret::new("second")).unwrap();
    for connection in [&web_1, &web_2] {
        assert_eq!(
            read(connection, &keychain, &programs).unwrap().as_deref(),
            Some("second")
        );
    }
}

#[test]
fn entries_written_by_spelaiondbs_naming_are_read_here() {
    let dir = spelaionssh_testing::folder();
    // A personal named entry, and a personal profile's hop and proxy: SpelaionDB's names
    // (`accounts.rs`: `tunnel_account`, `proxy_account`), so typed once for both products.
    server(dir.path(), "named", "keychain:orders");
    write(
        dir.path(),
        "tunnels/bastion-eu.toml",
        "schema_version = 1\n[proxy]\ntype = \"socks5\"\nhost = \"p\"\nport = 1080\nuser = \"ops\"\npassword = { secret = \"keychain\" }\n[[hops]]\nhost = \"b1\"\nuser = \"u\"\nauth = [\"password\"]\npassword = { secret = \"keychain\" }\n[[hops]]\nhost = \"b2\"\nuser = \"u\"\nauth = [\"password\"]\npassword = { secret = \"keychain\" }\n",
    );
    write(
        dir.path(),
        "servers/through.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\ntunnel = \"bastion-eu\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let keychain = MemoryKeychain::with(&[
        ("orders", "orders-password"),
        ("~/tunnel/bastion-eu/proxy/password", "proxy-password"),
        ("~/tunnel/bastion-eu/1/password", "first-hop-password"),
        ("~/tunnel/bastion-eu/2/password", "second-hop-password"),
    ]);
    let programs = FakePrograms::default();
    assert_eq!(
        read(&resolve(&config, "named").unwrap(), &keychain, &programs)
            .unwrap()
            .as_deref(),
        Some("orders-password")
    );
    let read = read_secrets_with(
        &resolve(&config, "through").unwrap(),
        dir.path(),
        &keychain,
        &environment,
        &programs,
    )
    .unwrap();
    assert_eq!(
        read.secrets.proxy.as_ref().map(Secret::expose),
        Some("proxy-password")
    );
    let hops: Vec<Option<&str>> = read
        .secrets
        .hops
        .iter()
        .map(|h| h.as_ref().map(Secret::expose))
        .collect();
    assert_eq!(
        hops,
        [Some("first-hop-password"), Some("second-hop-password")]
    );
}

#[test]
fn a_file_cannot_name_an_entry_that_is_not_its_own() {
    let dir = spelaionssh_testing::folder();
    for (id, name) in [
        ("other-personal", "~/orders/password"),
        ("other-repo", "repo:/work/another/db/password"),
        ("a-key", "key:/home/ana/.ssh/id_ed25519"),
        ("other-server", "ssh~/web/password"),
        ("other-team-server", "ssh-repo:/work/another/web/password"),
    ] {
        server(dir.path(), id, &format!("keychain:{name}"));
        let config = Config::load(dir.path(), &[]);
        match resolve(&config, id) {
            Err(ResolveError::Invalid { problem, .. }) => {
                let message = problem.to_string();
                assert!(message.contains("other entries' names"), "{id}: {message}");
            }
            other => panic!("{id}: {other:?}"),
        }
    }
}

#[cfg(windows)]
const FAILING: &str = "echo hunter2-printed && echo not logged in 1>&2 && exit 3";
#[cfg(not(windows))]
const FAILING: &str = "echo hunter2-printed; echo not logged in >&2; exit 3";

#[test]
fn a_command_that_fails_says_so_and_never_shows_what_it_printed() {
    let dir = spelaionssh_testing::folder();
    server(dir.path(), "failing", &format!("cmd:{FAILING}"));
    server(dir.path(), "silent", "cmd:exit 0");
    let config = Config::load(dir.path(), &[]);
    let keychain = MemoryKeychain::default();

    let error = read(
        &resolve(&config, "failing").unwrap(),
        &keychain,
        &SystemPrograms::default(),
    )
    .unwrap_err();
    let message = error.to_string();
    assert!(
        message.starts_with("hop 1 (h): the password's command failed"),
        "{message}"
    );
    assert!(message.contains("exited with"), "{message}");
    // Its error output is the person's only: not in the message every other place uses, nor
    // in `{:?}`, since a script may write a secret there (`set -x`).
    assert!(!message.contains("not logged in"), "{message}");
    assert!(!format!("{error:?}").contains("not logged in"), "{error:?}");
    let for_person = error.for_person();
    assert!(for_person.starts_with(&message), "{for_person}");
    assert!(for_person.ends_with(": not logged in"), "{for_person}");
    // Neither what it printed (the password, if it had worked) nor the command itself, which
    // a password may have been typed into.
    for said in [&*message, &*for_person, &format!("{error:?}")] {
        assert!(!said.contains("hunter2"), "{said}");
    }

    let error = read(
        &resolve(&config, "silent").unwrap(),
        &keychain,
        &SystemPrograms::default(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("printed no password"), "{error}");

    // A program that is not there.
    struct Missing;
    impl Programs for Missing {
        fn run(&self, program: &str, _args: &[&str]) -> Result<Secret, ProgramFailure> {
            SystemPrograms::default().run(&format!("{program}-that-does-not-exist-here"), &[])
        }
        fn run_shell(&self, command: &str) -> Result<Secret, ProgramFailure> {
            SystemPrograms::default().run_shell(command)
        }
    }
    server(dir.path(), "op", "op://Infra/web/password");
    let config = Config::load(dir.path(), &[]);
    let error = read(&resolve(&config, "op").unwrap(), &keychain, &Missing).unwrap_err();
    assert!(error.to_string().contains("could not be run"), "{error}");
    assert!(!error.to_string().contains("op://Infra"), "{error}");
}

#[test]
fn a_command_that_works_gives_what_it_printed_without_the_line_end() {
    let dir = spelaionssh_testing::folder();
    server(dir.path(), "works", "cmd:echo s3cret");
    let config = Config::load(dir.path(), &[]);
    let value = read(
        &resolve(&config, "works").unwrap(),
        &MemoryKeychain::default(),
        &SystemPrograms::default(),
    )
    .unwrap();
    assert_eq!(value.as_deref(), Some("s3cret"));
}

/// One that never ends (it waits for an answer nobody can see) is stopped, and the message says
/// so: the connection used to wait for ever.
#[test]
fn a_command_that_never_ends_is_stopped_and_says_so() {
    let dir = spelaionssh_testing::folder();
    let hangs = if cfg!(windows) {
        "echo hunter2 && ping -n 60 127.0.0.1 >nul"
    } else {
        "echo hunter2; sleep 60; true"
    };
    server(dir.path(), "hangs", &format!("cmd:{hangs}"));
    let config = Config::load(dir.path(), &[]);
    let limit = Duration::from_secs(2);
    let started = Instant::now();
    let error = read(
        &resolve(&config, "hangs").unwrap(),
        &MemoryKeychain::default(),
        &SystemPrograms { limit },
    )
    .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(30));
    let shell = if cfg!(windows) { "cmd" } else { "sh" };
    assert_eq!(
        *error.for_person(),
        *format!(
            "hop 1 (h): the password's command failed: {shell} did not finish within 2 seconds \
             and was stopped"
        )
    );
    assert!(!format!("{error:?}").contains("hunter2"), "{error:?}");
    // What the app gives every one.
    assert_eq!(SystemPrograms::default().limit, Duration::from_secs(30));
}

/// A password program that fails while an agent's command is being opened: what it wrote to its
/// error output is neither in the agent's refusal nor in the audit (SSH-222). The program fails
/// before anything is reached, so no server is needed.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_never_gets_what_a_failing_password_program_wrote() {
    use spelaionssh_config::AGENTS_FILE;
    use spelaionssh_core::agents::{AgentError, CommandLimits};
    use spelaionssh_core::{Core, KnownHosts};
    use spelaionssh_store::{AuditOutcome, FILE_NAME, Store};

    #[cfg(windows)]
    const LEAKY: &str = "echo token-7f3a-from-set-x 1>&2 && exit 4";
    #[cfg(not(windows))]
    const LEAKY: &str = "echo token-7f3a-from-set-x >&2; exit 4";

    let dir = spelaionssh_testing::folder();
    server(dir.path(), "leaky", &format!("cmd:{LEAKY}"));
    write(
        dir.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"leaky\"\nrun_commands = true\n",
    );
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("known_hosts"),
        },
    );
    let store = Store::open(dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();

    let refused = core
        .agent_run_command(
            &store,
            "test-agent",
            ConnectionKey::personal(ConnectionId::new("leaky")),
            "id",
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await;
    let Err(AgentError::Failed { message }) = &refused else {
        panic!("{refused:?}");
    };
    assert!(message.contains("exited with"), "{message}");
    assert!(!message.contains("token-7f3a"), "{message}");
    assert!(
        !format!("{refused:?}").contains("token-7f3a"),
        "{refused:?}"
    );

    let audit = store.audit(1).await.unwrap();
    let entry = &audit[0].entry;
    assert_eq!(entry.outcome, AuditOutcome::Failed);
    assert!(!format!("{entry:?}").contains("token-7f3a"), "{entry:?}");
}
