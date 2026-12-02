//! The files as the documentation shows them, and the JSON Schema the repository keeps.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    ConnectionId, Protocol, SERVER_SCHEMA_URL, ServerFile, parse_server, save_personal_server,
    server_schema,
};

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every TOML block of `docs/configuration.md` under a heading that names a server file
/// (`` ### `servers/…/<name>.toml` ``, a name not starting with `_`), with that path.
fn documented_servers() -> Vec<(String, String)> {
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
            let name = path.rsplit('/').next().unwrap_or_default();
            heading =
                (path.starts_with("servers/") && path.ends_with(".toml") && !name.starts_with('_'))
                    .then_some(path);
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
        save_personal_server(dir.path(), &ConnectionId::new(id), &server).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), text, "{path}");

        // And one change is one line, the blank lines and order kept.
        let mut changed = server.clone();
        changed.description = Some("Changed".into());
        save_personal_server(dir.path(), &ConnectionId::new(id), &changed).unwrap();
        let after = fs::read_to_string(&file).unwrap();
        let before_lines: Vec<&str> = text.lines().collect();
        let mut after_lines: Vec<&str> = after.lines().collect();
        after_lines.retain(|line| *line != "description = \"Changed\"");
        assert_eq!(after_lines.len() + 1, after.lines().count(), "{after}");
        assert_eq!(before_lines, after_lines, "{path}");
        assert_eq!(parse_server(&file, &after).unwrap(), changed);
    }
}

/// Run with `SPELAIONSSH_WRITE_SCHEMA=1` to write the schema after changing the types.
#[test]
fn the_kept_json_schema_is_the_generated_one() {
    let generated = serde_json::to_string_pretty(&server_schema()).unwrap() + "\n";
    let kept = crate_dir().join("schema").join("server.schema.json");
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
    assert_eq!(required, ["schema_version", "host"]);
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
fn a_server_round_trips_through_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = ServerFile::new("h");
    server.tags = Some(vec![]);
    server.auth = Some(vec![]);
    server.keepalive_interval = Some(0);
    let path = save_personal_server(dir.path(), &ConnectionId::new("edge"), &server).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(parse_server(&path, &text).unwrap(), server);
}
