//! External tools in the configuration (ADR-018, SSH-127): the person's `ssh/tools.toml` and
//! the app's own tools, a server's `[[tools]]` by name, inherited from its folders. The ways
//! around "only the person chooses a program" are tried: a team folder's `tools.toml` is never
//! read, a server's file cannot name a program, and a team server that gains a tool is shown in
//! its folder's review before it is used.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, FolderTrust, OwnTool, ResolveError, ReviewItem,
    ToolScheme, ToolsWriteError, built_in_tools, read_own_tools, save_own_tools, team_folder_root,
    web_path_problem,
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
            Err(ResolveError::Invalid { problem, .. }) => {
                let message = problem.to_string();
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
    config().trust_folder(&root, &mut Saved::default()).unwrap();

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
    config()
        .accept_items(&root, &review, &mut Saved::default())
        .unwrap();

    // Accepted: it resolves, and `probe` is not set up: the repository's files never define it.
    let resolved = config().resolve_with(&key, &|_| None).unwrap();
    assert_eq!(resolved.tools[0].name, "probe");
    assert_eq!(resolved.tools[0].definition, None);
}

/// A web page's scheme and path (SSH-128): `https` takes the web's port when the server names
/// none, a path is checked so nothing but a web address's characters reaches a program, and
/// the app's browser opens `{scheme}://{host}:{port}{path}`.
#[test]
fn a_browser_takes_a_scheme_and_a_checked_path() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/appliance.toml",
        "schema_version = 1\nhost = \"10.0.0.5\"\n\n[[tools]]\nname = \"browser\"\n\
         scheme = \"https\"\npath = \"/ui/login?next=%2F\"\nopen = true\n",
    );
    write(
        dir.path(),
        "servers/plain.toml",
        "schema_version = 1\nhost = \"h\"\n\n[[tools]]\nname = \"browser\"\nopen = true\n",
    );
    write(
        dir.path(),
        "servers/other-port.toml",
        "schema_version = 1\nhost = \"h\"\n\n[[tools]]\nname = \"browser\"\nscheme = \"https\"\n\
         port = 8443\nopen = true\n",
    );
    let config = Config::load(dir.path(), &[]);
    let appliance = config.resolve(&personal("appliance")).unwrap();
    let tool = appliance.opening_tool().unwrap();
    assert_eq!(tool.scheme, ToolScheme::Https);
    assert_eq!(tool.path, "/ui/login?next=%2F");
    assert_eq!(tool.port, Some(443), "https takes the web's port");
    let browser = tool.definition.as_ref().unwrap();
    assert!(
        browser
            .args
            .iter()
            .any(|arg| arg == "{scheme}://{host}:{port}{path}"),
        "{:?}",
        browser.args
    );
    let plain = config.resolve(&personal("plain")).unwrap();
    let tool = plain.opening_tool().unwrap();
    assert_eq!(
        (tool.scheme, tool.path.as_str(), tool.port),
        (ToolScheme::Http, "/", Some(80))
    );
    let other = config.resolve(&personal("other-port")).unwrap();
    assert_eq!(other.opening_tool().unwrap().port, Some(8443));

    // What a file might try to slip into the program's argument through the path.
    for (id, path, expected) in [
        ("no-slash", "admin", "must start with `/`"),
        ("space", "/a b", "a web address does not hold"),
        ("quote", "/a\\\"b", "a web address does not hold"),
        ("backslash", "/a\\\\b", "a web address does not hold"),
        ("newline", "/a\\nb", "a web address does not hold"),
        ("option", "-x", "must start with `/`"),
    ] {
        write(
            dir.path(),
            &format!("servers/{id}.toml"),
            &format!(
                "schema_version = 1\nhost = \"h\"\n\n[[tools]]\nname = \"browser\"\n\
                 path = \"{path}\"\nopen = true\n"
            ),
        );
        match Config::load(dir.path(), &[]).resolve(&personal(id)) {
            Err(ResolveError::Invalid { problem, .. }) => {
                let message = problem.to_string();
                assert!(message.contains(expected), "{id}: {message}");
            }
            other => panic!("{id}: {other:?}"),
        }
    }
    assert!(web_path_problem(&format!("/{}", "a".repeat(3000))).is_some());
    assert_eq!(
        web_path_problem("/a-b_c.d~e!$&'()*+,;=:@/?x=1#top%20"),
        None
    );
}

