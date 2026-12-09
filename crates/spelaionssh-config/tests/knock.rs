//! Port knocking (ROUTE-7): `knock` and `knock_pause_ms` in a server's file or a folder's,
//! resolved into the connection's `PortKnock`.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, Knock, KnockProtocol, PortKnock, ResolveError,
    ResolvedConnection,
};

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn resolve(config: &Config, id: &str) -> Result<ResolvedConnection, ResolveError> {
    config.resolve_with(&ConnectionKey::personal(ConnectionId::new(id)), &|_| None)
}

fn invalid_message(error: ResolveError) -> String {
    match error {
        ResolveError::Invalid { problem, .. } => problem.to_string(),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

const fn tcp(port: u16) -> Knock {
    Knock {
        port,
        protocol: KnockProtocol::Tcp,
    }
}

const fn udp(port: u16) -> Knock {
    Knock {
        port,
        protocol: KnockProtocol::Udp,
    }
}

#[test]
fn a_sequence_resolves_in_order_tcp_by_default() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/gated.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nknock = [{ port = 7000 }, { port = 8000, protocol = \"udp\" }, { port = 9000, protocol = \"tcp\" }]\n",
    );
    write(
        dir.path(),
        "servers/paused.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nknock = [{ port = 7000 }]\nknock_pause_ms = 0\n",
    );
    write(
        dir.path(),
        "servers/plain.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nknock_pause_ms = 500\n",
    );
    // A Telnet device knocks too: its first address is itself.
    write(
        dir.path(),
        "servers/switch.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.1\"\nknock = [{ port = 1234, protocol = \"udp\" }]\n",
    );
    let config = Config::load(dir.path(), &[]);
    assert_eq!(
        resolve(&config, "gated").unwrap().knock,
        Some(PortKnock {
            knocks: vec![tcp(7000), udp(8000), tcp(9000)],
            pause_ms: PortKnock::DEFAULT_PAUSE_MS,
        })
    );
    assert_eq!(
        resolve(&config, "paused").unwrap().knock.unwrap().pause_ms,
        0
    );
    // A pause with no ports knocks nothing.
    assert_eq!(resolve(&config, "plain").unwrap().knock, None);
    assert_eq!(
        resolve(&config, "switch").unwrap().knock.unwrap().knocks,
        [udp(1234)]
    );
}

#[test]
fn a_folder_gives_the_sequence_and_an_empty_list_takes_it_away() {
    let dir = tempfile::tempdir().unwrap();
    let folder = write(
        dir.path(),
        "servers/dmz/_folder.toml",
        "schema_version = 1\nuser = \"u\"\nknock = [{ port = 7000 }, { port = 7001 }]\nknock_pause_ms = 50\n",
    );
    write(
        dir.path(),
        "servers/dmz/web.toml",
        "schema_version = 1\nhost = \"web\"\n",
    );
    write(
        dir.path(),
        "servers/dmz/open.toml",
        "schema_version = 1\nhost = \"open\"\nknock = []\n",
    );
    write(
        dir.path(),
        "servers/dmz/other.toml",
        "schema_version = 1\nhost = \"other\"\nknock = [{ port = 9 }]\n",
    );
    let config = Config::load(dir.path(), &[]);
    let web = resolve(&config, "dmz/web").unwrap().knock.unwrap();
    assert_eq!(web.knocks, [tcp(7000), tcp(7001)]);
    assert_eq!(web.pause_ms, 50);
    assert_eq!(resolve(&config, "dmz/open").unwrap().knock, None);
    // A list replaces whole; the pause is still the folder's.
    let other = resolve(&config, "dmz/other").unwrap().knock.unwrap();
    assert_eq!(
        (other.knocks.as_slice(), other.pause_ms),
        (&[tcp(9)][..], 50)
    );
    let inherited = config
        .inherited(&ConnectionKey::personal(ConnectionId::new("dmz/web")))
        .unwrap();
    assert_eq!(
        inherited.origin(&spelaionssh_config::Field::Knock),
        Some(folder.as_path())
    );
}

#[test]
fn a_sequence_that_cannot_be_knocked_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let folder = write(
        dir.path(),
        "servers/lab/_folder.toml",
        "schema_version = 1\nknock_pause_ms = 10001\n",
    );
    write(
        dir.path(),
        "servers/lab/web.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nknock = [{ port = 7000 }, { port = 0 }]\n",
    );
    let config = Config::load(dir.path(), &[]);
    let message = invalid_message(resolve(&config, "lab/web").unwrap_err());
    assert!(message.contains("`knock` has a port 0"), "{message}");
    assert!(
        message.contains(&format!(
            "`knock_pause_ms` is at most 10000 (ten seconds) (from {})",
            folder.display()
        )),
        "{message}"
    );

    // What the file cannot say at all: an unknown field of a step, an unknown protocol.
    for (id, line) in [
        ("field", "knock = [{ port = 7000, delay = 5 }]"),
        ("protocol", "knock = [{ port = 7000, protocol = \"icmp\" }]"),
        ("no-port", "knock = [{ protocol = \"udp\" }]"),
        ("range", "knock = [{ port = 70000 }]"),
    ] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!("schema_version = 1\nhost = \"h\"\n{line}\n"),
        );
    }
    let config = Config::load(dir.path(), &[]);
    let problems = config.problems();
    for id in ["field", "protocol", "no-port", "range"] {
        let problem = problems
            .iter()
            .find(|problem| problem.file.ends_with(format!("{id}.toml")))
            .unwrap_or_else(|| panic!("{id}: {problems:?}"));
        assert_eq!(problem.line, Some(3), "{id}: {problem}");
    }
}
