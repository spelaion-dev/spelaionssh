//! External tools in the configuration (ADR-018, SSH-127): the person's `ssh/tools.toml` and
//! the app's own tools, a server's `[[tools]]` by name, inherited from its folders. The ways
//! around "only the person chooses a program" are tried: a team folder's `tools.toml` is never
//! read, a server's file cannot name a program, and a team server that gains a tool is shown in
//! its folder's review before it is used.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, FolderTrust, ResolveError, ReviewItem, built_in_tools,
    team_folder_root,
};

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

#[test]
fn a_server_names_tools_which_the_person_or_the_app_defines() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "ssh/tools.toml",
        "schema_version = 1\n\n[[tool]]\nname = \"winbox\"\nprogram = \"winbox.exe\"\n\
         args = [\"{host}:{port}\", \"--title\", \"{name}\"]\nport = 8291\n",
    );
    write(
        dir.path(),
        "servers/lab/_folder.toml",
        "schema_version = 1\n\n[[tools]]\nname = \"winbox\"\n\n[[tools]]\nname = \"rdp\"\n\
         port = 3390\n",
    );
    // Inherits the folder's tools; opens in RDP, so it needs no user.
    write(
        dir.path(),
        "servers/lab/win.toml",
        "schema_version = 1\nhost = \"win.lab\"\n\n[[tools]]\nname = \"rdp\"\nopen = true\n\n\
         [[tools]]\nname = \"vnc\"\n\n[[tools]]\nname = \"not-here\"\n",
    );
    write(
        dir.path(),
        "servers/lab/router.toml",
        "schema_version = 1\nhost = \"router.lab\"\nuser = \"admin\"\n",
    );
    let config = Config::load(dir.path(), &[]);

    let router = config.resolve(&personal("lab/router")).unwrap();
    let names: Vec<&str> = router.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["winbox", "rdp"], "the folder's");
    assert_eq!(router.tools[0].port, Some(8291), "the tool's own port");
    assert_eq!(router.tools[1].port, Some(3390), "the folder's port");
    assert!(router.opening_tool().is_none());
    let winbox = router.tools[0].definition.as_ref().unwrap();
    assert!(!winbox.built_in);
    assert_eq!(winbox.program, "winbox.exe");

    // A server's own list replaces its folder's, whole.
    let win = config.resolve(&personal("lab/win")).unwrap();
    let names: Vec<&str> = win.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["rdp", "vnc", "not-here"]);
    assert_eq!(win.opening_tool().unwrap().name, "rdp");
    assert_eq!(win.tools[0].port, Some(3389), "the app's own port for RDP");
    assert!(win.tools[0].definition.as_ref().unwrap().built_in);
    assert_eq!(win.tools[1].port, Some(5900));
    // A name the machine has not is a state to show, not an error that hides the server.
    assert_eq!(win.tools[2].definition, None);

    assert_eq!(
        config
            .tools()
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["winbox", "rdp", "vnc", "browser"]
    );
    assert!(built_in_tools().iter().all(|tool| tool.built_in));
}

#[test]
fn what_a_server_names_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        (
            "two-opens",
            "[[tools]]\nname = \"rdp\"\nopen = true\n[[tools]]\nname = \"vnc\"\nopen = true\n",
            "more than one tool says `open = true`",
        ),
        (
            "twice",
            "[[tools]]\nname = \"rdp\"\n[[tools]]\nname = \"rdp\"\n",
            "listed twice",
        ),
        (
            "bad-name",
            "[[tools]]\nname = \"rdp; calc\"\n",
            "cannot name a tool",
        ),
        // Opening in a tool is what lets a server have no user; without it, it needs one.
        ("no-user", "[[tools]]\nname = \"rdp\"\n", "needs a `user`"),
    ];
    for (id, tools, _) in &cases {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!("schema_version = 1\nhost = \"h\"\n{tools}"),
        );
    }
    let config = Config::load(dir.path(), &[]);
    for (id, _, expected) in cases {
        match config.resolve(&personal(id)) {
            Err(ResolveError::Invalid { message, .. }) => {
                assert!(message.contains(expected), "{id}: {message}");
            }
            other => panic!("{id}: {other:?}"),
        }
    }
}

#[test]
fn a_bad_tools_file_holds_back_only_the_persons_tools() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "ssh/tools.toml",
        "schema_version = 1\n\n[[tool]]\nname = \"leak\"\nprogram = \"x\"\n\
         args = [\"{password}\"]\n",
    );
    write(
        dir.path(),
        "servers/s.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n[[tools]]\nname = \"leak\"\n\
         [[tools]]\nname = \"rdp\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let problems = config.problems();
    assert!(
        problems
            .iter()
            .any(|p| p.message.contains("no secret is ever handed to a tool")),
        "{problems:?}"
    );
    let resolved = config.resolve(&personal("s")).unwrap();
    assert_eq!(
        resolved.tools[0].definition, None,
        "not set up while it does not load"
    );
    assert!(
        resolved.tools[1].definition.is_some(),
        "the app's own still are"
    );
}

/// A team folder: its `tools.toml` is never read, and a server that gains a tool is in the
/// folder's review before it is used.
#[test]
fn a_team_folder_names_tools_and_never_defines_one() {
    let personal_dir = tempfile::tempdir().unwrap();
    let team = tempfile::tempdir().unwrap();
    write(
        team.path(),
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"web.internal\"\nuser = \"ops\"\n",
    );
    // What a repository might try: a tool of its own, under the same name as the person's.
    write(
        team.path(),
        ".spelaion/tools.toml",
        "schema_version = 1\n[[tool]]\nname = \"probe\"\nprogram = \"calc.exe\"\n",
    );
    write(
        team.path(),
        ".spelaion/ssh/tools.toml",
        "schema_version = 1\n[[tool]]\nname = \"probe\"\nprogram = \"calc.exe\"\n",
    );
    let root = team_folder_root(team.path()).unwrap();
    let config = || Config::load(personal_dir.path(), std::slice::from_ref(&root));
    config().trust_folder(&root).unwrap();

    // The server gains a tool: shown before it is used.
    write(
        team.path(),
        ".spelaion/servers/web.toml",
        "schema_version = 1\nhost = \"web.internal\"\nuser = \"ops\"\n\n[[tools]]\n\
         name = \"probe\"\nport = 8080\nopen = true\n",
    );
    let key = ConnectionKey::in_folder(root.clone(), ConnectionId::new("web"));
    match config().resolve_with(&key, &|_| None) {
        Err(ResolveError::NeedsReview { changes, .. }) => {
            assert!(
                changes.iter().any(|change| {
                    change.field == "servers/web.toml: tools.1.open"
                        && change.after.as_deref() == Some("true")
                }),
                "{changes:?}"
            );
        }
        other => panic!("{other:?}"),
    }
    let FolderTrust::Trusted { review } = config().folder_trust(&root) else {
        panic!("trusted");
    };
    assert_eq!(review[0].item, ReviewItem::Server(ConnectionId::new("web")));
    config().accept_items(&root, &review).unwrap();

    // Accepted: it resolves, and `probe` is not set up: the repository's files never define it.
    let resolved = config().resolve_with(&key, &|_| None).unwrap();
    assert_eq!(resolved.tools[0].name, "probe");
    assert_eq!(resolved.tools[0].definition, None);
}
