//! The personal folder loaded, listed and resolved: `Config` as the core and the window use it.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    AgentAccess, AuthMethod, Config, ConnectionId, ConnectionKey, FolderRoot, Listing,
    NetworkOptions, ProblemKind, Protocol, ResolveError, ResolvedEndpoint, ResolvedHop,
    ResolvedRoute, ServerFile, SessionOptions, TerminalOptions,
};

use passwords::Saved;

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn invalid_message(error: ResolveError) -> String {
    match error {
        ResolveError::Invalid { problem, .. } => problem.to_string(),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn every_server_file_is_listed_by_its_id_and_a_broken_one_beside_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "servers/web.toml",
        "schema_version = 1\nhost = \"web\"\n",
    );
    write(
        root,
        "servers/prod/db-1.toml",
        "schema_version = 1\nname = \"Database 1\"\nhost = \"db-1\"\ntags = [\"db\"]\nenv = \"prod\"\n",
    );
    write(
        root,
        "servers/lab/switch.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.1\"\n",
    );
    // Not servers: a folder file, other files, hidden folders.
    write(
        root,
        "servers/_folder.toml",
        "schema_version = 1\nname = \"All\"\n",
    );
    // A broken folder file is a problem of its own.
    let broken_folder = write(root, "servers/prod/_folder.toml", "anything");
    write(root, "servers/notes.md", "# notes");
    write(
        root,
        "servers/.git/x.toml",
        "schema_version = 1\nhost = \"no\"\n",
    );
    // Broken: shown with its problem, and the rest still loads.
    let broken = write(
        root,
        "servers/prod/broken.toml",
        "schema_version = 1\nhost = \"x\"\nhots = \"typo\"\n",
    );
    let newer = write(
        root,
        "servers/newer.toml",
        "schema_version = 7\nhost = \"x\"\n",
    );

    let config = Config::load(root, &[]);
    let listed = config.list();
    let ids: Vec<&str> = listed.iter().map(|s| s.key.id.as_str()).collect();
    assert_eq!(
        ids,
        ["lab/switch", "newer", "prod/broken", "prod/db-1", "web"]
    );
    assert!(listed.iter().all(|s| s.key.folder.is_none()));

    let by_id = |id: &str| listed.iter().find(|s| s.key.id.as_str() == id).unwrap();
    match &by_id("prod/db-1").listing {
        Listing::Server(server) => {
            assert_eq!(server.name, "Database 1");
            assert_eq!(server.tags, ["db"]);
            assert_eq!(server.env.as_deref(), Some("prod"));
            assert_eq!(server.protocol, Protocol::Ssh);
        }
        Listing::Broken(problem) => panic!("{problem}"),
        Listing::Unreachable { .. } => panic!("a personal server is never unreachable"),
    }
    match &by_id("web").listing {
        // With no `name`, the file's name.
        Listing::Server(server) => assert_eq!(server.name, "web"),
        Listing::Broken(problem) => panic!("{problem}"),
        Listing::Unreachable { .. } => panic!("a personal server is never unreachable"),
    }
    match &by_id("lab/switch").listing {
        Listing::Server(server) => assert_eq!(server.protocol, Protocol::Telnet),
        Listing::Broken(problem) => panic!("{problem}"),
        Listing::Unreachable { .. } => panic!("a personal server is never unreachable"),
    }
    match &by_id("prod/broken").listing {
        Listing::Broken(problem) => {
            assert_eq!(problem.file, broken);
            assert_eq!(problem.line, Some(3));
            assert_eq!(problem.kind, ProblemKind::Invalid);
        }
        Listing::Server(_) | Listing::Unreachable { .. } => panic!("a broken file loaded"),
    }
    match &by_id("newer").listing {
        Listing::Broken(problem) => {
            assert_eq!(problem.file, newer);
            assert_eq!(problem.kind, ProblemKind::NewerVersion { found: 7 });
        }
        Listing::Server(_) | Listing::Unreachable { .. } => panic!("a newer file loaded"),
    }
    let problems = config.problems();
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems.iter().any(|problem| problem.file == broken_folder));
    assert!(config.server(&personal("prod/broken")).is_none());
    assert_eq!(config.server(&personal("web")).unwrap().host, "web");
}