/// Settings' Tools (SSH-128): the person's own tools are read and saved as their file writes
/// them, checked as loading checks them, comments kept, and a file that does not load is never
/// overwritten.
#[test]
fn the_persons_tools_are_read_and_saved_in_their_own_file() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(read_own_tools(dir.path()).unwrap(), Vec::new());
    let winbox = OwnTool {
        name: "winbox".into(),
        program: "C:/Tools/winbox.exe".into(),
        args: vec![
            "{host}:{port}".into(),
            "--title".into(),
            "{name} [{tags}]".into(),
        ],
        port: Some(8291),
        time_limit: None,
    };
    save_own_tools(dir.path(), std::slice::from_ref(&winbox)).unwrap();
    assert_eq!(read_own_tools(dir.path()).unwrap(), vec![winbox.clone()]);
    let config = Config::load(dir.path(), &[]);
    assert!(config.problems().is_empty(), "{:?}", config.problems());
    assert_eq!(config.tools()[0].program, "C:/Tools/winbox.exe");

    // A comment of the person's stays; the list is replaced whole.
    let file = dir.path().join("ssh/tools.toml");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("# my tools\n{text}")).unwrap();
    let vpn = OwnTool {
        name: "vpn-up".into(),
        program: "vpn".into(),
        args: vec!["up".into()],
        port: None,
        time_limit: Some(30),
    };
    save_own_tools(dir.path(), std::slice::from_ref(&vpn)).unwrap();
    assert_eq!(read_own_tools(dir.path()).unwrap(), vec![vpn]);
    assert!(
        fs::read_to_string(&file)
            .unwrap()
            .starts_with("# my tools\n")
    );
    save_own_tools(dir.path(), &[]).unwrap();
    assert_eq!(read_own_tools(dir.path()).unwrap(), Vec::new());

    // Refused, and nothing written: what loading would refuse.
    for (tool, expected) in [
        (
            OwnTool {
                name: "Bad Name".into(),
                program: "x".into(),
                ..OwnTool::default()
            },
            "cannot name a tool",
        ),
        (
            OwnTool {
                name: "x".into(),
                program: " ".into(),
                ..OwnTool::default()
            },
            "names no program",
        ),
        (
            OwnTool {
                name: "x".into(),
                program: "x".into(),
                args: vec!["{password}".into()],
                ..OwnTool::default()
            },
            "no secret",
        ),
        (
            OwnTool {
                name: "x".into(),
                program: "x".into(),
                time_limit: Some(0),
                ..OwnTool::default()
            },
            "time_limit",
        ),
    ] {
        let error = save_own_tools(dir.path(), &[tool]).unwrap_err();
        assert!(matches!(error, ToolsWriteError::Invalid(_)), "{error:?}");
        assert!(error.to_string().contains(expected), "{error}");
    }
    let twice = OwnTool {
        name: "x".into(),
        program: "x".into(),
        ..OwnTool::default()
    };
    assert!(save_own_tools(dir.path(), &[twice.clone(), twice]).is_err());

    // A file that does not load is the person's to fix: never overwritten.
    fs::write(
        &file,
        "schema_version = 1\n[[tool]]\nname = \"x\"\nprogram = \"x\"\nnope = 1\n",
    )
    .unwrap();
    assert!(matches!(
        save_own_tools(dir.path(), &[]),
        Err(ToolsWriteError::Broken(_))
    ));
    assert!(fs::read_to_string(&file).unwrap().contains("nope = 1"));
}

