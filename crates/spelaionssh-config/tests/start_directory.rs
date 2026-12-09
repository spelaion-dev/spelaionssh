//! `[session] start_directory` (TERM-10, SSH-120): the directory a server's shell starts in and
//! its file explorer opens in, inherited from a folder like the rest of `[session]`.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{Config, ConnectionId, ConnectionKey, Field, ResolveError};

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

fn invalid_message(error: ResolveError) -> String {
    match error {
        ResolveError::Invalid { problem, .. } => problem.to_string(),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn a_server_starts_where_its_folder_says_unless_it_says_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let folder = write(
        dir.path(),
        "servers/apps/_folder.toml",
        "schema_version = 1\n\n[session]\nstart_directory = \"/srv/app's data\"\n",
    );
    write(
        dir.path(),
        "servers/apps/web.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    let own = write(
        dir.path(),
        "servers/apps/home.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n\n[session]\nstart_directory = \"~\"\n",
    );
    write(
        dir.path(),
        "servers/plain.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    let config = Config::load(dir.path(), &[]);

    let web = config.resolve(&personal("apps/web")).unwrap();
    assert_eq!(
        web.session.start_directory.as_deref(),
        Some("/srv/app's data")
    );
    let inherited = config.inherited(&personal("apps/web")).unwrap();
    assert_eq!(
        inherited.origin(&Field::SessionStartDirectory),
        Some(folder.as_path())
    );

    let home = config.resolve(&personal("apps/home")).unwrap();
    assert_eq!(home.session.start_directory.as_deref(), Some("~"));
    let inherited = config.inherited(&personal("apps/home")).unwrap();
    assert_eq!(
        inherited.origin(&Field::SessionStartDirectory),
        Some(own.as_path())
    );

    let plain = config.resolve(&personal("plain")).unwrap();
    assert_eq!(plain.session.start_directory, None);
}

#[test]
fn an_empty_directory_is_invalid_and_says_what_to_write() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/empty.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n\n[session]\nstart_directory = \"\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let empty = invalid_message(config.resolve(&personal("empty")).unwrap_err());
    assert!(
        empty.contains("`session.start_directory` is empty: `~` is the home directory"),
        "{empty}"
    );
}

#[test]
fn a_telnet_server_neither_takes_nor_inherits_a_start_directory() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/net/_folder.toml",
        "schema_version = 1\n\n[session]\nstart_directory = \"/srv\"\n",
    );
    write(
        dir.path(),
        "servers/net/switch.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"h\"\n",
    );
    write(
        dir.path(),
        "servers/own.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"h\"\n\n[session]\nstart_directory = \"/srv\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    let switch = config.resolve(&personal("net/switch")).unwrap();
    assert_eq!(switch.session.start_directory, None);
    let own = invalid_message(config.resolve(&personal("own")).unwrap_err());
    assert!(
        own.contains("`[session]` is not for a Telnet server"),
        "{own}"
    );
}
