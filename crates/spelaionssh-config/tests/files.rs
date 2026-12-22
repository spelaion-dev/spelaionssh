//! The files as the documentation shows them, and the JSON Schema the repository keeps.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    AuthMethod, Config, ConnectionId, ConnectionKey, FOLDER_SCHEMA_URL, Field, FolderListing,
    KnockProtocol, KnockStep, PasswordRef, Protocol, SERVER_SCHEMA_URL, ServerFile, folder_schema,
    parse_folder, parse_server, server_schema, settings_schema,
};

use passwords::Saved;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The documented server files: those whose name does not start with `_`.
fn documented_servers() -> Vec<(String, String)> {
    documented_files()
        .into_iter()
        .filter(|(path, _)| !path.rsplit('/').next().unwrap_or_default().starts_with('_'))
        .collect()
}

/// Every TOML block of `docs/configuration.md` under a heading that names a file of
/// `servers/` (`` ### `servers/…/<name>.toml` ``), with that path: servers and folder files.
fn documented_files() -> Vec<(String, String)> {
    let doc = fs::read_to_string(crate_dir().join("../../docs/configuration.md")).unwrap();
    let mut servers = Vec::new();
    let mut heading: Option<String> = None;
    let mut block: Option<String> = None;
    for line in doc.lines() {
        if let Some(text) = block.as_mut() {
            if line.starts_with("```") {
                if let Some(path) = heading.take() {
                    servers.push((path, block.take().unwrap()));
                }
                block = None;
            } else {
                text.push_str(line);
                text.push('\n');
            }
            continue;
        }
        if let Some(title) = line.strip_prefix("### `") {
            let path = title.trim_end_matches('`').to_owned();
            heading = (path.starts_with("servers/") && path.ends_with(".toml")).then_some(path);
        } else if line.starts_with("```toml") {
            block = Some(String::new());
        }
    }
    servers
}

#[test]
fn the_documented_server_files_load() {
    let servers = documented_servers();
    let paths: Vec<&str> = servers.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "servers/prod/web-1.toml",
            "servers/prod/web-2.toml",
            "servers/network/core-switch.toml"
        ]
    );
    for (path, text) in &servers {
        let server = parse_server(Path::new(path), text).unwrap_or_else(|p| panic!("{p}"));
        assert!(
            text.starts_with(&format!("#:schema {SERVER_SCHEMA_URL}\n")),
            "{path}"
        );
        match path.as_str() {
            "servers/prod/web-1.toml" => {
                assert_eq!(server.name.as_deref(), Some("Web 1"));
                assert_eq!(server.host, "web-1.prod.internal");
            }
            "servers/prod/web-2.toml" => {
                assert_eq!(server.port, Some(2222));
                assert_eq!(server.identity_file.as_deref(), Some("${user.deploy_key}"));
            }
            "servers/network/core-switch.toml" => {
                assert_eq!(server.protocol, Some(Protocol::Telnet));
                assert_eq!(server.tunnel.as_deref(), Some("bastion-eu"));
            }
            other => panic!("{other}"),
        }
    }
}

/// Saves `server` as the app does: a new one, or the one there edited.
fn save(personal: &Path, id: &ConnectionId, server: &ServerFile) -> PathBuf {
    let config = Config::load(personal, &[]);
    let key = ConnectionKey::personal(id.clone());
    if config.server(&key).is_some() {
        config.save_server(&key, server).unwrap()
    } else {
        config
            .create_server(&key, server, &mut Saved::default())
            .unwrap()
            .file
    }
}

#[test]
fn the_documented_server_files_round_trip_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in documented_servers() {
        let file = dir.path().join(&path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, &text).unwrap();
        let server = parse_server(&file, &text).unwrap();
        let id = path
            .strip_prefix("servers/")
            .and_then(|p| p.strip_suffix(".toml"))
            .unwrap();
        save(dir.path(), &ConnectionId::new(id), &server);
        assert_eq!(fs::read_to_string(&file).unwrap(), text, "{path}");

        // And one change is one line, the blank lines and order kept.
        let mut changed = server.clone();
        changed.description = Some("Changed".into());
        save(dir.path(), &ConnectionId::new(id), &changed);
        let after = fs::read_to_string(&file).unwrap();
        let before_lines: Vec<&str> = text.lines().collect();
        let mut after_lines: Vec<&str> = after.lines().collect();
        after_lines.retain(|line| *line != "description = \"Changed\"");
        assert_eq!(after_lines.len() + 1, after.lines().count(), "{after}");
        assert_eq!(before_lines, after_lines, "{path}");
        assert_eq!(parse_server(&file, &after).unwrap(), changed);
    }
}

