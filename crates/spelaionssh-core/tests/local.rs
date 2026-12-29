//! Local pseudo-terminal sessions (SSH-92, ADR-015): a program on this machine as a session,
//! with the same lifecycle, views and backpressure as a server's. They run on every system with
//! no testing/docker: the program is this test binary itself (its stand-in modes, below), or
//! the system's own `stty` / `mode`.
//!
//! What they check: output and the exit status; a resize the program sees; a flood with a view
//! that acknowledges slowly; that a session with no view gets past ConPTY's cursor query; and
//! that closing the session leaves no process behind, not even one the program started; that
//! its connection log tells what started and how it ended; and that keys typed the moment a
//! prompt appears arrive whole and in order, the first one held at most a moment behind
//! ConPTY (SSH-214).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use spelaionssh_core::local::LocalProgram;
use spelaionssh_core::{
    Config, Core, DisconnectReason, InputOrigin, KnownHosts, OutputBatch, SessionId, SessionState,
    TerminalSize, ViewGone, ViewSink,
};
use tokio::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// The stand-in programs, run only through this file's tests: `stand_in <mode> [args]`.
#[test]
#[ignore = "the stand-in program of the local session tests, run by them"]
fn stand_in() {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|arg| arg == "stand_in") else {
        return;
    };
    let rest = &args[at + 1..];
    match rest.first().map(String::as_str) {
        Some("hello") => {
            print!("hello-from-{}\r\n", 6 * 7);
            std::io::stdout().flush().unwrap();
            std::process::exit(3);
        }
        Some("flood") => {
            let total: usize = rest[1].parse().unwrap();
            let line = [b'x'; 1000];
            let mut out = std::io::stdout().lock();
            for _ in 0..total / 1000 {
                out.write_all(&line).unwrap();
            }
            out.write_all(b"\r\nflood-done\r\n").unwrap();
            out.flush().unwrap();
        }
        // Starts a grandchild that writes a heartbeat, then waits for ever: closing the
        // session must end both.
        Some("grandchild") => {
            let file = &rest[1];
            let exe = std::env::current_exe().unwrap();
            // Left running on purpose: it must end with the session, not with this program.
            #[allow(clippy::zombie_processes)]
            let _grandchild = std::process::Command::new(exe)
                .args([
                    "stand_in",
                    "heartbeat",
                    file,
                    "--exact",
                    "--include-ignored",
                    "--quiet",
                ])
                .spawn()
                .unwrap();
            print!("started-grandchild\r\n");
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(600));
        }
        // A prompt, then the line typed after it, as it arrived.
        Some("prompt") => {
            print!("ready> ");
            std::io::stdout().flush().unwrap();
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).unwrap();
            print!("got:{}:end\r\n", line.trim_end());
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(5));
        }
        Some("heartbeat") => {
            let file = &rest[1];
            // Beats until it is ended: ten minutes at most.
            for beat in 0u64..6000 {
                std::fs::write(file, beat.to_string()).unwrap();
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        _ => {}
    }
}

/// The stand-in, as a local program.
fn stand_in_program(mode: &[&str]) -> LocalProgram {
    let mut args = vec!["stand_in".to_owned()];
    args.extend(mode.iter().map(|arg| (*arg).to_owned()));
    args.extend(["--exact", "--include-ignored", "--quiet", "--nocapture"].map(String::from));
    LocalProgram {
        name: "stand-in".into(),
        program: std::env::current_exe().unwrap().display().to_string(),
        args,
        env: Vec::new(),
        container: None,
    }
}

fn core() -> (Core, spelaionssh_testing::Folder) {
    let dir = spelaionssh_testing::folder();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    (core, dir)
}

/// A view in memory, acknowledging what it gets after `delay`.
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

/// How much a slow view draws between two of its pauses (SSH-202). Its pace is set in bytes,
/// not in batches: a batch is one read of the pseudo-terminal, and how much a read returns
/// depends on the system (about 4 KiB on Linux), so a pause after every batch made the same
/// flood slower wherever reads are smaller.
const DRAWN_PER_PAUSE: usize = 4096;

/// What [`read_until`] received.
struct Received {
    text: String,
    bytes: usize,
    batches: usize,
}

