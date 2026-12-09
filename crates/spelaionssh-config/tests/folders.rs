//! Folders give defaults (`_folder.toml`, ADR-017): each inheritable field, an override at
//! each level, each merging rule, and which file a value came from.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    AuthMethod, Config, ConnectionId, ConnectionKey, Field, FolderListing, FolderRoot, Listing,
    ProblemKind, Protocol, ResolveError, ResolvedEndpoint,
};

/// Writes `relative` (with `/`) under `root`; the path returned has the system's separators,
/// as the files found by `Config::load` do.
fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = native(root, relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn native(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part))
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

/// The value at a dotted path (`terminal.type`, `session.env.K`) of a TOML document.
fn at<'a>(value: &'a toml::Value, field: &str) -> Option<&'a toml::Value> {
    field
        .split('.')
        .try_fold(value, |value, part| value.as_table()?.get(part))
}

/// Every field a folder may give a server, each written four ways: one per level, from
/// `servers/_folder.toml` down to the server's own file. The protocol stays SSH where a
/// value is only for SSH.
const INHERITABLE: &[(&str, [&str; 4])] = &[
    (
        "tags",
        [
            "tags = [\"a\"]",
            "tags = [\"b\", \"c\"]",
            "tags = []",
            "tags = [\"d\"]",
        ],
    ),
    (
        "protocol",
        [
            "protocol = \"telnet\"",
            "protocol = \"ssh\"",
            "protocol = \"telnet\"",
            "protocol = \"ssh\"",
        ],
    ),
    (
        "env",
        [
            "env = \"dev\"",
            "env = \"test\"",
            "env = \"prod\"",
            "env = \"staging\"",
        ],
    ),
    (
        "port",
        ["port = 2201", "port = 2202", "port = 2203", "port = 2204"],
    ),
    (
        "user",
        [
            "user = \"root-user\"",
            "user = \"a-user\"",
            "user = \"b-user\"",
            "user = \"own-user\"",
        ],
    ),
    (
        "auth",
        [
            "auth = [\"agent\"]",
            "auth = [\"key\", \"agent\"]",
            "auth = [\"password\"]",
            "auth = [\"keyboard-interactive\"]",
        ],
    ),
    (
        "identity_file",
        [
            "identity_file = \"/k/root\"",
            "identity_file = \"/k/a\"",
            "identity_file = \"/k/b\"",
            "identity_file = \"/k/own\"",
        ],
    ),
    (
        "password",
        [
            "password = { secret = \"keychain:directory\" }",
            "password = { secret = \"prompt\" }",
            "password = { secret = \"env:PASS\" }",
            "password = { secret = \"keychain\" }",
        ],
    ),
    (
        "tunnel",
        [
            "tunnel = \"bastion-eu\"",
            "tunnel = \"\"",
            "tunnel = \"bastion-us\"",
            "tunnel = \"\"",
        ],
    ),
    (
        "keepalive_interval",
        [
            "keepalive_interval = 10",
            "keepalive_interval = 0",
            "keepalive_interval = 30",
            "keepalive_interval = 40",
        ],
    ),
    (
        "keepalive_count",
        [
            "keepalive_count = 1",
            "keepalive_count = 2",
            "keepalive_count = 0",
            "keepalive_count = 4",
        ],
    ),
    (
        "connect_timeout",
        [
            "connect_timeout = 5",
            "connect_timeout = 6",
            "connect_timeout = 7",
            "connect_timeout = 8",
        ],
    ),
    (
        "knock",
        [
            "knock = [{ port = 7000 }]",
            "knock = [{ port = 7001, protocol = \"udp\" }, { port = 7002 }]",
            "knock = []",
            "knock = [{ port = 7003, protocol = \"tcp\" }]",
        ],
    ),
    (
        "knock_pause_ms",
        [
            "knock_pause_ms = 100",
            "knock_pause_ms = 0",
            "knock_pause_ms = 300",
            "knock_pause_ms = 400",
        ],
    ),
    (
        "terminal.type",
        [
            "[terminal]\ntype = \"vt100\"",
            "[terminal]\ntype = \"vt220\"",
            "[terminal]\ntype = \"xterm\"",
            "[terminal]\ntype = \"linux\"",
        ],
    ),
    (
        "terminal.encoding",
        [
            "[terminal]\nencoding = \"iso-8859-1\"",
            "[terminal]\nencoding = \"cp437\"",
            "[terminal]\nencoding = \"utf-8\"",
            "[terminal]\nencoding = \"koi8-r\"",
        ],
    ),
    (
        "session.command",
        [
            "[session]\ncommand = \"root\"",
            "[session]\ncommand = \"a\"",
            "[session]\ncommand = \"b\"",
            "[session]\ncommand = \"own\"",
        ],
    ),
    (
        "session.start_directory",
        [
            "[session]
start_directory = \"/root\"",
            "[session]
start_directory = \"a\"",
            "[session]
start_directory = \"~/b\"",
            "[session]
start_directory = \"own dir\"",
        ],
    ),
    (
        "session.env.K",
        [
            "[session]\nenv = { K = \"root\" }",
            "[session]\nenv = { K = \"a\" }",
            "[session]\nenv = { K = \"b\" }",
            "[session]\nenv = { K = \"own\" }",
        ],
    ),
    (
        "session.agent_forwarding",
        [
            "[session]\nagent_forwarding = true",
            "[session]\nagent_forwarding = false",
            "[session]\nagent_forwarding = true",
            "[session]\nagent_forwarding = false",
        ],
    ),
    (
        "session.x11",
        [
            "[session]\nx11 = false",
            "[session]\nx11 = true",
            "[session]\nx11 = false",
            "[session]\nx11 = true",
        ],
    ),
    (
        "files.protocol",
        [
            "[files]\nprotocol = \"scp\"",
            "[files]\nprotocol = \"sftp\"",
            "[files]\nprotocol = \"scp\"",
            "[files]\nprotocol = \"sftp\"",
        ],
    ),
    (
        "files.port",
        [
            "[files]\nport = 2201",
            "[files]\nport = 2202",
            "[files]\nport = 2203",
            "[files]\nport = 2204",
        ],
    ),
    (
        "files.name_encoding",
        [
            "[files]\nname_encoding = \"iso-8859-1\"",
            "[files]\nname_encoding = \"windows-1252\"",
            "[files]\nname_encoding = \"utf-8\"",
            "[files]\nname_encoding = \"shift_jis\"",
        ],
    ),
];