#[test]
fn a_personal_folder_with_no_servers_lists_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::load(&dir.path().join("does-not-exist"), &[]);
    assert!(config.list().is_empty());
    assert!(config.problems().is_empty());
}

#[test]
fn the_smallest_ssh_server_resolves_with_every_default() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/lab/web.toml",
        "schema_version = 1\nhost = \"web.lab\"\nuser = \"ana\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = config.resolve(&personal("lab/web")).unwrap();
    assert_eq!(resolved.key, personal("lab/web"));
    assert_eq!(resolved.name, "web");
    assert_eq!(
        resolved.endpoint,
        ResolvedEndpoint::Ssh {
            server: ResolvedHop {
                host: "web.lab".into(),
                port: 22,
                user: "ana".into(),
                auth: vec![AuthMethod::Agent],
                identity_file: None,
                password: None,
                command: None,
                certificate: None,
            }
        }
    );
    assert_eq!(resolved.route, ResolvedRoute::default());
    assert_eq!(resolved.environment, None);
    assert!(!resolved.guarded());
    assert_eq!(resolved.terminal, TerminalOptions::default());
    assert_eq!(resolved.session, SessionOptions::default());
    assert_eq!(resolved.network, NetworkOptions::default());
    assert_eq!(resolved.agent_access, AgentAccess::default());
}

#[test]
fn every_field_of_an_ssh_server_reaches_the_resolved_connection() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/web-2.toml",
        r#"schema_version = 1
name = "Web 2 (deploy account)"
description = "For people"
tags = ["web"]
host = " web-2.prod.internal "
port = 2222
user = "deploy"
auth = ["key", "keyboard-interactive"]
identity_file = "/keys/deploy_ed25519"
tunnel = ""
keepalive_interval = 0
keepalive_count = 0
connect_timeout = 40

[terminal]
type = "vt220"
encoding = "iso-8859-15"

[session]
command = "sudo -iu app"
env = { LANG = "C.UTF-8", TZ = "UTC", A = "1" }
agent_forwarding = true
x11 = true
"#,
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = config.resolve(&personal("web-2")).unwrap();
    assert_eq!(resolved.name, "Web 2 (deploy account)");
    assert_eq!(
        resolved.endpoint,
        ResolvedEndpoint::Ssh {
            server: ResolvedHop {
                host: "web-2.prod.internal".into(),
                port: 2222,
                user: "deploy".into(),
                auth: vec![AuthMethod::Key, AuthMethod::KeyboardInteractive],
                identity_file: Some(PathBuf::from("/keys/deploy_ed25519")),
                password: None,
                command: None,
                certificate: None,
            }
        }
    );
    // `tunnel = ""` is no profile.
    assert_eq!(resolved.route, ResolvedRoute::default());
    assert_eq!(
        resolved.terminal,
        TerminalOptions {
            term_type: "vt220".into(),
            encoding: "iso-8859-15".into(),
            scheme: None,
        }
    );
    assert_eq!(
        resolved.session,
        SessionOptions {
            command: Some("sudo -iu app".into()),
            start_directory: None,
            // In the file's order.
            env: vec![
                ("LANG".into(), "C.UTF-8".into()),
                ("TZ".into(), "UTC".into()),
                ("A".into(), "1".into()),
            ],
            agent_forwarding: true,
            x11: true,
            x11_display: None,
            login_commands: Vec::new(),
        }
    );
    assert_eq!(
        resolved.network,
        NetworkOptions {
            keepalive_interval: None,
            keepalive_count: 0,
            connect_timeout: 40,
        }
    );
}

#[test]
fn a_telnet_server_is_a_stream_to_port_23() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/network/core-switch.toml",
        "schema_version = 1\nname = \"Core switch\"\nprotocol = \"telnet\"\nhost = \"10.20.0.1\"\n\n[terminal]\nencoding = \"iso-8859-1\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let resolved = config.resolve(&personal("network/core-switch")).unwrap();
    assert_eq!(
        resolved.endpoint,
        ResolvedEndpoint::Telnet {
            host: "10.20.0.1".into(),
            port: 23,
        }
    );
    assert_eq!(resolved.terminal.encoding, "iso-8859-1");
}

