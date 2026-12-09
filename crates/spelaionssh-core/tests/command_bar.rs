//! The command bar (WORK-5, ADR-009): a line reaches exactly the chosen sessions.
//!
//! The sessions are local programs (SSH-92), so these run on every system with no
//! testing/docker: this test binary's stand-in answers each line it reads with `got:<line>`.
//! Two of the three are an input group, to show that the line does not go round the group
//! while what is typed in a member does. The question before a production server, and the
//! refusals, use servers on a port nothing listens on.
//!
//! Snippets (WORK-9, SSH-73) go the same way, with `${server.…}` replaced by each session's own
//! values.

use std::io::BufRead;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_config::ServerField;
use spelaionssh_core::local::LocalProgram;
use spelaionssh_core::snippets::{SnippetLine, SnippetSendError};
use spelaionssh_core::{
    Config, ConnectionKey, Core, InputOrigin, Joining, KnownHosts, LineError, NonInteractive,
    OutputBatch, Sending, SessionId, SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};
use tokio::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// The stand-in program, run only through this file's tests: `stand_in echo` answers every line
/// it reads with `got:<line>`.
#[test]
#[ignore = "the stand-in program of the command bar tests, run by them"]
fn stand_in() {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|arg| arg == "stand_in") {
        return;
    }
    print!("ready\r\n");
    use std::io::Write;
    std::io::stdout().flush().unwrap();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        print!("got:{}\r\n", line.trim_end_matches('\r'));
        std::io::stdout().flush().unwrap();
    }
}

fn echo_program(name: &str) -> LocalProgram {
    LocalProgram {
        name: name.into(),
        program: std::env::current_exe().unwrap().display().to_string(),
        args: [
            "stand_in",
            "--exact",
            "--include-ignored",
            "--quiet",
            "--nocapture",
        ]
        .map(String::from)
        .to_vec(),
        env: Vec::new(),
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A core over a personal folder with `nowhere` and `prod-nowhere` (a production server, which
/// asks first), both on a port nothing listens on.
fn core() -> (Core, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "servers/nowhere.toml",
        "schema_version = 1\nhost = \"127.0.0.1\"\nport = 1\nuser = \"u\"\ntags = [\"lab\", \"eu\"]\n",
    );
    write(
        root,
        "servers/prod-nowhere.toml",
        "schema_version = 1\nname = \"Prod nowhere\"\nhost = \"127.0.0.1\"\nport = 1\nuser = \"u\"\nenv = \"prod\"\n",
    );
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: root.join("app_known_hosts"),
        },
    );
    (core, dir)
}

/// A view in memory that hands its batches to a reader.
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

/// A session's view and everything it has shown so far, read and acknowledged behind, with a
/// cursor query answered as xterm.js does.
struct Watched {
    session: SessionId,
    view: ViewId,
    text: Arc<Mutex<String>>,
}

fn watch(core: &Arc<Core>, session: SessionId) -> Watched {
    let (sender, mut received) = mpsc::unbounded_channel();
    let view = core.attach(session, Arc::new(View { sender })).unwrap();
    let text = Arc::new(Mutex::new(String::new()));
    let (reader, shown) = (core.clone(), text.clone());
    tokio::spawn(async move {
        while let Some(batch) = received.recv().await {
            if batch.bytes.windows(3).any(|w| w == b"[6n") {
                reader.write(session, b"\x1b[1;1R".to_vec(), InputOrigin::View(view));
            }
            shown
                .lock()
                .unwrap()
                .push_str(&String::from_utf8_lossy(&batch.bytes));
            reader.acknowledge(view, batch.end());
        }
    });
    Watched {
        session,
        view,
        text,
    }
}

impl Watched {
    fn shown(&self) -> String {
        self.text.lock().unwrap().clone()
    }

