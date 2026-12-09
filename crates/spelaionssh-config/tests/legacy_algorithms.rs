//! `legacy_algorithms` (ADR-019) in a server's file or a folder's, resolved into the
//! connection's switch: off unless a file turns it on, inherited like any single value, and
//! for SSH servers only.

use std::fs;
use std::path::Path;

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, Field, ResolveError, ResolvedConnection,
};

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
}

fn resolve(config: &Config, id: &str) -> Result<ResolvedConnection, ResolveError> {
    config.resolve_with(&ConnectionKey::personal(ConnectionId::new(id)), &|_| None)
}

#[test]
fn the_switch_is_off_unless_a_file_turns_it_on_and_folders_pass_it_down() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/modern.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    write(
        dir.path(),
        "servers/old-switch.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nlegacy_algorithms = true\n",
    );
    write(
        dir.path(),
        "servers/plant/_folder.toml",
        "schema_version = 1\nlegacy_algorithms = true\n",
    );
    write(
        dir.path(),
        "servers/plant/plc.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    // A server's own `false` wins over its folder's `true`.
    write(
        dir.path(),
        "servers/plant/new-plc.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nlegacy_algorithms = false\n",
    );
    // A folder's switch does not reach a Telnet device: it has no SSH algorithms.
    write(
        dir.path(),
        "servers/plant/panel.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.9\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    assert!(!resolve(&config, "modern").unwrap().legacy_algorithms);
    assert!(resolve(&config, "old-switch").unwrap().legacy_algorithms);
    assert!(resolve(&config, "plant/plc").unwrap().legacy_algorithms);
    assert!(!resolve(&config, "plant/new-plc").unwrap().legacy_algorithms);
    assert!(!resolve(&config, "plant/panel").unwrap().legacy_algorithms);
}

#[test]
fn a_telnet_server_cannot_turn_it_on() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/panel.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.9\"\nlegacy_algorithms = true\n",
    );
    let config = Config::load(dir.path(), &[]);
    match resolve(&config, "panel") {
        Err(ResolveError::Invalid { problem, .. }) => {
            let message = problem.to_string();
            assert!(message.contains("legacy_algorithms"), "{message}");
        }
        other => panic!("expected Invalid, got {other:?}"),
    }
}

/// A team folder's review marks the switch as weakening the connection, and nothing else.
#[test]
fn only_the_switch_weakens_the_connection() {
    assert!(Field::LegacyAlgorithms.weakens_connection());
    assert_eq!(Field::LegacyAlgorithms.to_string(), "legacy_algorithms");
    for field in [
        Field::Host,
        Field::Auth,
        Field::Knock,
        Field::SessionAgentForwarding,
    ] {
        assert!(!field.weakens_connection(), "{field}");
    }
}

/// A key of a server's file reads as the field it names, so the review can ask the field.
#[test]
fn a_key_names_its_field() {
    for field in [
        Field::LegacyAlgorithms,
        Field::Host,
        Field::TerminalType,
        Field::SessionAgentForwarding,
        Field::SessionEnv("LANG".into()),
    ] {
        assert_eq!(
            Field::named(&field.to_string()),
            Some(field.clone()),
            "{field}"
        );
    }
    assert_eq!(Field::named("hops.1.host"), None);
    assert_eq!(Field::named("legacy"), None);
}