#[test]
fn a_tilde_in_identity_file_is_the_home_folder() {
    let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/web.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nidentity_file = \"~/.ssh/id_ed25519\"\n",
    );
    let resolved = Config::load(dir.path(), &[])
        .resolve(&personal("web"))
        .unwrap();
    let ResolvedEndpoint::Ssh { server } = resolved.endpoint else {
        panic!("not SSH");
    };
    assert_eq!(
        server.identity_file,
        Some(PathBuf::from(home).join(".ssh/id_ed25519"))
    );
}

#[test]
fn resolve_refuses_in_its_order() {
    let dir = tempfile::tempdir().unwrap();
    let team = tempfile::tempdir().unwrap();
    write(
        team.path(),
        ".spelaion/servers/prod/web-1.toml",
        "schema_version = 1\nhost = \"web-1\"\nuser = \"ana\"\n",
    );
    write(
        dir.path(),
        "servers/broken.toml",
        "schema_version = 1\nhost = 5\n",
    );
    let folder = FolderRoot::new(team.path());
    let config = Config::load(dir.path(), std::slice::from_ref(&folder));

    // It exists.
    assert_eq!(
        config.resolve(&personal("missing")),
        Err(ResolveError::NotFound {
            key: personal("missing")
        })
    );
    // A team folder's server is listed, and not resolved until the folder is trusted.
    let team_key = ConnectionKey::in_folder(folder.clone(), ConnectionId::new("prod/web-1"));
    assert!(config.list().iter().any(|s| s.key == team_key));
    assert_eq!(
        config.resolve(&team_key),
        Err(ResolveError::Untrusted { folder })
    );
    // The same id in the personal folder is another connection.
    assert_eq!(
        config.resolve(&personal("prod/web-1")),
        Err(ResolveError::NotFound {
            key: personal("prod/web-1")
        })
    );
    // A file that does not load is not valid, with its problem.
    let message = invalid_message(config.resolve(&personal("broken")).unwrap_err());
    assert!(message.contains("broken.toml:2"), "{message}");
}

#[test]
fn what_is_not_read_yet_is_refused_never_used_in_part() {
    let dir = tempfile::tempdir().unwrap();
    // Variables are `tests/variables.rs`', environment types `tests/environment_types.rs`'.
    let cases = [
        (
            "tunnel",
            "host = \"h\"\nuser = \"u\"\ntunnel = \"bastion-eu\"\n",
            "there is no network profile of that name",
        ),
        (
            // A password typed where its reference goes: refused, and never repeated.
            "password",
            "host = \"h\"\nuser = \"u\"\nauth = [\"password\"]\npassword = { secret = \"hunter2\" }\n",
            "`password`: not a secret reference",
        ),
    ];
    for (id, body, _) in &cases {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!("schema_version = 1\n{body}"),
        );
    }
    let config = Config::load(dir.path(), &[]);
    for (id, _, expected) in cases {
        let message = invalid_message(config.resolve(&personal(id)).unwrap_err());
        assert!(message.contains(expected), "{id}: {message}");
        assert!(!message.contains("hunter2"), "{id}: {message}");
    }
}

