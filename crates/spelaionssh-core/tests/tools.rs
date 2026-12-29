//! External tools (SSH-127, ADR-018) against testing/docker: a server behind both bastions
//! opened in a tool of the person's, which reaches the server's port through a forward on
//! `127.0.0.1`; the forward is gone once the program ends. Without testing/docker's variables
//! the test says it was skipped, and skipped is not tested.
//!
//! The stand-in program is this test binary itself, run with an exact filter that runs only
//! [`stand_in_tool`]: it connects to the host and port it is given and writes what it read.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::forwards::ForwardState;
use spelaionssh_core::tools::{StartToolError, ToolState};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The stand-in tool: run only through the tool test's arguments (`stand_in_tool <host>
/// <port> <out>`), never on its own.
#[test]
#[ignore = "the stand-in program of the tool test, run by it"]
fn stand_in_tool() {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|arg| arg == "stand_in_tool") else {
        return;
    };
    let (Some(host), Some(port), Some(out)) =
        (args.get(at + 1), args.get(at + 2), args.get(at + 3))
    else {
        return;
    };
    let Ok(port) = port.parse::<u16>() else {
        return;
    };
    let mut stream = std::net::TcpStream::connect((host.as_str(), port)).expect("the forward");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut banner = [0u8; 64];
    let n = stream.read(&mut banner).expect("the server's banner");
    std::fs::write(out, &banner[..n]).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_reaches_a_server_behind_two_hops_through_a_forward_gone_when_it_ends() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let key = keys.join("id_ed25519");
    let (host, port) = bastion.rsplit_once(':').unwrap();
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    write(
        dir.path(),
        "tunnels/route.toml",
        &format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
             auth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\n\
             port = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
            user = env::SSH_USER,
            key = key.display(),
        ),
    );
    // A server that opens in the tool: no user, no SSH asked of it.
    write(
        dir.path(),
        "servers/target.toml",
        "schema_version = 1\nhost = \"target\"\ntunnel = \"route\"\n\n[[tools]]\nname = \"probe\"\n\
         port = 22\nopen = true\n\n[[tools]]\nname = \"elsewhere\"\nport = 22\n\n\
         [[tools]]\nname = \"missing-program\"\nport = 22\n",
    );
    // The person's tools: the stand-in, and one whose program is not on this machine.
    let out = dir.path().join("banner.txt");
    let program = std::env::current_exe().unwrap();
    write(
        dir.path(),
        "ssh/tools.toml",
        &format!(
            "schema_version = 1\n\n[[tool]]\nname = \"probe\"\nprogram = '{}'\nargs = \
             [\"stand_in_tool\", \"{{host}}\", \"{{port}}\", '{}', \"--exact\", \
             \"--include-ignored\", \"--quiet\"]\n\n[[tool]]\nname = \"missing-program\"\n\
             program = \"spelaion-no-such-program\"\n",
            program.display(),
            out.display()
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
    let target = ConnectionKey::personal(ConnectionId::new("target"));

    // Not set up, and no program: refused before anything starts, saying so.
    let error = core
        .start_tool(&target, "elsewhere", Arc::new(NonInteractive))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, StartToolError::NotSetUp { name } if name == "elsewhere"),
        "{error}"
    );
    assert!(error.to_string().contains("not set up"), "{error}");
    let error = core
        .start_tool(&target, "missing-program", Arc::new(NonInteractive))
        .await
        .unwrap_err();
    assert!(matches!(&error, StartToolError::Program(_)), "{error}");
    assert!(error.to_string().contains("not on this machine"), "{error}");
    let error = core
        .start_tool(&target, "absent", Arc::new(NonInteractive))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, StartToolError::NoTool { name, .. } if name == "absent"),
        "{error}"
    );
    assert!(error.to_string().contains("no tool `absent`"), "{error}");
    assert!(core.forwards().list().is_empty(), "nothing was opened");

    // The stand-in, through both bastions.
    let mut events = core.tools().subscribe();
    let id = core
        .start_tool(&target, "probe", Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    let mut forward_port = None;
    let ended = tokio::time::timeout(LIMIT, async {
        loop {
            if let Some(ToolState::Running {
                forward: Some(forward),
            }) = core.tools().state(id)
                && let Some(ForwardState::Listening { port }) = core.forwards().state(forward)
            {
                forward_port = Some(port);
            }
            match core.tools().state(id) {
                Some(ToolState::Ended { code }) => return code,
                Some(ToolState::Failed { message }) => panic!("{message}"),
                _ => {}
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), events.recv()).await;
        }
    })
    .await
    .expect("the tool ends in time");
    assert_eq!(ended, Some(0), "the stand-in ended well");
    let banner = std::fs::read_to_string(&out).expect("the stand-in wrote what it read");
    assert!(
        banner.starts_with("SSH-2.0-"),
        "the server's port, through the forward: {banner:?}"
    );

    // The forward is gone: listed as stopped, and nothing listens on its port.
    let forwards = core.forwards().list();
    assert_eq!(forwards.len(), 1, "{forwards:?}");
    assert_eq!(forwards[0].state, ForwardState::Stopped);
    let spelaionssh_core::forwards::Forward::Local {
        port,
        to_host,
        to_port,
    } = forwards[0].forward.clone()
    else {
        panic!("a local forward: {forwards:?}");
    };
    assert_eq!(
        (to_host.as_str(), to_port),
        ("target", 22),
        "to the server's port"
    );
    assert!(forward_port.is_none_or(|seen| seen == u32::from(port)));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err(),
        "nothing listens on {port} once the tool ended"
    );
}