    async fn until(&self, wanted: &str) {
        tokio::time::timeout(LIMIT, async {
            while !self.shown().contains(wanted) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no {wanted:?} in time; got {:?}", self.shown()));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_reaches_exactly_the_chosen_sessions_and_never_their_group() {
    let (core, _dir) = core();
    let core = Arc::new(core);
    let [alone, grouped, other_member] = ["alone", "grouped", "other-member"]
        .map(|name| watch(&core, core.open_local(echo_program(name), SIZE).unwrap()));
    for watched in [&alone, &grouped, &other_member] {
        watched.until("ready").await;
    }
    let group = core.join(None, grouped.session, Joining::NotAsked).unwrap();
    core.join(Some(group), other_member.session, Joining::NotAsked)
        .unwrap();

    // Typed in a member: the group repeats it to every member (the group is real).
    core.write(
        grouped.session,
        b"typed-in-the-group\r".to_vec(),
        InputOrigin::View(grouped.view),
    );
    grouped.until("got:typed-in-the-group").await;
    other_member.until("got:typed-in-the-group").await;

    // The command bar's line, to one session alone and one member of the group.
    let sent = core
        .send_line(
            &[alone.session, grouped.session, alone.session],
            "from-the-bar",
            Sending::NotAsked,
        )
        .unwrap();
    assert_eq!(sent.sent, [alone.session, grouped.session]);
    assert!(sent.not_connected.is_empty());
    alone.until("got:from-the-bar").await;
    grouped.until("got:from-the-bar").await;
    // A line typed in the group after it comes back to the other member: anything of the bar's
    // would have reached it before.
    core.write(
        grouped.session,
        b"after\r".to_vec(),
        InputOrigin::View(grouped.view),
    );
    other_member.until("got:after").await;
    assert!(
        !other_member.shown().contains("from-the-bar"),
        "the line reached a member of the group that was not chosen: {:?}",
        other_member.shown()
    );
    assert!(!alone.shown().contains("typed-in-the-group"));
    assert_eq!(grouped.shown().matches("got:from-the-bar").count(), 1);
    assert_eq!(core.command_history(), ["from-the-bar"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_production_server_gets_a_line_only_once_the_person_agreed() {
    let (core, _dir) = core();
    let personal = |id: &str| ConnectionKey::personal(ConnectionId::new(id));
    let nowhere = core
        .open(&personal("nowhere"), SIZE, Arc::new(NonInteractive))
        .await
        .unwrap();
    let prod = core
        .open(&personal("prod-nowhere"), SIZE, Arc::new(NonInteractive))
        .await
        .unwrap();

    let refused = core.send_line(&[nowhere, prod], "uptime", Sending::NotAsked);
    assert_eq!(
        refused,
        Err(LineError::MustAsk {
            names: vec!["Prod nowhere".into()]
        })
    );
    // Refused for one, sent to none, and not kept.
    assert!(core.command_history().is_empty());

    // Agreed: neither is connected (nothing listens there), so both are skipped, never sent
    // the line later.
    let sent = core
        .send_line(&[nowhere, prod], "uptime", Sending::PersonAgreed)
        .unwrap();
    assert!(sent.sent.is_empty());
    assert_eq!(sent.not_connected, [nowhere, prod]);
    assert_eq!(core.command_history(), ["uptime"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_with_a_break_or_an_unknown_session_goes_nowhere() {
    let (core, _dir) = core();
    let session = core.open_local(echo_program("one"), SIZE).unwrap();
    for line in ["ls\nrm -rf ~", "ls\r", "\u{1b}[A", "\u{3}"] {
        assert_eq!(
            core.send_line(&[session], line, Sending::PersonAgreed),
            Err(LineError::NotOneLine),
            "{line:?}"
        );
    }
    assert_eq!(
        core.send_line(&[session, SessionId(9999)], "uptime", Sending::NotAsked),
        Err(LineError::NoSession(9999))
    );
    assert!(core.command_history().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_snippet_reaches_each_chosen_session_with_its_own_values_and_never_their_group() {
    let (core, _dir) = core();
    let core = Arc::new(core);
    let [alone, grouped, other_member] = ["alone", "grouped", "other-member"]
        .map(|name| watch(&core, core.open_local(echo_program(name), SIZE).unwrap()));
    for watched in [&alone, &grouped, &other_member] {
        watched.until("ready").await;
    }
    let group = core.join(None, grouped.session, Joining::NotAsked).unwrap();
    core.join(Some(group), other_member.session, Joining::NotAsked)
        .unwrap();

    let line = "hello ${server.name} $$((1+1))";
    let preview = core
        .preview_snippet(&[alone.session, grouped.session], line)
        .unwrap();
    assert_eq!(
        preview,
        [
            SnippetLine {
                session: alone.session,
                name: "alone".into(),
                line: "hello alone $((1+1))".into(),
                connected: true,
            },
            SnippetLine {
                session: grouped.session,
                name: "grouped".into(),
                line: "hello grouped $((1+1))".into(),
                connected: true,
            },
        ]
    );
    let sent = core
        .send_snippet(&[alone.session, grouped.session], line, Sending::NotAsked)
        .unwrap();
    assert_eq!(sent.sent, [alone.session, grouped.session]);
    alone.until("got:hello alone $((1+1))").await;
    grouped.until("got:hello grouped $((1+1))").await;
    core.write(
        grouped.session,
        b"after\r".to_vec(),
        InputOrigin::View(grouped.view),
    );
    other_member.until("got:after").await;
    assert!(
        !other_member.shown().contains("hello"),
        "the snippet reached a member of the group that was not chosen: {:?}",
        other_member.shown()
    );
    // A snippet is not a line of the command bar's history.
    assert!(core.command_history().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_snippet_one_chosen_session_cannot_have_goes_to_none() {
    let (core, _dir) = core();
    let core = Arc::new(core);
    let personal = |id: &str| ConnectionKey::personal(ConnectionId::new(id));
    let local = watch(&core, core.open_local(echo_program("pwsh"), SIZE).unwrap());
    local.until("ready").await;
    let nowhere = core
        .open(&personal("nowhere"), SIZE, Arc::new(NonInteractive))
        .await
        .unwrap();
    let prod = core
        .open(&personal("prod-nowhere"), SIZE, Arc::new(NonInteractive))
        .await
        .unwrap();

    // A server's values: its last hop's host, port and user, and its tags.
    let line = "ssh -p ${server.port} ${server.user}@${server.host} # ${server.tags}";
    let preview = core.preview_snippet(&[nowhere], line).unwrap();
    assert_eq!(preview[0].line, "ssh -p 1 u@127.0.0.1 # lab,eu");
    assert!(!preview[0].connected);

    // A local shell has no port: refused, naming it, and sent to no one.
    assert_eq!(
        core.send_snippet(&[nowhere, local.session], line, Sending::PersonAgreed),
        Err(SnippetSendError::NoValue {
            session: "pwsh".into(),
            field: ServerField::Port,
        })
    );
    assert_eq!(
        core.preview_snippet(&[local.session], "echo ${server.host}"),
        Err(SnippetSendError::NoValue {
            session: "pwsh".into(),
            field: ServerField::Host,
        })
    );
    // A production server is named before anything is sent.
    assert_eq!(
        core.send_snippet(&[nowhere, prod], "uptime", Sending::NotAsked),
        Err(SnippetSendError::MustAsk {
            names: vec!["Prod nowhere".into()]
        })
    );
    // A line that is not a snippet's, or a session that is not there.
    assert!(matches!(
        core.send_snippet(&[local.session], "echo ${HOME}", Sending::PersonAgreed),
        Err(SnippetSendError::Invalid(_))
    ));
    assert_eq!(
        core.send_snippet(&[local.session, SessionId(9999)], "ls", Sending::NotAsked),
        Err(SnippetSendError::NoSession(9999))
    );
    // The local shell got nothing of all that: the next line it gets is the first.
    core.send_snippet(&[local.session], "first ${server.name}", Sending::NotAsked)
        .unwrap();
    local.until("got:first pwsh").await;
    assert_eq!(
        local.shown().matches("got:").count(),
        1,
        "{:?}",
        local.shown()
    );
}