/// The example of `docs/configuration.md`, laid out as it shows it, inherits what it says.
/// What it resolves to past inheritance (`${user.name}` replaced, the `bastion-eu` profile,
/// the `directory` password, the `prod` type) arrives with the items that read those.
#[test]
fn the_documented_example_inherits_what_it_says() {
    let files = documented_files();
    let folders: Vec<&str> = files
        .iter()
        .map(|(path, _)| path.as_str())
        .filter(|path| path.ends_with("/_folder.toml"))
        .collect();
    assert_eq!(
        folders,
        ["servers/_folder.toml", "servers/prod/_folder.toml"]
    );
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in &files {
        if path.ends_with("/_folder.toml") {
            parse_folder(Path::new(path), text).unwrap_or_else(|p| panic!("{p}"));
            assert!(
                text.starts_with(&format!("#:schema {FOLDER_SCHEMA_URL}\n")),
                "{path}"
            );
        }
        let file = dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
    }
    let config = Config::load(dir.path(), &[]);
    assert!(config.problems().is_empty(), "{:?}", config.problems());
    let names: Vec<String> = config
        .folders()
        .into_iter()
        .map(|folder| match folder.listing {
            FolderListing::Folder { name, .. } => name,
            FolderListing::Broken(problem) => panic!("{problem}"),
        })
        .collect();
    assert_eq!(names, ["Infrastructure", "Production"]);
    let inherited = |id: &str| {
        config
            .inherited(&ConnectionKey::personal(ConnectionId::new(id)))
            .unwrap()
    };
    let root = dir.path().join("servers").join("_folder.toml");
    let prod = dir.path().join("servers").join("prod").join("_folder.toml");

    // "SSH to ana@web-1.prod.internal:22, through the bastion-eu profile, trying the agent and
    // then the directory password, in an xterm-256color terminal, as a production server."
    let web_1 = inherited("prod/web-1");
    let server = web_1.server();
    assert_eq!(server.name.as_deref(), Some("Web 1"));
    assert_eq!(server.protocol, None, "SSH by default");
    assert_eq!(server.host, "web-1.prod.internal");
    assert_eq!(server.port, None, "22 by default");
    assert_eq!(server.user.as_deref(), Some("${user.name}"));
    assert_eq!(server.tunnel.as_deref(), Some("bastion-eu"));
    assert_eq!(
        server.auth,
        Some(vec![AuthMethod::Agent, AuthMethod::Password])
    );
    assert_eq!(
        server.password,
        Some(PasswordRef::new("keychain:directory"))
    );
    assert_eq!(
        server.terminal.as_ref().unwrap().term_type.as_deref(),
        Some("xterm-256color")
    );
    assert_eq!(server.env.as_deref(), Some("prod"));
    assert_eq!(server.tags, Some(vec!["web".to_owned()]));
    for (field, file) in [
        (Field::User, &root),
        (Field::Auth, &root),
        (Field::Password, &root),
        (Field::TerminalType, &root),
        (Field::Env, &prod),
        (Field::Tunnel, &prod),
    ] {
        assert_eq!(web_1.origin(&field), Some(file.as_path()), "{field}");
    }

    // "A server may override anything, and add its own."
    let web_2 = inherited("prod/web-2");
    let server = web_2.server();
    assert_eq!(server.port, Some(2222));
    assert_eq!(server.user.as_deref(), Some("deploy"));
    assert_eq!(server.auth, Some(vec![AuthMethod::Key]));
    assert_eq!(server.identity_file.as_deref(), Some("${user.deploy_key}"));
    assert_eq!(server.env.as_deref(), Some("prod"));
    assert_eq!(server.tunnel.as_deref(), Some("bastion-eu"));
    let session = server.session.as_ref().unwrap();
    assert_eq!(session.command.as_deref(), Some("sudo -iu app"));
    assert_eq!(
        session
            .env
            .as_ref()
            .unwrap()
            .get("LANG")
            .map(String::as_str),
        Some("C.UTF-8")
    );
    assert!(!web_2.is_inherited(&Field::User));
    assert!(web_2.is_inherited(&Field::TerminalType));

    // "A Telnet device, reached through the same bastions, with its own character encoding",
    // and no user nor password: the folder's SSH defaults do not reach it.
    let switch = inherited("network/core-switch");
    let server = switch.server();
    assert_eq!(server.protocol, Some(Protocol::Telnet));
    assert_eq!(server.tunnel.as_deref(), Some("bastion-eu"));
    let terminal = server.terminal.as_ref().unwrap();
    assert_eq!(terminal.encoding.as_deref(), Some("iso-8859-1"));
    assert_eq!(terminal.term_type.as_deref(), Some("xterm-256color"));
    assert_eq!(
        (&server.user, &server.auth, &server.password),
        (&None, &None, &None)
    );
    assert_eq!(server.env, None);
}