const LEVELS: [&str; 4] = [
    "servers/_folder.toml",
    "servers/a/_folder.toml",
    "servers/a/b/_folder.toml",
    "servers/a/b/s.toml",
];

fn field_named(name: &str) -> Field {
    match name {
        "tags" => Field::Tags,
        "protocol" => Field::Protocol,
        "env" => Field::Env,
        "port" => Field::Port,
        "user" => Field::User,
        "auth" => Field::Auth,
        "identity_file" => Field::IdentityFile,
        "password" => Field::Password,
        "tunnel" => Field::Tunnel,
        "keepalive_interval" => Field::KeepaliveInterval,
        "keepalive_count" => Field::KeepaliveCount,
        "connect_timeout" => Field::ConnectTimeout,
        "knock" => Field::Knock,
        "knock_pause_ms" => Field::KnockPauseMs,
        "terminal.type" => Field::TerminalType,
        "terminal.encoding" => Field::TerminalEncoding,
        "session.command" => Field::SessionCommand,
        "session.start_directory" => Field::SessionStartDirectory,
        "session.env.K" => Field::SessionEnv("K".into()),
        "session.agent_forwarding" => Field::SessionAgentForwarding,
        "session.x11" => Field::SessionX11,
        "files.protocol" => Field::FilesProtocol,
        "files.port" => Field::FilesPort,
        "files.name_encoding" => Field::FilesNameEncoding,
        other => panic!("{other}"),
    }
}

/// Writes the four levels, `lines[i]` added to level `i` when given.
fn tree(root: &Path, lines: [Option<&str>; 4]) {
    for (level, (file, line)) in LEVELS.iter().zip(lines).enumerate() {
        let mut text = String::from("schema_version = 1\n");
        if level == 3 {
            text.push_str("host = \"s.example\"\n");
        }
        if let Some(line) = line {
            text.push_str(line);
            text.push('\n');
        }
        write(root, file, &text);
    }
}

