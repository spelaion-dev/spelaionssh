//! Making a key and installing its public half on a server (SSH-136, AUTH-9), against
//! testing/docker's target, whose sshd also reads each user's `~/.ssh/authorized_keys`. Without
//! testing/docker's variables the test says it was skipped, and skipped is not tested.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use spelaion_transport::{
    AuthMethod, HopSpec, KeyFormats, KeyKind, NewKey, OpensshKdf, PpkKdf, RouteSpec,
    change_passphrase, connect, generate, public_line, save_as_openssh,
};
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::files::{FilesError, RemotePath};
use spelaionssh_core::{
    Config, Core, HostInfo, Interaction, KnownHosts, NonInteractive, Secret, SecretRequest,
};
use spelaionssh_testing as env;

/// A new Ed25519 key at `path` and its `.pub`, as "Generate a key…" makes one by default.
fn generate_key(path: &Path, passphrase: Option<&Secret>, comment: &str) -> Result<String, String> {
    let request = NewKey {
        kind: KeyKind::Ed25519,
        comment: comment.to_owned(),
        formats: KeyFormats::default(),
        openssh_kdf: OpensshKdf::default(),
        ppk_kdf: PpkKdf::default(),
    };
    generate(path, passphrase, &request)
        .map(|made| made.description.public_line)
        .map_err(|error| error.to_string())
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Answers a key's passphrase with `answer`.
struct Passphrase(&'static str);

#[async_trait]
impl Interaction for Passphrase {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("every key is pinned: {host:?}");
    }
    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        match request {
            SecretRequest::KeyPassphrase { .. } => Some(Secret::new(self.0)),
            other => panic!("only a key's passphrase: {other:?}"),
        }
    }
}

