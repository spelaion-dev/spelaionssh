//! A server's start directory (TERM-10, SSH-120) against testing/docker's target: a new
//! session's `pwd` is the directory, for a name with spaces, a quote and a command in it that
//! never runs; the explorer opens there; a directory that cannot be entered gives a session in
//! the home directory and a notice, as does a login shell that is not a POSIX one (ADR-022),
//! which is sent nothing with the directory in it. Without testing/docker's variables a test
//! says it was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::files::{FilesError, RemotePath};
use spelaionssh_core::{
    Config, ConnectionKey, Core, CoreEvent, InputOrigin, KnownHosts, NonInteractive, OutputBatch,
    SessionId, SessionNotice, SessionState, StartDirectoryProblem, Subscription, TerminalSize,
    ViewGone, ViewSink,
};
use spelaionssh_testing as env;
use tokio::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize {
    cols: 200,
    rows: 24,
};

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

/// A core whose only server is the target as `user`, with `session` as its `[session]` table.
fn core(root: &Path, keys: &Path, target: &str, user: &str, session: &str) -> Core {
    let (host, port) = target.rsplit_once(':').unwrap();
    std::fs::create_dir_all(root.join("servers")).unwrap();
    std::fs::write(
        root.join("servers/target.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n\n[session]\n{session}\n",
            keys.join("id_ed25519").display()
        ),
    )
    .unwrap();
    let host_key =
        std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub")).unwrap();
    let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
    let known = root.join("known_hosts");
    std::fs::write(&known, format!("[{host}]:{port} {}\n", typed.join(" "))).unwrap();
    Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: root.join("app_known_hosts"),
        },
    )
}

fn key() -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new("target"))
}

/// A TOML basic string holding `text`.
fn toml_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A name no other run uses.
fn unique() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
    )
}

/// A session of the target, connected, with its output and the notices it announced.
struct Open {
    session: SessionId,
    output: mpsc::UnboundedReceiver<Vec<u8>>,
    text: String,
    notices: Vec<SessionNotice>,
}

async fn open_session(core: &Core) -> Open {
    let mut events = core.subscribe();
    let session = core
        .open(&key(), SIZE, Arc::new(NonInteractive))
        .await
        .expect("the server resolves");
    let (sender, output) = mpsc::unbounded_channel();
    core.attach(session, Arc::new(Output(sender)))
        .expect("the session exists");
    let notices = connected(&mut events, session).await;
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .expect("listed");
    assert_eq!(summary.notices, notices, "the summary keeps the notices");
    Open {
        session,
        output,
        text: String::new(),
        notices,
    }
}

/// Waits until `session` is connected, and returns its notices (announced before that).
async fn connected(events: &mut Subscription<CoreEvent>, session: SessionId) -> Vec<SessionNotice> {
    let mut notices = Vec::new();
    tokio::time::timeout(LIMIT, async {
        loop {
            match events.recv().await.expect("the core is there") {
                CoreEvent::SessionNotices {
                    session: id,
                    notices: said,
                } if id == session => notices = said,
                CoreEvent::SessionChanged {
                    session: id,
                    state: SessionState::Connected,
                } if id == session => return,
                CoreEvent::SessionChanged {
                    session: id,
                    state: SessionState::Failed { failure },
                } if id == session => panic!("the session failed: {failure:?}"),
                _ => {}
            }
        }
    })
    .await
    .expect("connected in time");
    notices
}

impl Open {
    /// Reads output until `found` says what it wants of all the text so far, typing `line`
    /// again each second it has not: a BusyBox prompt drops what arrives in its first moments.
    async fn ask(
        &mut self,
        core: &Core,
        line: &str,
        found: impl Fn(&str) -> Option<String>,
    ) -> String {
        let from = self.text.len();
        let result = tokio::time::timeout(LIMIT, async {
            loop {
                core.write(
                    self.session,
                    line.as_bytes().to_vec(),
                    InputOrigin::CommandBar,
                );
                let wait = tokio::time::sleep(Duration::from_secs(1));
                tokio::pin!(wait);
                loop {
                    tokio::select! {
                        Some(bytes) = self.output.recv() => {
                            self.text.push_str(&String::from_utf8_lossy(&bytes));
                            if let Some(answer) = found(&self.text[from..]) {
                                return answer;
                            }
                        }
                        () = &mut wait => break,
                    }
                }
            }
        })
        .await;
        result.unwrap_or_else(|_| panic!("no answer to {line:?}; got {:?}", self.text))
    }