#[test]
fn every_inheritable_field_comes_from_the_nearest_level_that_says_it() {
    for (name, values) in INHERITABLE {
        let field = field_named(name);
        assert_eq!(field.to_string(), *name);
        assert!(field.inherited(), "{name}");
        // The nearest level that says the field is level `nearest`; those above say it too,
        // with other values, and lose.
        for nearest in 0..4 {
            let dir = tempfile::tempdir().unwrap();
            let lines: [Option<&str>; 4] =
                std::array::from_fn(|level| (level <= nearest).then_some(values[level]));
            tree(dir.path(), lines);
            let config = Config::load(dir.path(), &[]);
            assert!(config.problems().is_empty(), "{:?}", config.problems());
            let inherited = config.inherited(&personal("a/b/s")).unwrap();
            assert_eq!(
                inherited.origin(&field),
                Some(dir.path().join(LEVELS[nearest]).as_path()),
                "{name} set down to level {nearest}"
            );
            assert_eq!(inherited.is_inherited(&field), nearest < 3, "{name}");
            let merged = toml::Value::try_from(inherited.server()).unwrap();
            let expected: toml::Value = toml::from_str(values[nearest]).unwrap();
            assert_eq!(
                at(&merged, name),
                at(&expected, name),
                "{name} set down to level {nearest}"
            );
        }
        // And said nowhere, it has no origin: its default applies.
        let dir = tempfile::tempdir().unwrap();
        tree(dir.path(), [None; 4]);
        let inherited = Config::load(dir.path(), &[])
            .inherited(&personal("a/b/s"))
            .unwrap();
        assert_eq!(inherited.origin(&field), None, "{name}");
        assert_eq!(
            at(&toml::Value::try_from(inherited.server()).unwrap(), name),
            None
        );
    }
}

#[test]
fn a_folder_between_others_overrides_only_what_it_says() {
    // Root says user and port; the middle folder says only port; the server says nothing.
    let dir = tempfile::tempdir().unwrap();
    tree(
        dir.path(),
        [
            Some("user = \"root-user\"\nport = 2201"),
            Some("port = 2202"),
            None,
            None,
        ],
    );
    let config = Config::load(dir.path(), &[]);
    let inherited = config.inherited(&personal("a/b/s")).unwrap();
    assert_eq!(inherited.server().user.as_deref(), Some("root-user"));
    assert_eq!(inherited.server().port, Some(2202));
    assert_eq!(
        inherited.origin(&Field::User),
        Some(dir.path().join(LEVELS[0]).as_path())
    );
    assert_eq!(
        inherited.origin(&Field::Port),
        Some(dir.path().join(LEVELS[1]).as_path())
    );
    assert_eq!(
        inherited.origin(&Field::Host),
        Some(dir.path().join(LEVELS[3]).as_path())
    );
}

#[test]
fn a_list_replaces_whole() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/_folder.toml",
        "schema_version = 1\nauth = [\"agent\", \"password\"]\ntags = [\"web\", \"eu\"]\n",
    );
    write(
        dir.path(),
        "servers/s.toml",
        "schema_version = 1\nhost = \"h\"\nauth = [\"key\"]\ntags = []\n",
    );
    let inherited = Config::load(dir.path(), &[])
        .inherited(&personal("s"))
        .unwrap();
    assert_eq!(inherited.server().auth, Some(vec![AuthMethod::Key]));
    assert_eq!(inherited.server().tags, Some(vec![]));
}

