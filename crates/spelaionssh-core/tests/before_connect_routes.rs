//! The person's tool that runs before connecting (ADR-018, SSH-180) for the other ways a
//! server's route opens: the explorer, a forward, a terminal on a route already up, and a tool
//! started on the server. It runs before the route connects, once per connection of the route
//! (a route already up does not run it again), and a failing one stops the action with its
//! output where that action shows its error. Against testing/docker's target; without its
//! variables a test says it was skipped, and skipped is not tested (the external tool's needs
//! no server).
//!
//! The stand-in programs are this test binary itself, run with an exact filter that runs only
//! [`stand_in_routes`]: never a real program of the person's desktop.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::files::FilesError;
use spelaionssh_core::forwards::{Forward, ForwardId, ForwardState, Forwards};
use spelaionssh_core::tools::ToolState;
use spelaionssh_core::{
    Config, ConnectStage, ConnectionKey, Core, CoreEvent, KnownHosts, NonInteractive, SessionState,
    TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// The stand-in programs: run only through the tests' arguments (`stand_in_routes <mode>
/// <host> <out>`), never on its own. `ok` adds a line `ran <host>` to `out`, says so and ends
/// well; `fail` says why on its standard error and ends with status 4; `viewer` (the tool
/// started on the server) writes to `out` whether the before-connect tool's file was there.
#[test]
#[ignore = "the stand-in program of the before-connect route tests, run by them"]
fn stand_in_routes() {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|arg| arg == "stand_in_routes") else {
        return;
    };
    let (Some(mode), Some(host), Some(out)) =
        (args.get(at + 1), args.get(at + 2), args.get(at + 3))
    else {
        return;
    };
    match mode.as_str() {
        "ok" => {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(out)
                .unwrap();
            writeln!(file, "ran {host}").unwrap();
            println!("vpn is up for {host}");
            std::io::stdout().flush().unwrap();
            std::process::exit(0);
        }
        "fail" => {
            eprintln!("no route to the vpn");
            std::io::stderr().flush().unwrap();
            std::process::exit(4);
        }
        "viewer" => {
            // `host` is the before-connect tool's file here: whether it ran first.
            let ran_first = Path::new(host).exists();
            std::fs::write(out, if ran_first { "after" } else { "before" }).unwrap();
            std::process::exit(0);
        }
        _ => std::process::exit(9),
    }
}

/// The person's tools: `vpn` (adds a line to `out`), `broken` (fails), and `viewer`, which
/// writes to `seen` whether `out` was there when it started.
fn tools(personal: &Path, out: &Path, seen: &Path) {
    let program = std::env::current_exe().unwrap();
    let tool = |name: &str, mode: &str, host: &str, file: &Path| {
        format!(
            "\n[[tool]]\nname = \"{name}\"\nprogram = '{}'\nargs = [\"stand_in_routes\", \
             \"{mode}\", '{host}', '{}', \"--exact\", \"--include-ignored\", \"--quiet\", \
             \"--nocapture\"]\ntime_limit = 30\n",
            program.display(),
            file.display()
        )
    };
    let text = format!(
        "schema_version = 1\n{}{}{}",
        tool("vpn", "ok", "{host}", out),
        tool("broken", "fail", "{host}", out),
        tool("viewer", "viewer", &out.display().to_string(), seen),
    );
    write(personal, "ssh/tools.toml", &text);
}

/// The target as a server's file says it, with `extra`.
fn server(target: &str, keys: &Path, extra: &str) -> String {
    let (host, port) = target.rsplit_once(':').unwrap();
    format!(
        "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n\
         auth = [\"key\"]\nidentity_file = '{}'\n{extra}",
        env::SSH_USER,
        keys.join("id_ed25519").display()
    )
}

fn known_hosts(root: &Path, target: &str, keys: &Path) -> PathBuf {
    let (host, port) = target.rsplit_once(':').unwrap();
    let host_key =
        std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub")).unwrap();
    let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
    write(
        root,
        "known_hosts",
        &format!("[{host}]:{port} {}\n", typed.join(" ")),
    )
}

fn core(root: &Path, known: Option<PathBuf>) -> Core {
    Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: known,
            app_file: root.join("app_known_hosts"),
        },
    )
}