    /// The shell's working directory: printed between markers the typed line itself does not
    /// hold as they are printed.
    async fn pwd(&mut self, core: &Core) -> String {
        self.ask(
            core,
            "printf '%s%s%s\\n' '<<<' \"$(pwd)\" '>>>'\n",
            |text| {
                let start = text.find("<<</")? + 3;
                let end = start + text[start..].find(">>>")?;
                Some(text[start..end].to_owned())
            },
        )
        .await
    }
}

/// The home directory and a folder made by SFTP (no shell involved), as the explorer finds
/// them.
async fn make_folder(core: &Core, path: &str) {
    let files = core
        .open_files(&key(), Arc::new(NonInteractive))
        .await
        .expect("the files open");
    files
        .make_folder(&RemotePath::from(path))
        .await
        .unwrap_or_else(|error| panic!("{path}: {error}"));
}

/// Removes a folder a test made on the server when dropped, so a check that fails does not
/// leave it there: the environment is shared, and each run would leave one more.
struct Removed<'a> {
    core: &'a Core,
    path: &'a str,
}

impl Drop for Removed<'_> {
    fn drop(&mut self) {
        let removed = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                let files = self
                    .core
                    .open_files(&key(), Arc::new(NonInteractive))
                    .await?;
                files.remove_tree(&RemotePath::from(self.path)).await
            })
        });
        if let Err(error) = removed {
            let left = format!("{} stays on the server: {error}", self.path);
            // A panic during a failed check's own would end the whole run.
            if std::thread::panicking() {
                eprintln!("{left}");
            } else {
                panic!("{left}");
            }
        }
    }
}

async fn exists(core: &Core, path: &str) -> bool {
    let files = core
        .open_files(&key(), Arc::new(NonInteractive))
        .await
        .expect("the files open");
    match files.lstat(&RemotePath::from(path)).await {
        Ok(_) => true,
        Err(FilesError::NoSuchFile { .. }) => false,
        Err(other) => panic!("{path}: {other}"),
    }
}

/// The item's "done when": a directory with spaces and a quote in its name (and a command,
/// which never runs) is where a new session's shell starts and its explorer opens.
#[tokio::test(flavor = "multi_thread")]
async fn the_shell_and_the_explorer_start_in_a_directory_with_spaces_and_a_quote() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let run = unique();
    let parent = format!("/tmp/start dir {run}");
    // Were the name read as commands, `touch` would leave its file where the shell stood: the
    // home directory, or the parent.
    let pwned = format!("pwned-{run}");
    let directory = format!("{parent}/it's \"here\"; touch {pwned} #");
    let dir = spelaionssh_testing::folder();
    let core = core(
        dir.path(),
        &keys,
        &target,
        env::SSH_USER,
        &format!("start_directory = {}", toml_string(&directory)),
    );
    make_folder(&core, &parent).await;
    let _removed = Removed {
        core: &core,
        path: &parent,
    };
    make_folder(&core, &directory).await;

    let mut open = open_session(&core).await;
    assert_eq!(open.notices, [], "nothing to say");
    assert_eq!(open.pwd(&core).await, directory);
    for folder in [format!("/home/{}", env::SSH_USER), parent.clone()] {
        assert!(
            !exists(&core, &format!("{folder}/{pwned}")).await,
            "nothing of the name ran"
        );
    }

    // The explorer opens there too.
    let files = core
        .open_files(&key(), Arc::new(NonInteractive))
        .await
        .expect("the files open");
    let start = files.start_folder().await;
    assert_eq!(start.path, RemotePath::from(directory.as_str()));
    assert_eq!(start.not_opened, None);

    // Reconnecting, as the person asks, starts there again.
    let mut events = core.subscribe();
    core.write(open.session, b"exit\n".to_vec(), InputOrigin::CommandBar);
    tokio::time::timeout(LIMIT, async {
        loop {
            if let CoreEvent::SessionChanged {
                session,
                state: SessionState::Disconnected { .. },
            } = events.recv().await.expect("the core is there")
                && session == open.session
            {
                return;
            }
        }
    })
    .await
    .expect("the shell ended");
    core.reconnect(open.session, Arc::new(NonInteractive))
        .unwrap();
    assert_eq!(connected(&mut events, open.session).await, []);
    assert_eq!(open.pwd(&core).await, directory);
    core.close(open.session);
}