#[test]
fn a_table_merges_field_by_field_and_session_env_variable_by_variable() {
    let dir = tempfile::tempdir().unwrap();
    let root = write(
        dir.path(),
        "servers/_folder.toml",
        "schema_version = 1\n\n[terminal]\ntype = \"vt220\"\n\n[session]\ncommand = \"tmux\"\nenv = { A = \"1\", B = \"2\" }\nx11 = true\n",
    );
    let middle = write(
        dir.path(),
        "servers/p/_folder.toml",
        "schema_version = 1\n\n[session]\nenv = { C = \"3\", A = \"10\" }\n",
    );
    let own = write(
        dir.path(),
        "servers/p/s.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n\n[terminal]\nencoding = \"iso-8859-1\"\n\n[session]\nenv = { B = \"20\", D = \"4\" }\nagent_forwarding = true\n",
    );
    let config = Config::load(dir.path(), &[]);
    let inherited = config.inherited(&personal("p/s")).unwrap();
    let server = inherited.server();

    let terminal = server.terminal.as_ref().unwrap();
    assert_eq!(terminal.term_type.as_deref(), Some("vt220"));
    assert_eq!(terminal.encoding.as_deref(), Some("iso-8859-1"));
    assert_eq!(inherited.origin(&Field::TerminalType), Some(root.as_path()));
    assert_eq!(
        inherited.origin(&Field::TerminalEncoding),
        Some(own.as_path())
    );

    let session = server.session.as_ref().unwrap();
    assert_eq!(session.command.as_deref(), Some("tmux"));
    assert_eq!(session.x11, Some(true));
    assert_eq!(session.agent_forwarding, Some(true));
    // Each variable from the nearest file that sets it; in the order each first appears,
    // going down.
    let env: Vec<(&str, &str)> = session
        .env
        .as_ref()
        .unwrap()
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    assert_eq!(env, [("A", "10"), ("B", "20"), ("C", "3"), ("D", "4")]);
    let origin = |name: &str| inherited.origin(&Field::SessionEnv(name.into()));
    assert_eq!(origin("A"), Some(middle.as_path()));
    assert_eq!(origin("B"), Some(own.as_path()));
    assert_eq!(origin("C"), Some(middle.as_path()));
    assert_eq!(origin("D"), Some(own.as_path()));
    assert_eq!(origin("E"), None);

    // And they reach the resolved connection.
    let resolved = config.resolve(&personal("p/s")).unwrap();
    assert_eq!(resolved.files, spelaionssh_config::FileOptions::default());
    assert_eq!(resolved.terminal.term_type, "vt220");
    assert_eq!(resolved.terminal.encoding, "iso-8859-1");
    assert_eq!(resolved.session.command.as_deref(), Some("tmux"));
    assert!(resolved.session.x11 && resolved.session.agent_forwarding);
    assert_eq!(
        resolved.session.env,
        [("A", "10"), ("B", "20"), ("C", "3"), ("D", "4")]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
    );
}

#[test]
fn host_name_and_description_are_never_inherited() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\nname = \"Production\"\ndescription = \"Everything live\"\nuser = \"u\"\n",
    );
    write(
        dir.path(),
        "servers/prod/web-1.toml",
        "schema_version = 1\nhost = \"web-1\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let inherited = config.inherited(&personal("prod/web-1")).unwrap();
    assert_eq!(inherited.server().name, None);
    assert_eq!(inherited.server().description, None);
    assert_eq!(inherited.origin(&Field::Name), None);
    assert_eq!(inherited.origin(&Field::Description), None);
    let resolved = config.resolve(&personal("prod/web-1")).unwrap();
    // The file's name, not the folder's.
    assert_eq!(resolved.name, "web-1");

    // The folder's name and description are the folder's, for the tree.
    let folders = config.folders();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].path, "prod");
    assert_eq!(
        folders[0].listing,
        FolderListing::Folder {
            name: "Production".into(),
            description: Some("Everything live".into()),
        }
    );

    // A folder has no `host`: refused, with its line, and the servers below wait for it.
    let bad = write(
        dir.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\nname = \"Production\"\nhost = \"everything\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let problems = config.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].file, bad);
    assert_eq!(problems[0].line, Some(3));
    assert!(problems[0].message.contains("no `host`"), "{}", problems[0]);
    let message = invalid_message(config.resolve(&personal("prod/web-1")).unwrap_err());
    assert!(message.contains("_folder.toml"), "{message}");
}

#[test]
fn a_folder_without_a_name_is_named_after_its_directory() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "servers/_folder.toml", "schema_version = 1\n");
    write(
        dir.path(),
        "servers/lab/edge/_folder.toml",
        "schema_version = 1\n",
    );
    let folders = Config::load(dir.path(), &[]).folders();
    let names: Vec<(&str, &FolderListing)> = folders
        .iter()
        .map(|folder| (folder.path.as_str(), &folder.listing))
        .collect();
    assert_eq!(
        names,
        [
            (
                "",
                &FolderListing::Folder {
                    name: String::new(),
                    description: None
                }
            ),
            (
                "lab/edge",
                &FolderListing::Folder {
                    name: "edge".into(),
                    description: None
                }
            ),
        ]
    );
}