/// Attaches a view and reads until `wanted` arrives, acknowledging each batch as soon as it is
/// drawn. A slow view (`pause` not zero) pauses for `pause` for every [`DRAWN_PER_PAUSE`] bytes
/// it draws. It answers a cursor query as xterm.js does.
async fn read_until(core: &Core, session: SessionId, wanted: &str, pause: Duration) -> Received {
    let (sender, mut received) = mpsc::unbounded_channel();
    let view = core
        .attach(session, Arc::new(View { sender }))
        .expect("the session exists");
    let mut text = String::new();
    let mut bytes = 0usize;
    let mut batches = 0usize;
    // Drawn since the last pause.
    let mut drawn = 0usize;
    tokio::time::timeout(LIMIT, async {
        while let Some(batch) = received.recv().await {
            bytes += batch.bytes.len();
            batches += 1;
            // As xterm.js does: a terminal answers where its cursor is (ConPTY asks first).
            if batch.bytes.windows(4).any(|w| w == b"[6n") {
                core.write(session, b"[1;1R".to_vec(), InputOrigin::View(view));
            }
            // Only the new text, and the end of the old that `wanted` could start in, is looked
            // at: searching the whole text after every batch grows with the square of the
            // batches (SSH-202).
            let mut from = text.len().saturating_sub(wanted.len());
            while !text.is_char_boundary(from) {
                from -= 1;
            }
            text.push_str(&String::from_utf8_lossy(&batch.bytes));
            let arrived = text[from..].contains(wanted);
            if !pause.is_zero() {
                drawn += batch.bytes.len();
                let pauses = drawn / DRAWN_PER_PAUSE;
                drawn %= DRAWN_PER_PAUSE;
                if pauses > 0 {
                    let pauses = u32::try_from(pauses).expect("a batch is at most 256 KiB");
                    tokio::time::sleep(pause * pauses).await;
                }
            }
            core.acknowledge(view, batch.end());
            if arrived {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "no {wanted:?} in time; got {} bytes in {batches} batches",
            text.len()
        )
    });
    Received {
        text,
        bytes,
        batches,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_typed_as_the_prompt_appears_arrive_whole_and_in_order() {
    let (core, _dir) = core();
    let session = core
        .open_local(stand_in_program(&["prompt"]), SIZE)
        .expect("the stand-in starts");
    let (sender, mut received) = mpsc::unbounded_channel();
    let view = core
        .attach(session, Arc::new(View { sender }))
        .expect("the session exists");
    let mut text = String::new();
    let mut typed: Option<Instant> = None;
    tokio::time::timeout(LIMIT, async {
        while let Some(batch) = received.recv().await {
            // As xterm.js does: a terminal answers where its cursor is (ConPTY asks first).
            if batch.bytes.windows(4).any(|w| w == b"\x1b[6n") {
                core.write(session, b"\x1b[1;1R".to_vec(), InputOrigin::View(view));
            }
            text.push_str(&String::from_utf8_lossy(&batch.bytes));
            core.acknowledge(view, batch.end());
            // Typed the moment the prompt shows, key by key, as a terminal sends them: behind
            // ConPTY the first waits a moment after the prompt (SSH-214), and the others wait
            // behind it, never before it.
            if typed.is_none() && text.contains("ready> ") {
                typed = Some(Instant::now());
                for key in ["e", "c", "h", "o", " ", "4", "2", "\r"] {
                    core.write(session, key.as_bytes().to_vec(), InputOrigin::View(view));
                }
            }
            if text.contains(":end") {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no answer to the typed line in time: {text:?}"));
    assert!(
        text.contains("got:echo 42:end"),
        "the keys arrived as {text:?}"
    );
    // Held a moment at most, however slow the machine.
    let took = typed.expect("typed").elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
    core.close(session);
}

/// The state `session` stops in, once it is not connecting or connected.
async fn stopped(core: &Core, session: SessionId) -> SessionState {
    let mut events = core.subscribe();
    tokio::time::timeout(LIMIT, async {
        loop {
            let state = core
                .sessions()
                .into_iter()
                .find(|summary| summary.session == session)
                .map(|summary| summary.state);
            if let Some(state @ (SessionState::Disconnected { .. } | SessionState::Failed { .. })) =
                state
            {
                return state;
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), events.recv()).await;
        }
    })
    .await
    .expect("stopped in time")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_programs_output_and_exit_status_are_the_sessions() {
    let (core, _dir) = core();
    let session = core.open_local(stand_in_program(&["hello"]), SIZE).unwrap();
    let Received { text, .. } = read_until(&core, session, "hello-from-42", Duration::ZERO).await;
    assert!(text.contains("hello-from-42"));
    let summary = core
        .sessions()
        .into_iter()
        .find(|s| s.session == session)
        .unwrap();
    assert_eq!(summary.kind, spelaionssh_core::SessionKind::Local);
    assert_eq!(
        stopped(&core, session).await,
        SessionState::Disconnected {
            reason: DisconnectReason::Ended {
                exit_status: Some(3)
            }
        }
    );
    // Its connection log (SSH-156) tells what started and how it ended.
    let log: Vec<String> = core
        .session_log(session)
        .into_iter()
        .map(|line| line.text)
        .collect();
    assert!(
        log.first().is_some_and(|line| line.starts_with("starting ")
            && line.ends_with(" on this machine")),
        "{log:?}"
    );
    assert_eq!(
        log.last().map(String::as_str),
        Some("the session ended (exit status 3)"),
        "{log:?}"
    );
    // Reconnecting starts the program again.
    core.reconnect(session, Arc::new(spelaionssh_core::NonInteractive))
        .unwrap();
    let Received { text, .. } = read_until(&core, session, "hello-from-42", Duration::ZERO).await;
    assert!(text.matches("hello-from-42").count() >= 1);
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_is_not_on_this_machine_is_refused() {
    let (core, _dir) = core();
    let error = core
        .open_local(
            LocalProgram {
                name: "x".into(),
                program: "spelaion-no-such-program".into(),
                args: Vec::new(),
                env: Vec::new(),
                container: None,
            },
            SIZE,
        )
        .unwrap_err();
    assert!(error.to_string().contains("not on this machine"), "{error}");
    assert!(core.sessions().is_empty(), "no session for it");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_program_sees_a_resize() {
    let (core, _dir) = core();
    // The system's own way to print the terminal's size, from a list of arguments.
    let program = if cfg!(windows) {
        LocalProgram {
            name: "mode".into(),
            program: "mode".into(),
            args: vec!["con".into()],
            env: Vec::new(),
            container: None,
        }
    } else {
        LocalProgram {
            name: "stty".into(),
            program: "stty".into(),
            args: vec!["size".into()],
            env: Vec::new(),
            container: None,
        }
    };
    let size = TerminalSize {
        cols: 120,
        rows: 40,
    };
    let session = core.open_local(program, size).unwrap();
    let wanted = if cfg!(windows) { "120" } else { "40 120" };
    let Received { text, .. } = read_until(&core, session, wanted, Duration::ZERO).await;
    assert!(text.contains(wanted), "{text:?}");
    core.close(session);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_reaches_a_slow_view_whole() {
    let (core, _dir) = core();
    let session = core
        .open_local(stand_in_program(&["flood", "3000000"]), SIZE)
        .unwrap();
    let started = Instant::now();
    let Received {
        text,
        bytes,
        batches,
    } = read_until(&core, session, "flood-done", Duration::from_millis(2)).await;
    let xs = text.bytes().filter(|byte| *byte == b'x').count();
    // Written to the process's own stderr, which the test harness does not capture, so every
    // CI log has the figure, a green run's too (SSH-202).
    writeln!(
        std::io::stderr(),
        "flood: {bytes} bytes in {batches} batches in {:?}",
        started.elapsed()
    )
    .unwrap();
    assert!(xs >= 3_000_000, "every byte of it: {xs}");
    core.close(session);
}

/// No view is attached: on Windows ConPTY waits for its cursor query to be answered before it
/// sends anything, so the program's output arrives only if the session answered it itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_with_no_view_gets_past_the_cursor_query() {
    let (core, _dir) = core();
    let session = core.open_local(stand_in_program(&["hello"]), SIZE).unwrap();
    // The program runs and ends with no view ever attached.
    let state = stopped(&core, session).await;
    assert!(
        matches!(
            state,
            SessionState::Disconnected {
                reason: DisconnectReason::Ended { .. }
            }
        ),
        "{state:?}"
    );
    // A view attached now gets what it wrote, from the session's recent output.
    let Received { text, .. } = read_until(&core, session, "hello-from-42", Duration::ZERO).await;
    assert!(text.contains("hello-from-42"));
    core.close(session);
}

/// Closing the session ends the program and what it started: the grandchild's heartbeat stops.
#[tokio::test(flavor = "multi_thread")]
async fn closing_the_session_leaves_no_process_behind() {
    let (core, dir) = core();
    let beat: PathBuf = dir.path().join("heartbeat");
    let session = core
        .open_local(
            stand_in_program(&["grandchild", &beat.display().to_string()]),
            SIZE,
        )
        .unwrap();
    read_until(&core, session, "started-grandchild", Duration::ZERO).await;
    // The grandchild beats.
    let alive = until_beats(&beat, true).await;
    assert!(alive, "the grandchild started");
    core.close(session);
    let gone = tokio::time::timeout(LIMIT, async {
        loop {
            if core.sessions().iter().all(|s| s.session != session) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    assert!(gone.is_ok(), "the session was removed");
    assert!(
        until_beats(&beat, false).await,
        "the grandchild still beats after the close"
    );
}

/// Waits until `file` changes (`alive`) or stops changing for a second (`!alive`).
async fn until_beats(file: &Path, alive: bool) -> bool {
    let read = || std::fs::read_to_string(file).ok();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut last = read();
    let mut since = Instant::now();
    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let now = read();
        if now != last {
            if alive && last.is_some() {
                return true;
            }
            last = now;
            since = Instant::now();
        } else if !alive && since.elapsed() > Duration::from_secs(1) {
            return true;
        }
    }
    false
}
