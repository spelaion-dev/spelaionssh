//! A tool of the person's that runs before a session connects (ADR-018, SSH-129), in the
//! configuration: a server's or a folder's `before_connect` names one of the person's own
//! tools, never a program and never one the app brings; a team server that gains one is in its
//! folder's review before it is used; the person's yes to a team folder is kept in their own
//! folder.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, DEFAULT_TIME_LIMIT, ResolveError, allow_before_connect,
    before_connect_allowed, team_folder_root,
};

use passwords::Saved;

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

const TOOLS: &str = "schema_version = 1\n\n[[tool]]\nname = \"vpn\"\nprogram = \"vpn-up.exe\"\n\
                     args = [\"--to\", \"{host}\"]\ntime_limit = 20\n\n[[tool]]\n\
                     name = \"fetch\"\nprogram = \"fetch.exe\"\n";

#[test]
fn a_server_or_its_folder_names_one_of_the_persons_tools() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "ssh/tools.toml", TOOLS);
    write(
        dir.path(),
        "servers/office/_folder.toml",
        "schema_version = 1\nbefore_connect = \"vpn\"\n",
    );
    let server = |id: &str, extra: &str| {
        write(
            dir.path(),
            &format!("servers/office/{id}.toml"),
            &format!("schema_version = 1\nhost = \"{id}.office\"\nuser = \"me\"\n{extra}"),
        );
    };
    server("inherits", "");
    server("own", "before_connect = \"fetch\"\n");
    // `""` is none, whatever the folder says.
    server("none", "before_connect = \"\"\n");
    // A tool the app brings never runs before connecting; one the person has not is not set up.
    server("app", "before_connect = \"rdp\"\n");
    server("missing", "before_connect = \"not-here\"\n");
    server("bad", "before_connect = \"vpn; calc\"\n");
    // A server's file names a tool, never a program: a path is no tool's name.
    server(
        "path",
        "before_connect = 'C:\\Windows\\System32\\calc.exe'\n",
    );
    server("relative", "before_connect = \"../../bin/sh\"\n");
    let config = Config::load(dir.path(), &[]);

    let inherits = config.resolve(&personal("office/inherits")).unwrap();
    let before = inherits.before_connect.unwrap();
    assert_eq!(before.name, "vpn");
    let definition = before.definition.unwrap();
    assert_eq!(definition.program, "vpn-up.exe");
    assert_eq!(definition.args, ["--to", "{host}"]);
    assert_eq!(definition.time_limit, 20);

    let own = config.resolve(&personal("office/own")).unwrap();
    let before = own.before_connect.unwrap();
    assert_eq!(before.name, "fetch");
    assert_eq!(before.definition.unwrap().time_limit, DEFAULT_TIME_LIMIT);

    let none = config.resolve(&personal("office/none")).unwrap();
    assert_eq!(none.before_connect, None);

    for id in ["app", "missing"] {
        let resolved = config.resolve(&personal(&format!("office/{id}"))).unwrap();
        let before = resolved.before_connect.unwrap();
        assert_eq!(before.definition, None, "{id}");
    }

    for id in ["bad", "path", "relative"] {
        match config.resolve(&personal(&format!("office/{id}"))) {
            Err(ResolveError::Invalid { problem, .. }) => {
                let message = problem.to_string();
                assert!(message.contains("cannot name a tool"), "{id}: {message}");
            }
            other => panic!("{id}: {other:?}"),
        }
    }
}

#[test]
fn a_tools_time_limit_is_checked() {
    for (limit, loads) in [("0", false), ("3601", false), ("1", true), ("3600", true)] {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "ssh/tools.toml",
            &format!(
                "schema_version = 1\n[[tool]]\nname = \"vpn\"\nprogram = \"v\"\n\
                 time_limit = {limit}\n"
            ),
        );
        let config = Config::load(dir.path(), &[]);
        let refused = config
            .problems()
            .iter()
            .any(|problem| problem.message.contains("`time_limit` is seconds"));
        assert_eq!(refused, !loads, "{limit}");
    }
}

/// A team server that gains a tool to run before connecting is in its folder's review before
/// it is used; the person's yes to that folder is theirs, in their own folder, and a repository
/// cannot give it.
#[test]
fn a_team_server_that_gains_one_is_reviewed_and_the_yes_is_the_persons() {
    let personal_dir = tempfile::tempdir().unwrap();
    let team = tempfile::tempdir().unwrap();
    write(personal_dir.path(), "ssh/tools.toml", TOOLS);
    write(
        team.path(),
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"web.internal\"\nuser = \"ops\"\n",
    );
    // What a repository might try: the person's answers file, inside the folder.
    write(
        team.path(),
        ".spelaion/ssh/before-connect.toml",
        "schema_version = 1\n[[allowed]]\nfolder = \"anything\"\ntool = \"vpn\"\n",
    );
    let root = team_folder_root(team.path()).unwrap();
    let config = || Config::load(personal_dir.path(), std::slice::from_ref(&root));
    config().trust_folder(&root, &mut Saved::default()).unwrap();

    write(
        team.path(),
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"web.internal\"\nuser = \"ops\"\nbefore_connect = \"vpn\"\n",
    );
    let key = ConnectionKey::in_folder(root.clone(), ConnectionId::new("web"));
    match config().resolve_with(&key, &|_| None) {
        Err(ResolveError::NeedsReview { changes, .. }) => {
            assert!(
                changes.iter().any(|change| {
                    change.field == "servers/web.toml: before_connect"
                        && change.after.as_deref() == Some("\"vpn\"")
                }),
                "{changes:?}"
            );
        }
        other => panic!("{other:?}"),
    }
    let spelaionssh_config::FolderTrust::Trusted { review } = config().folder_trust(&root) else {
        panic!("trusted");
    };
    config()
        .accept_items(&root, &review, &mut Saved::default())
        .unwrap();
    let resolved = config().resolve_with(&key, &|_| None).unwrap();
    let before = resolved.before_connect.unwrap();
    assert_eq!(before.name, "vpn");
    assert!(before.definition.is_some(), "the person's own definition");

    // Not yet allowed: the repository's file is never read.
    assert!(!before_connect_allowed(personal_dir.path(), &root, "vpn").unwrap());
    allow_before_connect(personal_dir.path(), &root, "vpn").unwrap();
    assert!(before_connect_allowed(personal_dir.path(), &root, "vpn").unwrap());
}