#[test]
fn an_empty_tunnel_is_no_profile_whatever_a_folder_says() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\ntunnel = \"bastion-eu\"\nuser = \"ana\"\n",
    );
    let own = write(
        dir.path(),
        "servers/prod/direct.toml",
        "schema_version = 1\nhost = \"direct\"\ntunnel = \"\"\n",
    );
    write(
        dir.path(),
        "servers/prod/through.toml",
        "schema_version = 1\nhost = \"through\"\n",
    );
    let config = Config::load(dir.path(), &[]);

    let inherited = config.inherited(&personal("prod/direct")).unwrap();
    assert_eq!(inherited.server().tunnel.as_deref(), Some(""));
    assert_eq!(inherited.origin(&Field::Tunnel), Some(own.as_path()));
    // Connects directly, with the folder's user.
    let resolved = config.resolve(&personal("prod/direct")).unwrap();
    assert!(resolved.route.hops.is_empty() && resolved.route.proxy.is_none());
    let ResolvedEndpoint::Ssh { server } = resolved.endpoint else {
        panic!("not SSH");
    };
    assert_eq!(server.user, "ana");

    // Without it, the folder's profile applies, and is refused until profiles are read: never
    // dropped to connect directly.
    let message = invalid_message(config.resolve(&personal("prod/through")).unwrap_err());
    assert!(
        message.contains("there is no network profile of that name"),
        "{message}"
    );
    assert!(message.contains("_folder.toml"), "{message}");
}

#[test]
fn a_problem_in_an_inherited_value_names_the_folder_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = write(
        dir.path(),
        "servers/lab/_folder.toml",
        "schema_version = 1\nuser = \" \"\nconnect_timeout = 0\n[terminal]\nencoding = \"\"\n",
    );
    let own = write(
        dir.path(),
        "servers/lab/s.toml",
        "schema_version = 1\nhost = \"h\"\nport = 0\n",
    );
    let config = Config::load(dir.path(), &[]);
    let message = invalid_message(config.resolve(&personal("lab/s")).unwrap_err());
    let from = format!("(from {})", folder.display());
    assert!(message.starts_with(&own.display().to_string()), "{message}");
    for part in [
        format!("`user` is empty {from}"),
        format!("`connect_timeout` is 0: it would never wait {from}"),
        format!("`terminal.encoding` is empty {from}"),
    ] {
        assert!(message.contains(&part), "{part} in {message}");
    }
    // The server's own mistake names no other file.
    assert!(message.contains("`port` is 0;"), "{message}");

    // A malformed variable inherited from a folder: the folder is named too.
    write(
        dir.path(),
        "servers/lab/_folder.toml",
        "schema_version = 1\nuser = \"${user.name\"\n",
    );
    write(
        dir.path(),
        "servers/lab/s.toml",
        "schema_version = 1\nhost = \"h\"\n",
    );
    let message = invalid_message(
        Config::load(dir.path(), &[])
            .resolve(&personal("lab/s"))
            .unwrap_err(),
    );
    assert!(
        message.contains("`user`: a `${` is not closed"),
        "{message}"
    );
    assert!(message.contains(&from), "{message}");
}

#[test]
fn a_folder_file_that_does_not_load_holds_back_every_server_below_it() {
    let dir = tempfile::tempdir().unwrap();
    // A guarded `env` lost to a typo would make a production server look like any other:
    // the servers below wait for the file instead.
    let broken = write(
        dir.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\nenv = \"prod\"\nenvv = \"typo\"\n",
    );
    let newer = write(
        dir.path(),
        "servers/lab/_folder.toml",
        "schema_version = 2\nuser = \"x\"\n",
    );
    write(
        dir.path(),
        "servers/prod/web-1.toml",
        "schema_version = 1\nhost = \"web-1\"\nuser = \"u\"\n",
    );
    write(
        dir.path(),
        "servers/lab/deep/s.toml",
        "schema_version = 1\nhost = \"s\"\nuser = \"u\"\n",
    );
    write(
        dir.path(),
        "servers/other.toml",
        "schema_version = 1\nhost = \"o\"\nuser = \"u\"\n",
    );
    let config = Config::load(dir.path(), &[]);

    let problems = config.problems();
    assert_eq!(problems.len(), 2, "{problems:?}");
    let broken_problem = problems.iter().find(|p| p.file == broken).unwrap();
    assert_eq!(broken_problem.line, Some(3));
    let newer_problem = problems.iter().find(|p| p.file == newer).unwrap();
    assert_eq!(newer_problem.kind, ProblemKind::NewerVersion { found: 2 });

    for (id, file) in [("prod/web-1", &broken), ("lab/deep/s", &newer)] {
        let message = invalid_message(config.resolve(&personal(id)).unwrap_err());
        assert!(message.contains(&file.display().to_string()), "{message}");
        let message = invalid_message(config.inherited(&personal(id)).unwrap_err());
        assert!(message.contains(&file.display().to_string()), "{message}");
    }
    // Still listed, as their own files say them; and a server elsewhere is not affected.
    let listed = config.list();
    assert_eq!(listed.len(), 3);
    assert!(
        listed
            .iter()
            .all(|summary| matches!(summary.listing, Listing::Server(_)))
    );
    assert!(config.resolve(&personal("other")).is_ok());
    let broken_folders: Vec<_> = config
        .folders()
        .into_iter()
        .filter(|folder| matches!(folder.listing, FolderListing::Broken(_)))
        .collect();
    assert_eq!(broken_folders.len(), 2);
}