#[test]
fn an_invalid_server_is_refused_with_every_reason() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        ("no-user", "host = \"h\"\n", vec!["needs a `user`"]),
        (
            "empty",
            "host = \" \"\nuser = \"\"\nport = 0\nauth = []\nconnect_timeout = 0\n[terminal]\ntype = \"\"\n[files]\nport = 0\nname_encoding = \" \"\n",
            vec![
                "`host` is empty",
                "`user` is empty",
                "`port` is 0",
                "`auth` lists no way",
                "`connect_timeout` is 0",
                "`terminal.type` is empty",
                "`files.port` is 0",
                "`files.name_encoding` is empty",
            ],
        ),
        (
            "telnet",
            "protocol = \"telnet\"\nhost = \"h\"\nuser = \"u\"\nauth = [\"agent\"]\npassword = { secret = \"prompt\" }\n[session]\ncommand = \"x\"\n[files]\nprotocol = \"scp\"\n",
            vec![
                "`user` is not for a Telnet",
                "`auth`",
                "`password`",
                "`[session]`",
                "`[files]` is not for a Telnet",
            ],
        ),
    ];
    for (id, body, _) in &cases {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!("schema_version = 1\n{body}"),
        );
    }
    let config = Config::load(dir.path(), &[]);
    for (id, _, expected) in cases {
        let message = invalid_message(config.resolve(&personal(id)).unwrap_err());
        assert!(message.contains(&format!("{id}.toml")), "{message}");
        for part in expected {
            assert!(message.contains(part), "{id}: {part} in {message}");
        }
    }
}

#[test]
fn a_saved_server_loads_and_resolves_as_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = ServerFile::new("router.lab");
    server.name = Some("Router".into());
    server.user = Some("admin".into());
    server.port = Some(2200);
    let id = ConnectionId::new("lab/router");
    let key = ConnectionKey::personal(id);
    Config::load(dir.path(), &[])
        .create_server(&key, &server, &mut Saved::default())
        .unwrap();
    let config = Config::load(dir.path(), &[]);
    assert_eq!(config.server(&key), Some(&server));
    let resolved = config.resolve(&key).unwrap();
    assert_eq!(resolved.name, "Router");
    let ResolvedEndpoint::Ssh { server } = resolved.endpoint else {
        panic!("not SSH");
    };
    assert_eq!((server.host.as_str(), server.port), ("router.lab", 2200));
}

#[test]
fn the_settings_keepalive_applies_to_a_server_that_sets_none() {
    let dir = tempfile::tempdir().unwrap();
    let plain = "schema_version = 1\nhost = \"web\"\nuser = \"deploy\"\n";
    write(dir.path(), "servers/plain.toml", plain);
    let own = format!("{plain}keepalive_interval = 40\n");
    write(dir.path(), "servers/own.toml", &own);
    let off = format!("{plain}keepalive_interval = 0\n");
    write(dir.path(), "servers/off.toml", &off);
    let interval = |config: &Config, id: &str| {
        config
            .resolve(&personal(id))
            .unwrap()
            .network
            .keepalive_interval
    };

    let config = Config::load(dir.path(), &[]).with_keepalive_interval(5);
    assert_eq!(interval(&config, "plain"), Some(5));
    assert_eq!(interval(&config, "own"), Some(40), "the server's own wins");
    assert_eq!(interval(&config, "off"), None, "and so does its 0");

    let none = Config::load(dir.path(), &[]).with_keepalive_interval(0);
    assert_eq!(
        interval(&none, "plain"),
        None,
        "0 in the settings sends none"
    );
    let untouched = Config::load(dir.path(), &[]);
    assert_eq!(
        interval(&untouched, "plain"),
        NetworkOptions::default().keepalive_interval
    );
}

/// SSH-72: the X display comes from the person's settings, and only a server whose files turn
/// X11 on gets it; a server's file can only turn forwarding on, never choose the display.
#[test]
fn the_x11_display_is_the_settings_and_only_for_a_server_with_x11() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/with.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n[session]\nx11 = true\n",
    );
    write(
        dir.path(),
        "servers/without.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    let config = Config::load(dir.path(), &[]).with_x11_display(" :1 ");
    let with = config.resolve(&personal("with")).unwrap();
    assert!(with.session.x11);
    assert_eq!(with.session.x11_display.as_deref(), Some(":1"));
    let without = config.resolve(&personal("without")).unwrap();
    assert_eq!(without.session.x11_display, None);
    let unset = Config::load(dir.path(), &[]).with_x11_display("  ");
    assert_eq!(
        unset
            .resolve(&personal("with"))
            .unwrap()
            .session
            .x11_display,
        None,
        "empty: the app's DISPLAY"
    );
}
