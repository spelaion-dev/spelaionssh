//! Following the terminal (SSH-279): the snippet added to a login's startup file over the file
//! channel, against testing/docker's targets, each test with a login of its own
//! (`SSH_USERS_BY_SHELL`), so what one writes reaches no other:
//! - an existing `~/.bashrc` keeps every byte and its mode, through SFTP and through the server
//!   without SFTP (SCP and ADR-022's commands);
//! - a missing `~/.zshrc` is created with `0644`;
//! - a second Add writes nothing;
//! - a read-only `~/.profile` is refused, naming it, and is left as it was;
//! - files opened as another account are refused before anything is read;
//! - after Add, a new shell of each (bash, zsh and BusyBox ash) reports its directory (OSC 7),
//!   and again after a `cd`.
//!
//! Nothing is typed into a terminal for the snippet: the shells here are opened after it is
//! written, and only the test's `cd` is typed. Without testing/docker's variables a test says it
//! was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::files::{
    BEGIN_MARKER, Files, FilesError, RemotePath, StartupFileAdded, StartupShell,
};
use spelaionssh_core::{
    Config, ConnectionKey, Core, CoreEvent, InputOrigin, KnownHosts, NonInteractive, OutputBatch,
    SessionState, TerminalSize, ViewGone, ViewSink,
};
use spelaionssh_testing as env;
use tokio::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize {
    cols: 200,
    rows: 24,
};

/// The login of the target whose shell is `shell` (`bash`, `zsh` or `ash`).
fn login(shell: &str) -> &'static str {
    env::SSH_USERS_BY_SHELL
        .iter()
        .find(|(name, _)| *name == shell)
        .map(|(_, user)| *user)
        .expect("a login for the shell")
}

/// A core whose only server, `name` (`target` or `target-nosftp`) at `address`, is reached as
/// `user` with the test's key.
fn core(root: &Path, keys: &Path, name: &str, address: &str, user: &str) -> Core {
    let (host, port) = address.rsplit_once(':').unwrap();
    std::fs::create_dir_all(root.join("servers")).unwrap();
    std::fs::write(
        root.join(format!("servers/{name}.toml")),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n",
            keys.join("id_ed25519").display()
        ),
    )
    .unwrap();
    Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(keys.join("known_hosts")),
            app_file: root.join("app_known_hosts"),
        },
    )
}

fn key(name: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(name))
}

async fn files(core: &Core, name: &str) -> Files {
    core.open_files(&key(name), Arc::new(NonInteractive))
        .await
        .expect("the files open")
}

/// The absolute path of `name` in the login's home folder.
async fn in_home(files: &Files, name: &str) -> RemotePath {
    files
        .real_path(&RemotePath::from("."))
        .await
        .expect("the home folder")
        .join(name.as_bytes())
}

/// Removes `path` if it is there.
async fn absent(files: &Files, path: &RemotePath) {
    match files.remove_file(path).await {
        Ok(()) | Err(FilesError::NoSuchFile { .. }) => {}
        Err(error) => panic!("{} not removed: {error}", path.display()),
    }
}

/// Writes `content` to `path` with the permission bits `mode`.
async fn put(files: &Files, path: &RemotePath, content: &[u8], mode: u32) {
    let local = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(local.path(), content).unwrap();
    files.upload(local.path(), path).await.expect("written");
    files.set_permissions(path, mode).await.expect("its mode");
}

/// What `path` holds.
async fn read(files: &Files, path: &RemotePath) -> Vec<u8> {
    let dir = spelaionssh_testing::folder();
    let local = dir.path().join("read");
    files.download(path, &local).await.expect("read");
    std::fs::read(&local).unwrap()
}

async fn mode(files: &Files, path: &RemotePath) -> u32 {
    files
        .stat(path)
        .await
        .expect("its metadata")
        .permissions
        .expect("a mode")
        & 0o7777
}

/// What a person's own startup file may hold: lines of their own, a CRLF, bytes that are not
/// UTF-8, and no line end at its end.
const MINE: &[u8] = b"# my own\nalias ll='ls -l'\r\nexport NAME='\xe9t\xe9'\nexport LAST=1";