/// Run with `SPELAIONSSH_WRITE_SCHEMA=1` to write the schemas after changing the types.
#[test]
fn the_kept_json_schemas_are_the_generated_ones() {
    for (name, schema) in [
        ("server.schema.json", server_schema()),
        ("folder.schema.json", folder_schema()),
        ("cluster.schema.json", spelaionssh_config::cluster_schema()),
        ("settings.schema.json", settings_schema()),
        ("snippet.schema.json", spelaionssh_config::snippet_schema()),
        (
            "team-snippet.schema.json",
            spelaionssh_config::team_snippet_schema(),
        ),
        (
            "snippets-export.schema.json",
            spelaionssh_config::snippets_export_schema(),
        ),
    ] {
        let generated = serde_json::to_string_pretty(&schema).unwrap() + "\n";
        let kept = crate_dir().join("schema").join(name);
        if std::env::var_os("SPELAIONSSH_WRITE_SCHEMA").is_some() {
            fs::create_dir_all(kept.parent().unwrap()).unwrap();
            fs::write(&kept, &generated).unwrap();
        }
        let on_disk = fs::read_to_string(&kept)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            on_disk == generated,
            "{} is not what the types generate: run the tests with SPELAIONSSH_WRITE_SCHEMA=1",
            kept.display()
        );
    }
}

#[test]
fn the_folder_schema_is_a_servers_without_host_and_certificate() {
    let schema = serde_json::to_value(folder_schema()).unwrap();
    assert_eq!(schema["$id"], FOLDER_SCHEMA_URL);
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], serde_json::json!(["schema_version"]));
    let server = serde_json::to_value(server_schema()).unwrap();
    // Every field of a server but `host`, `certificate`, `container`, `program` and `args`
    // (each server's own): so no field for agent access either.
    let mut expected: Vec<&String> = server["properties"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|name| {
            !["host", "certificate", "container", "program", "args"].contains(&name.as_str())
        })
        .collect();
    let mut found: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
    expected.sort();
    found.sort();
    assert_eq!(found, expected);
}

#[test]
fn the_schema_refuses_what_the_reader_refuses() {
    let schema = serde_json::to_value(server_schema()).unwrap();
    assert_eq!(schema["$id"], SERVER_SCHEMA_URL);
    assert_eq!(schema["additionalProperties"], false);
    let required: Vec<&str> = schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(required, ["schema_version"]);
    // `host` too, but for a local shell (SSH-108).
    assert_eq!(
        schema["else"],
        serde_json::json!({ "required": ["host"] }),
        "{schema}"
    );
    assert_eq!(
        schema["if"],
        serde_json::json!({ "properties": { "protocol": { "const": "local" } }, "required": ["protocol"] })
    );
    let properties = schema["properties"].as_object().unwrap();
    // No field for agent access, and the password is only a reference.
    for name in properties.keys() {
        assert!(
            ![
                "access",
                "agents",
                "agent_access",
                "run_commands",
                "read_files",
                "write_files"
            ]
            .contains(&name.as_str()),
            "{name}"
        );
    }
    let definitions = schema["$defs"].as_object().unwrap();
    let password = &definitions["PasswordRef"];
    assert_eq!(password["additionalProperties"], false, "{password}");
    assert_eq!(password["required"], serde_json::json!(["secret"]));
    for table in ["TerminalSection", "SessionSection"] {
        assert_eq!(definitions[table]["additionalProperties"], false, "{table}");
    }
    let auth = serde_json::to_string(&definitions["AuthMethod"]).unwrap();
    for method in ["agent", "key", "password", "keyboard-interactive"] {
        assert!(auth.contains(&format!("\"{method}\"")), "{auth}");
    }
}

#[test]
fn a_knock_sequence_is_written_inline_and_edited_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = ServerFile::new("h");
    server.knock = Some(vec![
        KnockStep {
            port: 7000,
            protocol: None,
        },
        KnockStep {
            port: 7001,
            protocol: Some(KnockProtocol::Udp),
        },
    ]);
    server.knock_pause_ms = Some(300);
    let id = ConnectionId::new("knocked");
    let path = save(dir.path(), &id, &server);
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.contains(
            "knock = [{ port = 7000 }, { port = 7001, protocol = \"udp\" }]
"
        ),
        "{text}"
    );
    assert!(!text.contains("[[knock]]"), "{text}");
    assert_eq!(parse_server(&path, &text).unwrap(), server);

    // A changed pause is that one line.
    server.knock_pause_ms = Some(500);
    save(dir.path(), &id, &server);
    let after = fs::read_to_string(&path).unwrap();
    assert_eq!(
        after,
        text.replace("knock_pause_ms = 300", "knock_pause_ms = 500")
    );
}

#[test]
fn a_server_round_trips_through_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = ServerFile::new("h");
    server.tags = Some(vec![]);
    server.auth = Some(vec![]);
    server.keepalive_interval = Some(0);
    let path = save(dir.path(), &ConnectionId::new("edge"), &server);
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(parse_server(&path, &text).unwrap(), server);
}
