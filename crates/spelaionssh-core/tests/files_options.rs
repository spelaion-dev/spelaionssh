//! A server's `[files]` (SSH-123, FILE-9) against testing/docker: SCP forced on a server that has
//! SFTP, SFTP forced with no fallback, a port for files that is not the shell's, reached with no
//! second question, and the encoding of names, which changes how a name is shown and typed and
//! never which file it is. Without testing/docker's variables a test says it was skipped, and
//! skipped is not tested.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::files::{FilesError, RemotePath};
use spelaionssh_core::{
    Answer, Asker, AskerGone, Config, ConnectionKey, Core, CoreEvent, KnownHosts, NonInteractive,
    Prompt, Prompts, Question, Secret, SessionId, SessionState, TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
const WINDOW: &str = "main";

fn split(address: &str) -> (String, u16) {
    let (host, port) = address.rsplit_once(':').expect("host:port");
    (host.to_owned(), port.parse().expect("a port"))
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
    text.split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// A server's file: `address` logging in with `identity`, and `extra` after.
fn server(address: &(String, u16), identity: &Path, extra: &str) -> String {
    format!(
        "schema_version = 1\nhost = \"{}\"\nport = {}\nuser = \"{}\"\nauth = [\"key\"]\n\
         identity_file = '{}'\n{extra}",
        address.0,
        address.1,
        env::SSH_USER,
        identity.display()
    )
}

/// A core over `root`, whose `known_hosts` holds `entries` (address, server whose key it has).
fn core(root: &Path, keys: &Path, entries: &[(&(String, u16), &str)]) -> Core {
    let known = root.join("known_hosts");
    let text: String = entries
        .iter()
        .map(|((host, port), server)| format!("[{host}]:{port} {}\n", host_key(keys, server)))
        .collect();
    std::fs::write(&known, text).expect("known_hosts written");
    Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known,
        },
    )
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

/// A window in memory: it records every question and answers a key's passphrase, kept until
/// the app closes; anything else is a failure of the test.
struct Window {
    prompts: Prompts,
    shown: Mutex<Vec<Prompt>>,
}

impl Asker for Window {
    fn ask(&self, prompt: &Prompt) -> Result<(), AskerGone> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(prompt.clone());
        let answer = match &prompt.question {
            Question::KeyPassphrase { can_keep: true, .. } => {
                Answer::SecretUntilClosed(Secret::new(env::KEY_PASSPHRASE))
            }
            // Anything else (another connection, a host key) is not what this test expects:
            // refused, and counted.
            _ => Answer::Cancel,
        };
        let _ = self.prompts.answer(WINDOW, prompt.id, answer);
        Ok(())
    }

    fn withdraw(&self, _: spelaionssh_core::PromptId) {}
}

impl Window {
    fn questions(&self) -> Vec<String> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|prompt| format!("{:?}", prompt.question))
            .collect()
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

struct Setup {
    target: (String, u16),
    nosftp: (String, u16),
    one_session: (String, u16),
    keys: PathBuf,
}

fn setup() -> Option<Setup> {
    Some(Setup {
        target: split(&env::address(env::SSH_TARGET)?),
        nosftp: split(&env::address(env::SSH_NOSFTP)?),
        one_session: split(&env::address(env::SSH_ONE_SESSION)?),
        keys: env::keys()?,
    })
}

/// `protocol = "scp"` on a server that has SFTP goes by commands and SCP; `protocol = "sftp"` on
/// one that has none fails, with no SCP tried; an encoding nobody knows is refused before the
/// server is asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_forced_protocol_is_the_one_used() {
    let Some(setup) = setup() else { return };
    let dir = spelaionssh_testing::folder();
    let identity = setup.keys.join("id_ed25519");
    write(
        dir.path(),
        "servers/scp.toml",
        &server(&setup.target, &identity, "[files]\nprotocol = \"scp\"\n"),
    );
    write(
        dir.path(),
        "servers/sftp.toml",
        &server(&setup.nosftp, &identity, "[files]\nprotocol = \"sftp\"\n"),
    );
    write(
        dir.path(),
        "servers/unknown-encoding.toml",
        &server(
            &setup.target,
            &identity,
            "[files]\nname_encoding = \"klingon\"\n",
        ),
    );
    let core = core(
        dir.path(),
        &setup.keys,
        &[(&setup.target, "target"), (&setup.nosftp, "target-nosftp")],
    );

    let files = core
        .open_files(&key("scp"), Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(files.without_sftp_subsystem(), "SCP, though it has SFTP");
    assert!(!files.missing().is_empty());
    let base = format!("/tmp/spelaion-forced-scp-{}", std::process::id());
    let base_path = RemotePath::from(base.as_str());
    let _ = files.remove_tree(&base_path).await;
    files.make_folder(&base_path).await.expect("mkdir");
    let local = spelaionssh_testing::folder();
    let content: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let source = local.path().join("source.bin");
    std::fs::write(&source, &content).unwrap();
    let remote = base_path.join(b"up.bin");
    assert_eq!(files.upload(&source, &remote).await.expect("up"), 300_000);
    let back = local.path().join("back.bin");
    assert_eq!(files.download(&remote, &back).await.expect("down"), 300_000);
    assert_eq!(std::fs::read(&back).unwrap(), content);
    files.remove_tree(&base_path).await.expect("cleaned");

    match core
        .open_files(&key("sftp"), Arc::new(NonInteractive))
        .await
    {
        Err(FilesError::NoSftp(message)) => {
            assert!(message.contains("files.protocol is sftp"), "{message}")
        }
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("opened by SCP though the file says SFTP"),
    }

    match core
        .open_files(&key("unknown-encoding"), Arc::new(NonInteractive))
        .await
    {
        Err(FilesError::UnknownNameEncoding(label)) => assert_eq!(label, "klingon"),
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("an unknown encoding was taken"),
    }
}