/// Whether the target lets `key` log in, with `passphrase` for it.
async fn logs_in_with(keys: &Path, key: &Path, passphrase: &'static str) -> bool {
    let target = env::address(env::SSH_TARGET).expect("the target");
    let (host, port) = target.rsplit_once(':').unwrap();
    let route = RouteSpec {
        hops: vec![HopSpec {
            host: host.into(),
            port: port.parse().unwrap(),
            user: env::SSH_USER.into(),
            auth: vec![AuthMethod::Key],
            identity_file: Some(key.to_path_buf()),
            password: None,
            command: None,
            certificate: None,
        }],
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let known = KnownHosts {
        team_files: Vec::new(),
        user_file: Some(keys.join("known_hosts")),
        app_file: dir.path().join("app_known_hosts"),
    };
    match tokio::time::timeout(
        Duration::from_secs(30),
        connect(&route, &known, Arc::new(Passphrase(passphrase)), |_| {}),
    )
    .await
    .expect("in time")
    {
        Ok(connection) => {
            connection.close().await;
            true
        }
        Err(_) => false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_key_is_installed_once_and_logs_in() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (host, port) = target.rsplit_once(':').unwrap();
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "servers/target.toml",
        &format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        ),
    );
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(keys.join("known_hosts")),
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    let server = ConnectionKey::personal(ConnectionId::new("target"));
    let files = core
        .open_files(&server, Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    let home = files.real_path(&RemotePath::from(".")).await.unwrap();
    let ssh_dir = home.join(b".ssh");
    let authorized = ssh_dir.join(b"authorized_keys");
    // From nothing: the folder and the file are made, owner-only.
    let _ = files.remove_tree(&ssh_dir).await;

    let local = tempfile::tempdir().unwrap();
    let new_key: PathBuf = local.path().join("id_new");
    let line = generate_key(&new_key, Some(&Secret::new("new-pass")), "installed@test").unwrap();
    assert!(
        !logs_in_with(&keys, &new_key, "new-pass").await,
        "not installed yet"
    );
    assert!(
        core.install_public_key(&server, &line, Arc::new(NonInteractive))
            .await
            .expect("installed")
    );
    assert_eq!(
        files
            .stat(&ssh_dir)
            .await
            .unwrap()
            .permissions
            .map(|mode| mode & 0o777),
        Some(0o700),
        "owner-only (a setgid bit the home folder passes on is kept)"
    );
    assert_eq!(
        files
            .stat(&authorized)
            .await
            .unwrap()
            .permissions
            .map(|mode| mode & 0o777),
        Some(0o600)
    );
    assert!(
        logs_in_with(&keys, &new_key, "new-pass").await,
        "the new key logs in"
    );

    // Twice: one line.
    assert!(
        !core
            .install_public_key(&server, &line, Arc::new(NonInteractive))
            .await
            .expect("already there")
    );
    let read = |name: &str| local.path().join(name);
    files
        .download(&authorized, &read("after-twice"))
        .await
        .unwrap();
    let text = std::fs::read_to_string(read("after-twice")).unwrap();
    assert_eq!(text.matches(line.as_str()).count(), 1, "{text}");

    // An existing file keeps its other lines and its permissions, and a last line with no end
    // is not joined to the key.
    let existing = "# kept\nssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA6rWI3G1sz07DnfFlrouTcysQlj2P+jpNSOEWD9OJ3X other";
    std::fs::write(read("existing"), existing).unwrap();
    files.upload(&read("existing"), &authorized).await.unwrap();
    files.set_permissions(&authorized, 0o640).await.unwrap();
    assert!(
        core.install_public_key(&server, &line, Arc::new(NonInteractive))
            .await
            .unwrap()
    );
    files
        .download(&authorized, &read("after-existing"))
        .await
        .unwrap();
    let text = std::fs::read_to_string(read("after-existing")).unwrap();
    assert_eq!(text, format!("{existing}\n{line}\n"));
    assert_eq!(
        files.stat(&authorized).await.unwrap().permissions,
        Some(0o640)
    );
    assert!(logs_in_with(&keys, &new_key, "new-pass").await);

    // A key whose passphrase was changed still logs in, with the new one.
    change_passphrase(
        &new_key,
        Some(&Secret::new("new-pass")),
        Some(&Secret::new("changed")),
    )
    .unwrap();
    assert!(
        logs_in_with(&keys, &new_key, "changed").await,
        "the changed key logs in"
    );
    assert_eq!(public_line(&new_key).unwrap(), line, "the same key");

    // A PuTTY key saved as an OpenSSH one, installed, logs in.
    let ppk = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../spelaion-transport/tests/fixtures/ppk/ppk_ed25519_v3_pass.ppk");
    let converted = local.path().join("from_ppk");
    let ppk_line =
        save_as_openssh(&ppk, Some(&Secret::new(env::KEY_PASSPHRASE)), &converted).unwrap();
    assert!(
        core.install_public_key(&server, &ppk_line, Arc::new(NonInteractive))
            .await
            .unwrap()
    );
    assert!(
        logs_in_with(&keys, &converted, env::KEY_PASSPHRASE).await,
        "the converted key logs in"
    );
    assert!(ppk.exists(), "the .ppk is kept");

    // What is not a public key is refused before the server is asked; a comment cannot make two
    // lines.
    assert!(
        core.install_public_key(&server, "rm -rf ~", Arc::new(NonInteractive))
            .await
            .is_err()
    );

    // Leave the user's .ssh as the other tests expect it: absent.
    files.remove_tree(&ssh_dir).await.unwrap();
}

/// The install is a script in POSIX `sh` (ADR-022): a login whose shell is `fish` or `tcsh` is
/// asked first with a fixed probe, and the script is never sent to it. The refusal says why,
/// where each of those shells would only have said the script's syntax is not its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_not_installed_through_a_login_shell_that_is_not_posix() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (host, port) = target.rsplit_once(':').unwrap();
    for user in env::SSH_USERS_NOT_POSIX {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "servers/target.toml",
            &format!(
                "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\n",
                keys.join("id_ed25519").display()
            ),
        );
        let core = Core::new(
            Config::load(dir.path(), &[]),
            KnownHosts {
                team_files: Vec::new(),
                user_file: Some(keys.join("known_hosts")),
                app_file: dir.path().join("app_known_hosts"),
            },
        );
        let server = ConnectionKey::personal(ConnectionId::new("target"));
        let local = tempfile::tempdir().unwrap();
        let line = generate_key(
            &local.path().join("id_refused"),
            Some(&Secret::new("new-pass")),
            "refused@test",
        )
        .unwrap();
        let error = core
            .install_public_key(&server, &line, Arc::new(NonInteractive))
            .await
            .expect_err("the script is not sent to this shell");
        assert!(error.to_string().contains("POSIX shell"), "{user}: {error}");
        // Nothing was made. SFTP needs nothing of the shell's syntax, so the files still open.
        let files = core
            .open_files(&server, Arc::new(NonInteractive))
            .await
            .unwrap_or_else(|error| panic!("{user}: {error}"));
        let home = files.real_path(&RemotePath::from(".")).await.unwrap();
        assert!(
            matches!(
                files.stat(&home.join(b".ssh")).await,
                Err(FilesError::NoSuchFile { .. })
            ),
            "{user}: ~/.ssh was made"
        );
    }
}
