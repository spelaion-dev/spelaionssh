//! A server's `[[forwards]]` (SSH-68, FWD-1): read, inherited from its folders as a list that
//! replaces, checked when the connection resolves, and never a Telnet server's.

use std::fs;
use std::path::Path;

use spelaionssh_config::{Config, ConnectionId, ConnectionKey, ForwardKind, ResolveError};

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

#[test]
fn forwards_resolve_checked_and_a_folder_s_reach_its_servers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "servers/prod/_folder.toml",
        "schema_version = 1\nuser = \"u\"\n[[forwards]]\ntype = \"dynamic\"\nport = 1080\n",
    );
    write(
        root,
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"web\"\n",
    );
    write(
        root,
        "servers/prod/db.toml",
        "schema_version = 1\nhost = \"db\"\n[[forwards]]\ntype = \"local\"\nport = 15432\n\
         to_host = \"127.0.0.1\"\nto_port = 5432\n",
    );
    write(
        root,
        "servers/prod/none.toml",
        "schema_version = 1\nhost = \"n\"\nforwards = []\n",
    );
    write(
        root,
        "servers/bad.toml",
        "schema_version = 1\nhost = \"b\"\nuser = \"u\"\n[[forwards]]\ntype = \"local\"\nport = 1\n",
    );
    write(
        root,
        "servers/socks.toml",
        "schema_version = 1\nhost = \"s\"\nuser = \"u\"\n[[forwards]]\ntype = \"dynamic\"\nport = 1\nto_port = 2\n",
    );
    write(
        root,
        "servers/switch.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"sw\"\n[[forwards]]\ntype = \"dynamic\"\nport = 1\n",
    );
    write(
        root,
        "servers/prod/old.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"old\"\n",
    );
    let config = Config::load(root, &[]);

    // The folder's reaches a server that says none of its own.
    let web = config.resolve(&key("prod/web")).unwrap();
    assert_eq!(web.forwards.len(), 1);
    assert_eq!(web.forwards[0].kind, ForwardKind::Dynamic);
    assert!(
        config
            .inherited(&key("prod/web"))
            .unwrap()
            .origin(&spelaionssh_config::Field::Forwards)
            .is_some(),
        "the folder's forwards are shown with their file"
    );
    // A server's own list replaces the folder's, and `[]` says none.
    let db = config.resolve(&key("prod/db")).unwrap();
    assert_eq!(db.forwards.len(), 1);
    assert_eq!(db.forwards[0].kind, ForwardKind::Local);
    assert_eq!(db.forwards[0].to_port, Some(5432));
    assert!(
        config
            .resolve(&key("prod/none"))
            .unwrap()
            .forwards
            .is_empty()
    );
    // A folder's do not reach a Telnet server; its own are refused.
    assert!(
        config
            .resolve(&key("prod/old"))
            .unwrap()
            .forwards
            .is_empty()
    );
    for (id, says) in [
        ("bad", "needs `to_host` and `to_port`"),
        ("socks", "no `to_host` or `to_port`"),
        ("switch", "a Telnet server has no forwards"),
    ] {
        match config.resolve(&key(id)) {
            Err(ResolveError::Invalid { problem, .. }) => {
                let message = problem.to_string();
                assert!(message.contains(says), "{id}: {message}")
            }
            other => panic!("{id}: expected Invalid, got {other:?}"),
        }
    }
}