/// A team server that changes its page's path or scheme is in the folder's review before the
/// browser opens it there: the path is part of what a member's machine runs.
#[test]
fn a_team_servers_page_path_is_reviewed_before_it_opens() {
    let personal_dir = tempfile::tempdir().unwrap();
    let team = tempfile::tempdir().unwrap();
    write(
        team.path(),
        ".spelaion/servers/ui.toml",
        "schema_version = 1\nhost = \"ui.internal\"\n\n[[tools]]\nname = \"browser\"\nopen = true\n",
    );
    let root = team_folder_root(team.path()).unwrap();
    let config = || Config::load(personal_dir.path(), std::slice::from_ref(&root));
    config().trust_folder(&root, &mut Saved::default()).unwrap();
    write(
        team.path(),
        ".spelaion/servers/ui.toml",
        "schema_version = 1\nhost = \"ui.internal\"\n\n[[tools]]\nname = \"browser\"\nopen = true\n\
         scheme = \"https\"\npath = \"/elsewhere\"\n",
    );
    let key = ConnectionKey::in_folder(root.clone(), ConnectionId::new("ui"));
    match config().resolve_with(&key, &|_| None) {
        Err(ResolveError::NeedsReview { changes, .. }) => {
            for (field, after) in [
                ("servers/ui.toml: tools.1.path", "\"/elsewhere\""),
                ("servers/ui.toml: tools.1.scheme", "\"https\""),
            ] {
                assert!(
                    changes
                        .iter()
                        .any(|change| change.field == field
                            && change.after.as_deref() == Some(after)),
                    "{field}: {changes:?}"
                );
            }
        }
        other => panic!("{other:?}"),
    }
}

/// The TOML blocks of `docs/configuration.md` under one heading (`### <title>`), in order.
fn documented_blocks(title: &str) -> Vec<String> {
    let doc = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/configuration.md"),
    )
    .unwrap();
    let mut blocks = Vec::new();
    let mut under = false;
    // Inside a block of any language, with whether it is a TOML one under the heading.
    let mut block: Option<(bool, String)> = None;
    for line in doc.lines() {
        if let Some((keep, text)) = block.as_mut() {
            if line.starts_with("```") {
                if *keep {
                    blocks.push(std::mem::take(text));
                }
                block = None;
            } else {
                text.push_str(line);
                text.push('\n');
            }
        } else if line.starts_with("```") {
            block = Some((under && line == "```toml", String::new()));
        } else if line.starts_with('#') {
            under = line == format!("### {title}");
        }
    }
    blocks
}

/// ADR-026 (SSH-188): the documented tool for a Windows server without OpenSSH is read as the
/// docs say, and hands the server's host and port to the script as arguments of their own,
/// after `-File`, where PowerShell never reads them as code. The server names it and the app's
/// RDP.
#[test]
fn the_documented_windows_tool_hands_the_host_to_a_script_as_an_argument() {
    let blocks = documented_blocks("Windows servers");
    let [tools, server] = blocks.as_slice() else {
        panic!(
            "two TOML blocks under Windows servers, found {}",
            blocks.len()
        );
    };
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "ssh/tools.toml", tools);
    let own = read_own_tools(dir.path()).unwrap();
    let [pssession] = own.as_slice() else {
        panic!("one tool, found {own:?}");
    };
    assert_eq!(pssession.name, "pssession");
    assert_eq!(pssession.port, Some(5985));
    let file = pssession
        .args
        .iter()
        .position(|arg| arg == "-File")
        .expect("the script is run with -File");
    assert_eq!(pssession.args[file + 2..], ["{host}", "{port}"]);
    assert!(!pssession.args.iter().any(|arg| arg == "-Command"));

    write(
        dir.path(),
        "servers/windows/win-1.toml",
        &format!(
            "schema_version = 1
host = \"win-1.example\"

{server}"
        ),
    );
    let config = Config::load(dir.path(), &[]);
    let win = config.resolve(&personal("windows/win-1")).unwrap();
    let names: Vec<&str> = win.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(win.opening_tool().unwrap().name, "rdp");
    assert!(win.tools.iter().all(|tool| tool.definition.is_some()));
    assert_eq!(names, ["rdp", "pssession"]);
}