/// How many times the `vpn` stand-in ran.
fn runs(out: &Path) -> usize {
    std::fs::read_to_string(out)
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

/// Waits until forward `id` listens or fails.
async fn settled(forwards: &Forwards, id: ForwardId) -> ForwardState {
    let mut events = forwards.subscribe();
    tokio::time::timeout(LIMIT, async {
        loop {
            if let Some(state @ (ForwardState::Listening { .. } | ForwardState::Failed { .. })) =
                forwards.state(id)
            {
                return state;
            }
            events.recv().await;
        }
    })
    .await
    .expect("settled in time")
}

fn echo_forward() -> Forward {
    Forward::Local {
        port: 0,
        to_host: "127.0.0.1".into(),
        to_port: 7777,
    }
}

/// The explorer runs the tool before the route connects, and a forward on the route then up
/// does not run it again; once every use is gone and the route has closed, a new forward runs
/// it again before connecting.
#[tokio::test(flavor = "multi_thread")]
async fn the_explorer_and_a_forward_run_the_tool_once_per_connection_of_the_route() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let (out, seen) = (root.join("vpn.txt"), root.join("seen.txt"));
    tools(root, &out, &seen);
    write(
        root,
        "servers/vpned.toml",
        &server(&target, &keys, "before_connect = \"vpn\"\n"),
    );
    let core = core(root, Some(known_hosts(root, &target, &keys)));
    let key = ConnectionKey::personal(ConnectionId::new("vpned"));
    let (host, _) = target.rsplit_once(':').unwrap();

    let files = core
        .open_files(&key, Arc::new(NonInteractive))
        .await
        .expect("the explorer opens once the tool has run");
    assert_eq!(
        runs(&out),
        1,
        "the tool ran once, for the route's connection"
    );
    assert_eq!(
        std::fs::read_to_string(&out).unwrap().trim(),
        format!("ran {host}")
    );

    let forward = core
        .open_forward(&key, echo_forward(), Arc::new(NonInteractive))
        .await
        .expect("started");
    assert!(
        matches!(
            settled(core.forwards(), forward).await,
            ForwardState::Listening { .. }
        ),
        "the forward listens"
    );
    assert_eq!(runs(&out), 1, "a route already up does not run it again");

    // Every use gone: the route's connection closes with its last one.
    drop(files);
    core.forwards().stop(forward);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let again = core
        .open_forward(&key, echo_forward(), Arc::new(NonInteractive))
        .await
        .expect("started");
    assert!(matches!(
        settled(core.forwards(), again).await,
        ForwardState::Listening { .. }
    ));
    assert_eq!(runs(&out), 2, "a new connection of the route runs it again");
    core.forwards().stop(again);
}

/// A failing tool stops the explorer and a forward before anything connects, each with the
/// tool's output in the error it shows.
#[tokio::test(flavor = "multi_thread")]
async fn a_failing_tool_stops_the_explorer_and_a_forward_with_its_output() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let (out, seen) = (root.join("vpn.txt"), root.join("seen.txt"));
    tools(root, &out, &seen);
    write(
        root,
        "servers/broken.toml",
        &server(&target, &keys, "before_connect = \"broken\"\n"),
    );
    // No known_hosts: a connection that started would stop at the unknown host key, and say so.
    let core = core(root, None);
    let key = ConnectionKey::personal(ConnectionId::new("broken"));

    let Err(error) = core.open_files(&key, Arc::new(NonInteractive)).await else {
        panic!("the explorer does not open");
    };
    let FilesError::Unavailable(unreached) = &error else {
        panic!("unavailable: {error:?}");
    };
    // The window reads its kind and the tool's own words; the CLI and agents its English.
    assert!(
        matches!(
            unreached.kind(),
            spelaionssh_core::FailureKind::BeforeConnect {
                problem: spelaionssh_core::BeforeConnectProblem::Exited { code: 4 },
                ..
            }
        ),
        "{unreached:?}"
    );
    assert!(
        unreached
            .said()
            .is_some_and(|said| said.contains("no route to the vpn")),
        "{unreached:?}"
    );
    let message = unreached.to_string();
    assert!(message.contains("`broken`"), "{message}");
    assert!(message.contains("exit status 4"), "{message}");
    assert!(message.contains("no route to the vpn"), "{message}");
    assert!(
        !message.to_lowercase().contains("host key") && !message.contains("unknown"),
        "nothing connected: {message}"
    );

    let forward = core
        .open_forward(&key, echo_forward(), Arc::new(NonInteractive))
        .await
        .expect("started");
    let ForwardState::Failed { message } = settled(core.forwards(), forward).await else {
        panic!("the forward fails");
    };
    assert!(message.contains("exit status 4"), "{message}");
    assert!(message.contains("no route to the vpn"), "{message}");
}

