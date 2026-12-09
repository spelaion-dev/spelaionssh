//! Login commands (TERM-11, SSH-73): `[session] login_commands`, inherited from `_folder.toml`
//! as a whole list, with the files' variables, one line each, and SSH only.

use std::fs;
use std::path::Path;

use spelaionssh_config::{Config, ConnectionId, ConnectionKey, ResolveError};

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn invalid(error: ResolveError) -> String {
    match error {
        ResolveError::Invalid { problem, .. } => problem.to_string(),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn a_server_has_its_folders_login_commands_unless_it_says_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "user.toml", "[vars]\napp = \"payments\"\n");
    write(
        root,
        "servers/apps/_folder.toml",
        "schema_version = 1\n[session]\nlogin_commands = [\"cd /srv/${user.app}\", \"echo $$HOSTNAME\"]\n",
    );
    write(
        root,
        "servers/apps/web.toml",
        "schema_version = 1\nhost = \"web\"\n",
    );
    write(
        root,
        "servers/apps/db.toml",
        "schema_version = 1\nhost = \"db\"\n[session]\nlogin_commands = [\"sudo -iu postgres\"]\n",
    );
    write(
        root,
        "servers/plain.toml",
        "schema_version = 1\nhost = \"plain\"\n",
    );
    write(
        root,
        "servers/_folder.toml",
        "schema_version = 1\nuser = \"u\"\n",
    );
    let config = Config::load(root, &[]);

    // The folder's list, with its variables replaced and `$$` written as `$`.
    let web = config.resolve(&key("apps/web")).unwrap();
    assert_eq!(
        web.session.login_commands,
        ["cd /srv/payments", "echo $HOSTNAME"]
    );
    // A server's own list replaces the folder's whole: nothing of it is added.
    let db = config.resolve(&key("apps/db")).unwrap();
    assert_eq!(db.session.login_commands, ["sudo -iu postgres"]);
    // None at all: nothing is sent.
    let plain = config.resolve(&key("plain")).unwrap();
    assert!(plain.session.login_commands.is_empty());
}

#[test]
fn a_login_command_is_one_line_that_says_something() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "servers/breaks.toml",
        "schema_version = 1\nhost = \"h\"\n[session]\nlogin_commands = [\"cd /srv\", \"echo a\\nrm -rf ~\"]\n",
    );
    write(
        root,
        "servers/escape.toml",
        "schema_version = 1\nhost = \"h\"\n[session]\nlogin_commands = [\"printf '\\u001b[2J'\"]\n",
    );
    write(
        root,
        "servers/empty.toml",
        "schema_version = 1\nhost = \"h\"\n[session]\nlogin_commands = [\"uptime\", \"  \"]\n",
    );
    write(
        root,
        "servers/tab.toml",
        "schema_version = 1\nhost = \"h\"\n[session]\nlogin_commands = [\"printf 'a\\tb'\"]\n",
    );
    write(
        root,
        "servers/_folder.toml",
        "schema_version = 1\nuser = \"u\"\n",
    );
    let config = Config::load(root, &[]);

    let message = invalid(config.resolve(&key("breaks")).unwrap_err());
    assert!(message.contains("command 2 has a line break"), "{message}");
    let message = invalid(config.resolve(&key("escape")).unwrap_err());
    assert!(message.contains("command 1 has a line break"), "{message}");
    let message = invalid(config.resolve(&key("empty")).unwrap_err());
    assert!(message.contains("command 2 is empty"), "{message}");
    // A tab is part of a line.
    assert_eq!(
        config.resolve(&key("tab")).unwrap().session.login_commands,
        ["printf 'a\tb'"]
    );
}

#[test]
fn a_telnet_device_has_no_login_commands() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // A folder's list does not reach a Telnet device: its login is its own prompts.
    write(
        root,
        "servers/lab/_folder.toml",
        "schema_version = 1\n[session]\nlogin_commands = [\"show version\"]\n",
    );
    write(
        root,
        "servers/lab/switch.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.1\"\n",
    );
    // Its own is refused, as all of `[session]` is for one.
    write(
        root,
        "servers/lab/router.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.2\"\n[session]\nlogin_commands = [\"show version\"]\n",
    );
    let config = Config::load(root, &[]);

    let switch = config.resolve(&key("lab/switch")).unwrap();
    assert!(switch.session.login_commands.is_empty());
    let message = invalid(config.resolve(&key("lab/router")).unwrap_err());
    assert!(
        message.contains("`[session]` is not for a Telnet server"),
        "{message}"
    );
}
