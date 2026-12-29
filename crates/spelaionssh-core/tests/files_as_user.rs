//! Browsing files as another user (SSH-59, FILE-8): the server's SFTP program through `sudo`,
//! against testing/docker's target, where `spelaion` may start it as root with no password and
//! `spelaion-sudo` only with its password. Without testing/docker's variables each test says it
//! was skipped, and skipped is not tested. The tests try to get around it too: a name that is
//! not an account, a wrong password.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::files::{FilesError, RemotePath};
use spelaionssh_core::{
    Config, Core, HostInfo, Interaction, KnownHosts, NonInteractive, Secret, SecretRequest,
};
use spelaionssh_testing as env;

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A core with the target as `user`, logging in with the test's key.
fn core(user: &str) -> Option<(Core, ConnectionKey, spelaionssh_testing::Folder)> {
    let target = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    let (host, port) = target.rsplit_once(':').unwrap();
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "servers/target.toml",
        &format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n",
            keys.join("id_ed25519").display()
        ),
    );
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(keys.join("known_hosts")),
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    Some((
        core,
        ConnectionKey::personal(ConnectionId::new("target")),
        dir,
    ))
}

/// Answers the login user's password for `sudo` with `answer`, counting the questions.
struct SudoPassword {
    login: &'static str,
    answer: &'static str,
    asked: AtomicUsize,
}

#[async_trait]
impl Interaction for SudoPassword {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("every key is pinned: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        match request {
            SecretRequest::Password { user, .. } => {
                assert_eq!(user, self.login, "the login user's own password");
                self.asked.fetch_add(1, Ordering::SeqCst);
                Some(Secret::new(self.answer))
            }
            other => panic!("only sudo's password: {other:?}"),
        }
    }
}

async fn read_secret(files: &spelaionssh_core::files::Files) -> Result<Vec<u8>, FilesError> {
    let local = spelaionssh_testing::folder();
    let saved = local.path().join("secret.txt");
    files
        .download(&RemotePath::from("/root/secret.txt"), &saved)
        .await?;
    Ok(std::fs::read(saved).unwrap())
}