/// A directory that cannot be entered does not stop the session: it starts in the home
/// directory and says so, with what the server said; the explorer opens in the home folder and
/// says which directory it could not open.
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_directory_gives_the_home_directory_and_a_notice() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let directory = format!("/tmp/not here {}", unique());
    let dir = spelaionssh_testing::folder();
    let core = core(
        dir.path(),
        &keys,
        &target,
        env::SSH_USER,
        &format!("start_directory = {}", toml_string(&directory)),
    );
    let mut open = open_session(&core).await;
    match open.notices.as_slice() {
        [
            SessionNotice::StartDirectoryNotUsed {
                directory: said,
                problem: StartDirectoryProblem::Missing { detail },
            },
        ] => {
            assert_eq!(said, &directory);
            assert!(!detail.is_empty());
        }
        other => panic!("{other:?}"),
    }
    let home = format!("/home/{}", env::SSH_USER);
    assert_eq!(open.pwd(&core).await, home);
    core.close(open.session);

    let files = core
        .open_files(&key(), Arc::new(NonInteractive))
        .await
        .expect("the files open");
    let start = files.start_folder().await;
    assert_eq!(start.path, RemotePath::from(home.as_str()));
    let not_opened = start.not_opened.expect("said");
    assert_eq!(not_opened.directory, directory);
}

/// `~/` is the home directory; and a server's command runs as it is written, where the server
/// starts it: the start directory is the shell's.
#[tokio::test(flavor = "multi_thread")]
async fn a_directory_under_home_and_a_command_that_runs_as_written() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let name = format!("start-{}", unique());
    let home = format!("/home/{}", env::SSH_USER);
    let under_home = format!("{home}/{name}");
    let dir = spelaionssh_testing::folder();
    let core = core(
        dir.path(),
        &keys,
        &target,
        env::SSH_USER,
        &format!("start_directory = \"~/{name}\""),
    );
    make_folder(&core, &under_home).await;
    let _removed = Removed {
        core: &core,
        path: &under_home,
    };
    let mut open = open_session(&core).await;
    assert_eq!(open.notices, []);
    assert_eq!(open.pwd(&core).await, under_home);
    core.close(open.session);
    let files = core
        .open_files(&key(), Arc::new(NonInteractive))
        .await
        .expect("the files open");
    assert_eq!(
        files.start_folder().await.path,
        RemotePath::from(under_home.as_str())
    );

    let dir = spelaionssh_testing::folder();
    let core = self::core(
        dir.path(),
        &keys,
        &target,
        env::SSH_USER,
        &format!(
            "start_directory = \"~/{name}\"\ncommand = '''{}'''",
            r#"printf '<<<%s>>>\n' "$$(pwd)"; sleep 2"#
        ),
    );
    let mut open = open_session(&core).await;
    assert_eq!(open.notices, [], "nothing was tried, so nothing to say");
    let printed = open
        .ask(&core, "", |text| {
            let start = text.find("<<<")? + 3;
            let end = start + text[start..].find(">>>")?;
            Some(text[start..end].to_owned())
        })
        .await;
    assert_eq!(printed, home);
    core.close(open.session);
}

/// A login shell that is not a POSIX one (ADR-022) is sent nothing with the directory in it:
/// its session starts in the home directory and says why, and the name's command never runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_login_shell_that_is_not_posix_gets_no_command_with_the_directory() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    for user in env::SSH_USERS_NOT_POSIX {
        let pwned = format!("/tmp/pwned-{}", unique());
        let directory = format!(r"/tmp/a\'; touch {pwned}; echo \");
        let dir = spelaionssh_testing::folder();
        let core = core(
            dir.path(),
            &keys,
            &target,
            user,
            &format!("start_directory = {}", toml_string(&directory)),
        );
        let open = open_session(&core).await;
        assert_eq!(
            open.notices,
            [SessionNotice::StartDirectoryNotUsed {
                directory: directory.clone(),
                problem: StartDirectoryProblem::ShellNotPosix,
            }],
            "{user}"
        );
        core.close(open.session);
        assert!(
            !exists(&core, &pwned).await,
            "{user}: nothing of the name ran"
        );
    }
}
