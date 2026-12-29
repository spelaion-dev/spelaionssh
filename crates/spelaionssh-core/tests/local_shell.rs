//! Local shell tabs (WORK-8, SSH-108, ADR-015): a shell of this computer as a session like any
//! other. They run on every system with no testing/docker: this computer's own shell, typed
//! into, and this test binary as a saved local shell's program (its stand-in mode, below).
//!
//! What they check: the default shell opens and answers a command; a saved local shell of the
//! personal folder opens its own program, in the home folder, as that entry's session; a team
//! folder's is refused before anything runs; one whose program is not here says so.

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, ConnectionKey, FolderRoot, ResolveError};
use spelaionssh_core::{
    Config, Core, InputOrigin, KnownHosts, NonInteractive, OutputBatch, SessionId, SessionKind,
    SessionState, TerminalSize, ViewGone, ViewSink,
};
use tokio::sync::mpsc;

use passwords::Saved;

const LIMIT: Duration = Duration::from_secs(60);
const SIZE: TerminalSize = TerminalSize {
    cols: 100,
    rows: 30,
};

/// The stand-in program of a saved local shell: prints where it started and its terminal type.
#[test]
#[ignore = "the stand-in program of the local shell tests, run by them"]
fn shell_stand_in() {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|arg| arg == "where") {
        return;
    }
    let cwd = std::env::current_dir().unwrap();
    let term = std::env::var("TERM").unwrap_or_default();
    print!("cwd={};term={term};end\r\n", cwd.display());
    std::io::stdout().flush().unwrap();
    std::thread::sleep(Duration::from_secs(1));
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
}

fn core_over(personal: &Path, teams: &[FolderRoot]) -> Core {
    Core::new(
        Config::load(personal, teams),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: personal.join("app_known_hosts"),
        },
    )
}

struct View {
    sender: mpsc::UnboundedSender<OutputBatch>,
}