/// Through `sudo -n`, root's own file is read; as the login user it is not.
#[tokio::test(flavor = "multi_thread")]
async fn root_s_file_is_read_through_sudo_and_not_as_the_login_user() {
    let Some((core, key, _dir)) = core(env::SSH_USER) else {
        return;
    };
    let own = core
        .open_files(&key, Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(
        read_secret(&own).await.is_err(),
        "the login user cannot read it"
    );

    let as_root = core
        .open_files_as(&key, "root", Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    let listed = as_root
        .list_all(&RemotePath::from("/root"))
        .await
        .expect("listed as root");
    assert!(listed.iter().any(|entry| entry.name == b"secret.txt"));
    // The explorer's channel lists, a transfer's channel downloads: both through sudo.
    assert_eq!(
        read_secret(&as_root).await.expect("read as root"),
        b"secret\n"
    );
}

/// Where `sudo` wants a password, the login user's own is asked once and serves the explorer
/// and the transfers; a wrong one opens nothing.
#[tokio::test(flavor = "multi_thread")]
async fn sudo_s_password_is_asked_once_and_a_wrong_one_opens_nothing() {
    let Some((core, key, _dir)) = core("spelaion-sudo") else {
        return;
    };
    let right = Arc::new(SudoPassword {
        login: "spelaion-sudo",
        answer: env::SSH_PASSWORD,
        asked: AtomicUsize::new(0),
    });
    let as_root = core
        .open_files_as(&key, "root", right.clone())
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        read_secret(&as_root).await.expect("read as root"),
        b"secret\n"
    );
    assert_eq!(
        right.asked.load(Ordering::SeqCst),
        1,
        "asked once for both channels"
    );

    let wrong = Arc::new(SudoPassword {
        login: "spelaion-sudo",
        answer: "not-the-password",
        asked: AtomicUsize::new(0),
    });
    let error = match core.open_files_as(&key, "root", wrong).await {
        Ok(_) => panic!("a wrong password opened the files"),
        Err(error) => error,
    };
    assert!(!error.to_string().contains("not-the-password"), "{error}");

    // Nothing asks for a password the person cannot give: refused, not asked.
    assert!(
        core.open_files_as(&key, "root", Arc::new(NonInteractive))
            .await
            .is_err()
    );
}

/// Runs `command` as `spelaion-cached` on the target, through an agent's call (the only way the
/// core runs a command of the test's choosing), and checks it ended well.
async fn as_cached_login(core: &Core, store: &spelaionssh_store::Store, command: &str) {
    use spelaionssh_core::agents::{CommandExit, CommandLimits};
    let output = core
        .agent_run_command(
            store,
            "files-as-user-test",
            ConnectionKey::personal(ConnectionId::new("target")),
            command,
            CommandLimits::default(),
            spelaionssh_core::approval::Withdrawal::never(),
        )
        .await
        .unwrap_or_else(|error| panic!("{command}: {error}"));
    assert_eq!(
        output.exit,
        CommandExit::Status(0),
        "{command}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A password is written only where `sudo` reads it (SSH-225). `spelaion-cached`'s `sudo`
/// remembers a password for every channel: had the app written the password to a `sudo` that
/// needs none, the SFTP program would have read it as its first message and the channel broken.
/// Fresh, the password is asked once and read by `sudo` on both channels, and nothing is left
/// remembered (`-k`); remembered (by the account's own `sudo -v`), nothing is asked or written.
#[tokio::test(flavor = "multi_thread")]
async fn a_password_reaches_sudo_only_where_it_asks_for_one() {
    let Some((core, key, dir)) = core("spelaion-cached") else {
        return;
    };
    write(
        dir.path(),
        spelaionssh_config::AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"target\"\nrun_commands = true\n",
    );
    core.reload(Config::load(dir.path(), &[]));
    let store =
        spelaionssh_store::Store::open(dir.path().join("ssh").join(spelaionssh_store::FILE_NAME))
            .await
            .unwrap();

    // Fresh: nothing remembered.
    as_cached_login(&core, &store, "sudo -K").await;
    let right = Arc::new(SudoPassword {
        login: "spelaion-cached",
        answer: env::SSH_PASSWORD,
        asked: AtomicUsize::new(0),
    });
    let as_root = core
        .open_files_as(&key, "root", right.clone())
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    // The explorer's channel lists, a transfer's channel downloads: the second `sudo` reads the
    // password kept from the first.
    assert!(
        as_root
            .list_all(&RemotePath::from("/root"))
            .await
            .expect("listed as root")
            .iter()
            .any(|entry| entry.name == b"secret.txt")
    );
    assert_eq!(
        read_secret(&as_root).await.expect("read as root"),
        b"secret\n"
    );
    assert_eq!(right.asked.load(Ordering::SeqCst), 1, "asked once");
    drop(as_root);
    // `-k`: what the app gave `sudo` is not remembered on the server for anyone else.
    as_cached_login(&core, &store, "! sudo -n -v 2>/dev/null").await;

    // Remembered: `sudo` needs no password, so none is asked and none is written.
    as_cached_login(
        &core,
        &store,
        &format!("printf '%s\\n' '{}' | sudo -S -p '' -v", env::SSH_PASSWORD),
    )
    .await;
    let remembered = core
        .open_files_as(&key, "root", Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        read_secret(&remembered).await.expect("read as root"),
        b"secret\n"
    );
    drop(remembered);
    as_cached_login(&core, &store, "sudo -K").await;
}

/// A name that is not a plain account name never reaches the server's command line.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_is_not_an_account_is_refused_before_the_server_is_asked() {
    let Some((core, key, _dir)) = core(env::SSH_USER) else {
        return;
    };
    for name in ["root; id", "-u root", "root$(id)", "", "a b"] {
        match core
            .open_files_as(&key, name, Arc::new(NonInteractive))
            .await
        {
            Err(FilesError::Failed { message, .. }) => {
                assert!(
                    message.contains("not an account name"),
                    "{name:?}: {message}"
                );
            }
            Ok(_) => panic!("{name:?} was accepted"),
            Err(other) => panic!("{name:?}: {other}"),
        }
    }
}
