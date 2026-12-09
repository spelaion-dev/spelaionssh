//! `certificate` in a server's file (AUTH-1, SSH-31): the OpenSSH certificate of its key when
//! it is not beside the key. The server's own: a folder cannot name one, and a Telnet server
//! cannot have one.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, ResolveError, ResolvedConnection, ResolvedEndpoint,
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

fn certificate(connection: &ResolvedConnection) -> Option<PathBuf> {
    match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => server.certificate.clone(),
        other => panic!("an SSH server: {other:?}"),
    }
}

#[test]
fn a_servers_own_file_names_its_certificate() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/with.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nidentity_file = \"/keys/id\"\ncertificate = \"/certs/id-cert.pub\"\n",
    );
    write(
        dir.path(),
        "servers/without.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\nidentity_file = \"/keys/id\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    assert_eq!(
        certificate(&resolve(&config, "with").unwrap()),
        Some(PathBuf::from("/certs/id-cert.pub"))
    );
    assert_eq!(certificate(&resolve(&config, "without").unwrap()), None);
}

#[test]
fn a_folder_cannot_name_one_and_telnet_cannot_have_one() {
    let dir = tempfile::tempdir().unwrap();
    // A folder that names one is a broken file: it would sign every server's key with one
    // certificate. Its server is listed with the problem, and not resolved from it.
    write(
        dir.path(),
        "servers/team/_folder.toml",
        "schema_version = 1\ncertificate = \"/certs/all.pub\"\n",
    );
    write(
        dir.path(),
        "servers/team/web.toml",
        "schema_version = 1\nhost = \"h\"\nuser = \"u\"\n",
    );
    write(
        dir.path(),
        "servers/panel.toml",
        "schema_version = 1\nprotocol = \"telnet\"\nhost = \"10.0.0.9\"\ncertificate = \"/certs/x.pub\"\n",
    );
    let config = Config::load(dir.path(), &[]);
    if let Ok(web) = resolve(&config, "team/web") {
        assert_eq!(
            certificate(&web),
            None,
            "a folder's certificate reached a server"
        );
    }
    match resolve(&config, "panel") {
        Err(ResolveError::Invalid { problem, .. }) => {
            let message = problem.to_string();
            assert!(message.contains("certificate"), "{message}")
        }
        other => panic!("expected Invalid, got {other:?}"),
    }
}