impl ViewSink for View {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        self.sender.send(batch).map_err(|_| ViewGone)
    }
    fn state(&self, _: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
    fn screen(&self, _: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
}

/// Attaches a view and reads until `wanted` arrives, answering the cursor query as xterm.js
/// does. While it waits, `line` (if any) is typed every two seconds: ConPTY drops what is typed
/// while it redraws after the first prompt, and the core never types for the person, so the
/// test presses again until the shell answers.
async fn read_until(core: &Core, session: SessionId, wanted: &str, line: Option<&str>) -> String {
    let (sender, mut received) = mpsc::unbounded_channel();
    let view = core
        .attach(session, Arc::new(View { sender }))
        .expect("the session exists");
    let mut text = String::new();
    let mut typed = tokio::time::interval(Duration::from_secs(2));
    let found = tokio::time::timeout(LIMIT, async {
        loop {
            tokio::select! {
                batch = received.recv() => {
                    let Some(batch) = batch else { return false };
                    if batch.bytes.windows(4).any(|w| w == b"\x1b[6n") {
                        core.write(session, b"\x1b[1;1R".to_vec(), InputOrigin::View(view));
                    }
                    text.push_str(&String::from_utf8_lossy(&batch.bytes));
                    core.acknowledge(view, batch.end());
                    if text.contains(wanted) {
                        return true;
                    }
                }
                _ = typed.tick(), if line.is_some() => {
                    if let Some(line) = line {
                        core.write(session, format!("{line}\r").into_bytes(), InputOrigin::View(view));
                    }
                }
            }
        }
    })
    .await;
    assert!(
        matches!(found, Ok(true)),
        "no {wanted:?} in time; got {text:?}"
    );
    core.detach(view);
    text
}

#[tokio::test(flavor = "multi_thread")]
async fn the_default_shell_opens_and_answers_a_command() {
    let dir = spelaionssh_testing::folder();
    let core = core_over(dir.path(), &[]);
    let session = core.open_local_shell(SIZE).unwrap();
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .unwrap();
    assert_eq!(summary.kind, SessionKind::Local);
    assert_eq!(summary.connection, None);
    // Named by its program, never empty.
    assert!(!summary.name.is_empty());
    // A line whose output is not its own echo: `local-42` appears only when the shell ran it.
    let line = if cfg!(windows) {
        "Write-Output ('lo' + 'cal-' + (6*7))"
    } else {
        "echo \"lo\"\"cal-$((6*7))\""
    };
    let text = read_until(&core, session, "local-42", Some(line)).await;
    assert!(text.contains("local-42"), "{text:?}");
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_local_shell_runs_its_program_in_the_home_folder() {
    let dir = spelaionssh_testing::folder();
    let exe = std::env::current_exe().unwrap();
    write(
        dir.path(),
        "servers/here/stand-in.toml",
        &format!(
            "schema_version = 1\nname = \"Stand-in\"\nprotocol = \"local\"\nprogram = '{}'\nargs = [\"shell_stand_in\", \"where\", \"--exact\", \"--include-ignored\", \"--quiet\", \"--nocapture\"]\n",
            exe.display()
        ),
    );
    let core = core_over(dir.path(), &[]);
    let key = ConnectionKey::personal(ConnectionId::new("here/stand-in"));
    let session = core
        .open(&key, SIZE, Arc::new(NonInteractive))
        .await
        .unwrap();
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .unwrap();
    assert_eq!(summary.kind, SessionKind::Local);
    assert_eq!(summary.connection, Some(key));
    assert_eq!(summary.name, "Stand-in");
    let text = read_until(&core, session, ";end", None).await;
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
    let started = text
        .split("cwd=")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .unwrap_or_default()
        .to_owned();
    assert_eq!(
        std::fs::canonicalize(&started).ok(),
        std::fs::canonicalize(&home).ok(),
        "{text:?}"
    );
    if cfg!(unix) {
        assert!(text.contains("term=xterm-256color;"), "{text:?}");
    }
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_folders_local_shell_never_runs() {
    let personal = spelaionssh_testing::folder();
    let team = spelaionssh_testing::folder();
    write(
        team.path(),
        ".spelaion/servers/shell.toml",
        &format!(
            "schema_version = 1\nprotocol = \"local\"\nprogram = '{}'\nargs = [\"shell_stand_in\", \"where\", \"--exact\", \"--include-ignored\", \"--quiet\"]\n",
            std::env::current_exe().unwrap().display()
        ),
    );
    let root = FolderRoot::new(team.path());
    // Trusted, even: a team folder never names a program to run.
    Config::load(personal.path(), std::slice::from_ref(&root))
        .trust_folder(&root, &mut Saved::default())
        .unwrap();
    let core = core_over(personal.path(), std::slice::from_ref(&root));
    let key = ConnectionKey::in_folder(root, ConnectionId::new("shell"));
    let refused = core.open(&key, SIZE, Arc::new(NonInteractive)).await;
    match refused {
        Err(ResolveError::Invalid { problem, .. }) => {
            let message = problem.to_string();
            assert!(message.contains("team folder"), "{message}");
        }
        other => panic!("not refused: {other:?}"),
    }
    assert!(core.sessions().is_empty(), "no session for it");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_shell_whose_program_is_not_here_says_so() {
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "servers/gone.toml",
        "schema_version = 1\nprotocol = \"local\"\nprogram = \"spelaion-no-such-shell\"\n",
    );
    let core = core_over(dir.path(), &[]);
    let key = ConnectionKey::personal(ConnectionId::new("gone"));
    match core.open(&key, SIZE, Arc::new(NonInteractive)).await {
        Err(ResolveError::Invalid { problem, .. }) => {
            let message = problem.to_string();
            assert!(message.contains("not on this machine"), "{message}");
        }
        other => panic!("not refused: {other:?}"),
    }
    assert!(core.sessions().is_empty());
}