/// The shell on the server's port that allows one session per connection, the files on its
/// other port: the explorer opens on a connection of its own through the same route, with the
/// passphrase typed once for the shell and no question at all. On the shell's connection the
/// server would have refused it, and asked for another connection.
#[tokio::test(flavor = "multi_thread")]
async fn files_on_another_port_ask_nothing_again() {
    let Some(setup) = setup() else { return };
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "servers/split.toml",
        &server(
            &setup.one_session,
            &setup.keys.join("id_ed25519_pass"),
            &format!("[files]\nport = {}\n", setup.target.1),
        ),
    );
    assert_eq!(setup.one_session.0, setup.target.0, "the same host");
    let core = core(
        dir.path(),
        &setup.keys,
        &[(&setup.one_session, "target"), (&setup.target, "target")],
    );
    let prompts = Prompts::new();
    let window = Arc::new(Window {
        prompts: prompts.clone(),
        shown: Mutex::new(Vec::new()),
    });

    let interaction = prompts.interaction(WINDOW, "split", window.clone());
    let session = core
        .open(&key("split"), SIZE, interaction)
        .await
        .expect("the server resolves");
    assert_eq!(settled(&core, session).await, SessionState::Connected);
    assert_eq!(window.questions().len(), 1, "{:?}", window.questions());

    let interaction = prompts.interaction(WINDOW, "split", window.clone());
    let files = core
        .open_files(&key("split"), interaction)
        .await
        .unwrap_or_else(|error| panic!("{error}; asked {:?}", window.questions()));
    assert_eq!(window.questions().len(), 1, "{:?}", window.questions());
    assert!(!files.without_sftp_subsystem());
    assert_eq!(files.connection_number(), 2, "not the session's connection");
    let home = files
        .real_path(&RemotePath::from("."))
        .await
        .expect("the home folder");
    files.list_all(&home).await.expect("listed");
    // A transfer's channel goes on the files' connection too.
    let local = spelaionssh_testing::folder();
    let source = local.path().join("small.txt");
    std::fs::write(&source, b"split").unwrap();
    let remote = home.join(format!("spelaion-split-{}.txt", std::process::id()).as_bytes());
    files.upload(&source, &remote).await.expect("uploaded");
    files.remove_file(&remote).await.expect("removed");
    assert_eq!(window.questions().len(), 1, "{:?}", window.questions());
    core.close(session);
}

/// A name in Latin-1 is shown right with `name_encoding = "iso-8859-1"`, and a name typed in it
/// becomes Latin-1 bytes; without it, the same file is listed (its name not shown right),
/// downloaded and renamed by its bytes.
#[tokio::test(flavor = "multi_thread")]
async fn the_encoding_of_names_shows_them_and_never_changes_which_file_it_is() {
    let Some(setup) = setup() else { return };
    let dir = spelaionssh_testing::folder();
    let identity = setup.keys.join("id_ed25519");
    write(
        dir.path(),
        "servers/latin1.toml",
        &server(
            &setup.target,
            &identity,
            "[files]\nname_encoding = \"iso-8859-1\"\n",
        ),
    );
    write(
        dir.path(),
        "servers/utf8.toml",
        &server(&setup.target, &identity, ""),
    );
    let core = core(dir.path(), &setup.keys, &[(&setup.target, "target")]);
    let latin1 = core
        .open_files(&key("latin1"), Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    let utf8 = core
        .open_files(&key("utf8"), Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));

    let base = RemotePath::from(format!("/tmp/spelaion-latin1-{}", std::process::id()).as_str());
    let _ = utf8.remove_tree(&base).await;
    utf8.make_folder(&base).await.expect("mkdir");
    // "café.txt" as Latin-1 typed in the encoding the file says: é is the byte 0xE9.
    let typed = latin1.name_bytes("café.txt").expect("it has é");
    assert_eq!(typed, b"caf\xe9.txt");
    let local = spelaionssh_testing::folder();
    let source = local.path().join("source.txt");
    std::fs::write(&source, b"latin").unwrap();
    latin1
        .upload(&source, &base.join(&typed))
        .await
        .expect("uploaded under its Latin-1 name");
    // A character Latin-1 has no place for is refused, not sent as something else.
    assert!(matches!(
        latin1.name_bytes("日本.txt"),
        Err(FilesError::NotInNameEncoding { .. })
    ));

    let listed = latin1.list_all(&base).await.expect("listed");
    let shown: Vec<String> = listed.iter().map(|e| latin1.name_text(&e.name)).collect();
    assert_eq!(shown, ["café.txt"], "shown right in Latin-1");

    // Without the encoding: listed, shown with a replacement character, and still the file.
    let listed = utf8.list_all(&base).await.expect("listed");
    let entry = listed.first().expect("the file");
    assert_eq!(entry.name, b"caf\xe9.txt", "the name is the server's bytes");
    assert_eq!(utf8.name_text(&entry.name), "caf\u{fffd}.txt");
    let back = local.path().join("back.txt");
    utf8.download(&base.join(&entry.name), &back)
        .await
        .expect("downloaded by its bytes");
    assert_eq!(std::fs::read(&back).unwrap(), b"latin");
    let renamed = base.join(b"renamed.txt");
    utf8.rename(&base.join(&entry.name), &renamed, false)
        .await
        .expect("renamed by its bytes");
    assert!(utf8.lstat(&base.join(&entry.name)).await.is_err());
    assert_eq!(utf8.stat(&renamed).await.unwrap().size, Some(5));
    utf8.remove_tree(&base).await.expect("cleaned");
}