/// A terminal opened while the explorer holds the route up connects without running the tool
/// again, and never shows its stage.
#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_on_a_route_already_up_does_not_run_the_tool_again() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let (out, seen) = (root.join("vpn.txt"), root.join("seen.txt"));
    tools(root, &out, &seen);
    write(
        root,
        "servers/vpned.toml",
        &server(&target, &keys, "before_connect = \"vpn\"\n"),
    );
    let core = core(root, Some(known_hosts(root, &target, &keys)));
    let key = ConnectionKey::personal(ConnectionId::new("vpned"));

    let files = core
        .open_files(&key, Arc::new(NonInteractive))
        .await
        .expect("the explorer opens");
    assert_eq!(runs(&out), 1);

    let mut events = core.subscribe();
    let session = core
        .open(
            &key,
            TerminalSize { cols: 80, rows: 24 },
            Arc::new(NonInteractive),
        )
        .await
        .expect("it resolves");
    let mut states = Vec::new();
    tokio::time::timeout(LIMIT, async {
        loop {
            let Some(CoreEvent::SessionChanged { session: id, state }) = events.recv().await else {
                continue;
            };
            if id != session {
                continue;
            }
            states.push(state.clone());
            match state {
                SessionState::Connected => return,
                SessionState::Failed { failure } => panic!("failed: {}", failure.message),
                _ => {}
            }
        }
    })
    .await
    .expect("connected in time");
    assert!(
        !states.iter().any(|state| matches!(
            state,
            SessionState::Connecting {
                stage: ConnectStage::BeforeConnect { .. }
            }
        )),
        "{states:?}"
    );
    assert_eq!(runs(&out), 1, "the route was up: not run again");
    core.close(session);
    drop(files);
}

/// A tool started on such a server (here straight, with no hops) runs the before-connect tool
/// first; a failing one stops it with its output, and its program never starts. Needs no
/// server: the stand-in viewer only records.
#[tokio::test(flavor = "multi_thread")]
async fn a_tool_started_on_the_server_runs_it_first_and_a_failing_one_stops_it() {
    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let (out, seen) = (root.join("vpn.txt"), root.join("seen.txt"));
    tools(root, &out, &seen);
    for (id, before) in [("lab", "vpn"), ("down", "broken")] {
        write(
            root,
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"lab.example\"\nbefore_connect = \"{before}\"\n\n\
                 [[tools]]\nname = \"viewer\"\nport = 5900\nopen = true\n"
            ),
        );
    }
    let core = core(root, None);
    let ended = |id| {
        let core = &core;
        async move {
            tokio::time::timeout(LIMIT, async {
                loop {
                    match core.tools().state(id) {
                        Some(state @ (ToolState::Ended { .. } | ToolState::Failed { .. })) => {
                            return state;
                        }
                        _ => tokio::time::sleep(Duration::from_millis(50)).await,
                    }
                }
            })
            .await
            .expect("ended in time")
        }
    };

    let id = core
        .start_tool(
            &ConnectionKey::personal(ConnectionId::new("lab")),
            "viewer",
            Arc::new(NonInteractive),
        )
        .await
        .expect("started");
    assert_eq!(ended(id).await, ToolState::Ended { code: Some(0) });
    assert_eq!(runs(&out), 1, "the before-connect tool ran");
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "after",
        "the viewer started only once it had ended"
    );

    std::fs::remove_file(&seen).unwrap();
    let id = core
        .start_tool(
            &ConnectionKey::personal(ConnectionId::new("down")),
            "viewer",
            Arc::new(NonInteractive),
        )
        .await
        .expect("started");
    let ToolState::Failed { message } = ended(id).await else {
        panic!("the tool fails");
    };
    assert!(message.contains("exit status 4"), "{message}");
    assert!(message.contains("no route to the vpn"), "{message}");
    assert!(!seen.exists(), "the viewer never started");
}
