//! What a session takes from the person's settings when its server's files say nothing
//! (SSH-149): the terminal type it announces, for saved and quick connections alike, while a
//! server's own word, or a folder's, still wins.

use std::fs;
use std::path::Path;

use spelaionssh_config::{Config, ConnectionId, ConnectionKey, QuickTarget};

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
}

fn term_type(config: &Config, id: &str) -> String {
    config
        .resolve_with(&ConnectionKey::personal(ConnectionId::new(id)), &|_| None)
        .unwrap()
        .terminal
        .term_type
}

#[test]
fn a_server_that_names_no_terminal_type_takes_the_settings_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ssh = "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n";
    write(root, "servers/plain.toml", ssh);
    write(
        root,
        "servers/own.toml",
        &format!("{ssh}[terminal]\ntype = \"vt220\"\n"),
    );
    write(
        root,
        "servers/lab/_folder.toml",
        "schema_version = 1\n[terminal]\ntype = \"linux\"\n",
    );
    write(root, "servers/lab/inherits.toml", ssh);

    // No settings: the built-in type.
    let config = Config::load(root, &[]);
    assert_eq!(term_type(&config, "plain"), "xterm-256color");

    let config = Config::load(root, &[]).with_terminal_type(" screen-256color ");
    assert_eq!(term_type(&config, "plain"), "screen-256color");
    assert_eq!(term_type(&config, "own"), "vt220");
    assert_eq!(term_type(&config, "lab/inherits"), "linux");
    let quick = QuickTarget::parse("ana@10.0.0.9").unwrap();
    assert_eq!(
        config.resolve_quick(&quick).terminal.term_type,
        "screen-256color"
    );

    // A blank setting keeps the built-in type.
    let config = Config::load(root, &[]).with_terminal_type("  ");
    assert_eq!(term_type(&config, "plain"), "xterm-256color");
}