/// An existing `~/.bashrc` keeps every byte and its mode, then the addition; a second Add
/// writes nothing. With `shell`, a new bash of the login then reports its directory (one test
/// per login: two at once would write the same file).
async fn keeps_an_existing_bashrc(name: &str, address: &str, shell: bool) {
    let keys = env::keys().unwrap();
    let dir = spelaionssh_testing::folder();
    let core = core(dir.path(), &keys, name, address, login("bash"));
    let files = files(&core, name).await;
    let bashrc = in_home(&files, ".bashrc").await;
    put(&files, &bashrc, MINE, 0o600).await;

    let added = files
        .add_to_startup_file(StartupShell::Bash)
        .await
        .expect("added");
    assert_eq!(added, StartupFileAdded::Added);
    let content = read(&files, &bashrc).await;
    let expected = [MINE, b"\n", StartupShell::Bash.addition().as_bytes()].concat();
    assert_eq!(
        content,
        expected,
        "{name}: {:?}",
        String::from_utf8_lossy(&content)
    );
    assert_eq!(mode(&files, &bashrc).await, 0o600, "{name}: its mode");
    let modified = files.stat(&bashrc).await.unwrap().modified;

    tokio::time::sleep(Duration::from_millis(1100)).await;
    let again = files
        .add_to_startup_file(StartupShell::Bash)
        .await
        .expect("asked again");
    assert_eq!(again, StartupFileAdded::AlreadyThere, "{name}");
    assert_eq!(
        read(&files, &bashrc).await,
        expected,
        "{name}: written again"
    );
    assert_eq!(
        files.stat(&bashrc).await.unwrap().modified,
        modified,
        "{name}: touched again"
    );
    if shell {
        a_new_shell_reports_its_directory(&core, login("bash")).await;
    }
    absent(&files, &bashrc).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_existing_bashrc_keeps_its_content_and_mode_through_sftp_and_a_new_bash_reports_its_directory()
 {
    let Some(address) = env::address(env::SSH_TARGET) else {
        return;
    };
    if env::keys().is_none() {
        return;
    }
    keeps_an_existing_bashrc("target", &address, true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_existing_bashrc_keeps_its_content_and_mode_without_sftp() {
    let Some(address) = env::address(env::SSH_NOSFTP) else {
        return;
    };
    if env::keys().is_none() {
        return;
    }
    keeps_an_existing_bashrc("target-nosftp", &address, false).await;
}

/// Adds `shell`'s snippet for `user`, then opens a new shell of the login and waits for its
/// OSC 7 report naming its home folder, then `/tmp` once it is typed `cd /tmp`.
async fn a_new_shell_reports_its_directory(core: &Core, user: &str) {
    struct Output(mpsc::UnboundedSender<Vec<u8>>);
    impl ViewSink for Output {
        fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
            self.0.send(batch.bytes).map_err(|_| ViewGone)
        }
        fn state(&self, _: &SessionState) -> Result<(), ViewGone> {
            Ok(())
        }
        fn screen(&self, _: Vec<u8>) -> Result<(), ViewGone> {
            Ok(())
        }
    }
    let mut events = core.subscribe();
    let session = core
        .open(&key("target"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the server resolves");
    let (sender, mut output) = mpsc::unbounded_channel();
    core.attach(session, Arc::new(Output(sender)))
        .expect("the session exists");
    tokio::time::timeout(LIMIT, async {
        loop {
            match events.recv().await.expect("the core is there") {
                CoreEvent::SessionChanged {
                    session: id,
                    state: SessionState::Connected,
                } if id == session => return,
                CoreEvent::SessionChanged {
                    session: id,
                    state: SessionState::Failed { failure },
                } if id == session => panic!("{user}: the session failed: {failure:?}"),
                _ => {}
            }
        }
    })
    .await
    .expect("connected in time");

    let mut text = String::new();
    let mut wait_for = async |wanted: &str, typed: Option<&str>| {
        let found = tokio::time::timeout(LIMIT, async {
            loop {
                if let Some(line) = typed {
                    core.write(session, line.as_bytes().to_vec(), InputOrigin::CommandBar);
                }
                let tick = tokio::time::sleep(Duration::from_secs(1));
                tokio::pin!(tick);
                loop {
                    tokio::select! {
                        Some(bytes) = output.recv() => {
                            text.push_str(&String::from_utf8_lossy(&bytes));
                            if text.contains("\x1b]7;file://") && text.contains(wanted) {
                                return;
                            }
                        }
                        () = &mut tick => break,
                    }
                }
            }
        })
        .await;
        assert!(found.is_ok(), "{user}: no {wanted:?} in {text:?}");
    };
    // The host is the shell's own name for its machine; the path is the home folder's.
    wait_for(&format!("/home/{user}\x07"), None).await;
    wait_for("/tmp\x07", Some("cd /tmp\n")).await;
    core.close(session);
}

/// A missing `~/.zshrc` is created with `0644` and only the addition; a second Add writes
/// nothing; a new zsh reports its directory.
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_zshrc_is_created_and_a_new_zsh_reports_its_directory() {
    let Some(address) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let user = login("zsh");
    let core = core(dir.path(), &keys, "target", &address, user);
    let files = files(&core, "target").await;
    let zshrc = in_home(&files, ".zshrc").await;
    absent(&files, &zshrc).await;

    let added = files.add_to_startup_file(StartupShell::Zsh).await;
    assert_eq!(added, Ok(StartupFileAdded::Added));
    assert_eq!(
        read(&files, &zshrc).await,
        StartupShell::Zsh.addition().as_bytes()
    );
    assert_eq!(mode(&files, &zshrc).await, 0o644, "a new file's mode");
    let again = files.add_to_startup_file(StartupShell::Zsh).await;
    assert_eq!(again, Ok(StartupFileAdded::AlreadyThere));
    assert_eq!(
        read(&files, &zshrc).await,
        StartupShell::Zsh.addition().as_bytes(),
        "written again"
    );

    a_new_shell_reports_its_directory(&core, user).await;
    absent(&files, &zshrc).await;
}

/// A read-only `~/.profile` is refused, naming it, and nothing of it changes (a rename over it
/// would have replaced it: the home folder is writable). Once it may be written, Add works and a
/// new BusyBox ash reports its directory.
#[tokio::test(flavor = "multi_thread")]
async fn a_read_only_profile_is_refused_then_a_new_ash_reports_its_directory() {
    let Some(address) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let user = login("ash");
    let core = core(dir.path(), &keys, "target", &address, user);
    let files = files(&core, "target").await;
    let profile = in_home(&files, ".profile").await;
    put(&files, &profile, MINE, 0o444).await;

    let refused = files.add_to_startup_file(StartupShell::Sh).await;
    assert_eq!(
        refused,
        Err(FilesError::PermissionDenied {
            path: profile.display()
        })
    );
    assert!(
        refused.unwrap_err().to_string().contains("/.profile"),
        "the file is named"
    );
    assert_eq!(read(&files, &profile).await, MINE, "it changed");
    assert_eq!(mode(&files, &profile).await, 0o444);

    files.set_permissions(&profile, 0o644).await.unwrap();
    let added = files.add_to_startup_file(StartupShell::Sh).await;
    assert_eq!(added, Ok(StartupFileAdded::Added));
    let content = read(&files, &profile).await;
    assert!(content.starts_with(MINE));
    assert!(
        String::from_utf8_lossy(&content).contains(BEGIN_MARKER),
        "{content:?}"
    );

    a_new_shell_reports_its_directory(&core, user).await;
    absent(&files, &profile).await;
}

/// Files opened as another account (here root, through `sudo`) never write a startup file:
/// it would be root's, in the login's home.
#[tokio::test(flavor = "multi_thread")]
async fn files_of_another_account_are_refused() {
    let Some(address) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let core = core(dir.path(), &keys, "target", &address, env::SSH_USER);
    let files = core
        .open_files_as(&key("target"), "root", Arc::new(NonInteractive))
        .await
        .expect("root's files open");
    let refused = files.add_to_startup_file(StartupShell::Bash).await;
    assert_eq!(
        refused,
        Err(FilesError::StartupFileNotLogin {
            file: "~/.bashrc".into()
        })
    );
}