#[test]
fn a_folder_applies_to_its_own_directory_and_below_only() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\nport = 2222\n",
    );
    for id in ["prod/a", "prod/deep/b", "production/c", "d"] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            "schema_version = 1\nhost = \"h\"\n",
        );
    }
    let config = Config::load(dir.path(), &[]);
    let port = |id: &str| config.inherited(&personal(id)).unwrap().server().port;
    assert_eq!(port("prod/a"), Some(2222));
    assert_eq!(port("prod/deep/b"), Some(2222));
    // A directory whose name only starts the same is another folder.
    assert_eq!(port("production/c"), None);
    assert_eq!(port("d"), None);
}

#[test]
fn a_team_folders_defaults_stay_in_that_folder_and_resolve_nothing_until_trusted() {
    let personal_dir = tempfile::tempdir().unwrap();
    let team_dir = tempfile::tempdir().unwrap();
    write(
        team_dir.path(),
        ".spelaion/servers/_folder.toml",
        "schema_version = 1\nuser = \"team-user\"\nport = 2222\n",
    );
    write(
        team_dir.path(),
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"web\"\n",
    );
    write(
        personal_dir.path(),
        "servers/web.toml",
        "schema_version = 1\nhost = \"web\"\nuser = \"me\"\n",
    );
    let team = FolderRoot::new(team_dir.path());
    let config = Config::load(personal_dir.path(), std::slice::from_ref(&team));
    let team_key = ConnectionKey::in_folder(team.clone(), ConnectionId::new("web"));

    // The editor may show what the team's server inherits...
    let inherited = config.inherited(&team_key).unwrap();
    assert_eq!(inherited.server().user.as_deref(), Some("team-user"));
    // ...but resolving it is still refused until the folder is trusted.
    assert_eq!(
        config.resolve(&team_key),
        Err(ResolveError::Untrusted { folder: team })
    );
    // A team folder's defaults never reach a personal server.
    let mine = config.resolve(&personal("web")).unwrap();
    let ResolvedEndpoint::Ssh { server } = mine.endpoint else {
        panic!("not SSH");
    };
    assert_eq!((server.user.as_str(), server.port), ("me", 22));
}

#[test]
fn a_folders_ssh_defaults_do_not_reach_a_telnet_server() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/_folder.toml",
        "schema_version = 1\nuser = \"ana\"\nauth = [\"agent\", \"password\"]\nidentity_file = \"/k\"\npassword = { secret = \"prompt\" }\nport = 2323\n[session]\ncommand = \"x\"\n[terminal]\ntype = \"vt100\"\n[files]\nprotocol = \"scp\"\n",
    );
    write(
        dir.path(),
        "servers/switch.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.1\"\n",
    );
    write(
        dir.path(),
        "servers/telnet/_folder.toml",
        "schema_version = 1\nprotocol = \"telnet\"\n",
    );
    write(
        dir.path(),
        "servers/telnet/router.toml",
        "schema_version = 1\nhost = \"10.0.0.2\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    for id in ["switch", "telnet/router"] {
        let inherited = config.inherited(&personal(id)).unwrap();
        let server = inherited.server();
        assert_eq!(server.protocol, Some(Protocol::Telnet), "{id}");
        assert_eq!(
            (
                &server.user,
                &server.auth,
                &server.identity_file,
                &server.password,
                &server.session,
                &server.files
            ),
            (&None, &None, &None, &None, &None, &None),
            "{id}"
        );
        for field in [
            Field::User,
            Field::Auth,
            Field::Password,
            Field::SessionCommand,
            Field::SessionStartDirectory,
            Field::FilesProtocol,
        ] {
            assert!(field.ssh_only());
            assert_eq!(inherited.origin(&field), None, "{id}: {field}");
        }
        // What is not only for SSH still applies.
        let resolved = config.resolve(&personal(id)).unwrap();
        assert_eq!(resolved.terminal.term_type, "vt100");
        assert_eq!(resolved.files, spelaionssh_config::FileOptions::default());
        let ResolvedEndpoint::Telnet { port, .. } = resolved.endpoint else {
            panic!("not Telnet");
        };
        assert_eq!(port, 2323);
    }
    // In the server's own file, they are still refused.
    write(
        dir.path(),
        "servers/switch.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.1\"\nuser = \"u\"\n",
    );
    let message = invalid_message(
        Config::load(dir.path(), &[])
            .resolve(&personal("switch"))
            .unwrap_err(),
    );
    assert!(message.contains("`user` is not for a Telnet"), "{message}");
}

#[test]
fn the_tree_shows_inherited_tags_protocol_and_environment() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/net/_folder.toml",
        "schema_version = 1\nname = \"Network\"\nprotocol = \"telnet\"\nenv = \"prod\"\ntags = [\"net\"]\n",
    );
    write(
        dir.path(),
        "servers/net/switch.toml",
        "schema_version = 1\nhost = \"10.0.0.1\"\n",
    );
    let listed = Config::load(dir.path(), &[]).list();
    let Listing::Server(overview) = &listed[0].listing else {
        panic!("broken");
    };
    assert_eq!(overview.name, "switch");
    assert_eq!(overview.protocol, Protocol::Telnet);
    assert_eq!(overview.env.as_deref(), Some("prod"));
    assert_eq!(overview.tags, ["net"]);
}

#[test]
fn a_folder_file_has_no_field_for_agent_access_and_no_password_as_text() {
    for (text, secret) in [
        ("schema_version = 1\nrun_commands = true\n", None),
        ("schema_version = 1\n[access]\nread_files = true\n", None),
        (
            "schema_version = 1\npassword = \"hunter2\"\n",
            Some("hunter2"),
        ),
        (
            "schema_version = 1\npasword = \"hunter2\"\n",
            Some("hunter2"),
        ),
    ] {
        let problem =
            spelaionssh_config::parse_folder(Path::new("servers/_folder.toml"), text).unwrap_err();
        assert_eq!(problem.kind, ProblemKind::Invalid, "{text}");
        if let Some(secret) = secret {
            let shown = format!("{problem} {problem:?}");
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}

#[test]
fn a_production_folder_has_its_own_color_scheme_and_a_server_may_name_another() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/prod/_folder.toml",
        "schema_version = 1\n\n[terminal]\nscheme = \"prod-red\"\n",
    );
    write(
        dir.path(),
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"web\"\nuser = \"ana\"\n",
    );
    write(
        dir.path(),
        "servers/prod/db.toml",
        "schema_version = 1\nhost = \"db\"\nuser = \"ana\"\n\n[terminal]\nscheme = \"calm\"\n",
    );
    write(
        dir.path(),
        "servers/lab.toml",
        "schema_version = 1\nhost = \"lab\"\nuser = \"ana\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let scheme = |id: &str| {
        config
            .resolve_with(&personal(id), &|_| None)
            .unwrap()
            .terminal
            .scheme
    };
    assert_eq!(scheme("prod/web").as_deref(), Some("prod-red"));
    assert_eq!(scheme("prod/db").as_deref(), Some("calm"));
    assert_eq!(scheme("lab"), None, "the person's default");
    let inherited = config.inherited(&personal("prod/web")).unwrap();
    assert_eq!(
        inherited.origin(&Field::TerminalScheme),
        Some(native(dir.path(), "servers/prod/_folder.toml").as_path())
    );
}
