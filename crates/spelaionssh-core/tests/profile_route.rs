//! A server's route from its network profile (SSH-33), end to end: the configuration resolves
//! the profile, `route::plan` turns it into the transport's route, and the transport logs in
//! through it to testing/docker's target. Without testing/docker's variables each test says it
//! was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use spelaion_transport::{HostInfo, Interaction, KnownHosts, Secret, SecretRequest, connect};
use spelaionssh_config::{Config, ConnectionId, ConnectionKey};
use spelaionssh_core::route::{Plan, RouteSecrets, plan};
use spelaionssh_testing as env;

/// Answers the proxy's password, and nothing else.
struct ProxyPassword;

#[async_trait]
impl Interaction for ProxyPassword {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("every key is pinned: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        match request {
            SecretRequest::ProxyPassword { .. } => Some(Secret::new(env::PROXY_PASSWORD)),
            other => panic!("only the proxy's password is asked: {other:?}"),
        }
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Resolves `servers/target.toml` through profile `tunnel` (written as `profile`) and logs in.
async fn logs_in_through(profile: &str) {
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let key = keys.join("id_ed25519");
    write(dir.path(), "tunnels/route.toml", profile);
    write(
        dir.path(),
        "servers/target.toml",
        &format!(
            "schema_version = 1\nhost = \"target\"\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\ntunnel = \"route\"\n",
            env::SSH_USER,
            key.display()
        ),
    );
    let config = Config::load(dir.path(), &[]);
    assert!(config.problems().is_empty(), "{:?}", config.problems());
    let connection = config
        .resolve_with(
            &ConnectionKey::personal(ConnectionId::new("target")),
            &|_| None,
        )
        .unwrap_or_else(|error| panic!("{error}"));
    let Plan::Connection { route } = plan(&connection, RouteSecrets::default()) else {
        panic!("an SSH server is a connection");
    };
    let known = KnownHosts {
        team_files: Vec::new(),
        user_file: Some(keys.join("known_hosts")),
        app_file: dir.path().join("app_known_hosts"),
    };
    tokio::time::timeout(
        Duration::from_secs(30),
        connect(&route, &known, Arc::new(ProxyPassword), |_| {}),
    )
    .await
    .expect("in time")
    .unwrap_or_else(|error| panic!("{error}"))
    .close()
    .await;
}

#[tokio::test]
async fn a_server_logs_in_through_a_profile_of_two_bastions() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (host, port) = bastion.rsplit_once(':').unwrap();
    let key = keys.join("id_ed25519");
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    logs_in_through(&format!(
        "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\nport = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
        user = env::SSH_USER,
        key = key.display(),
    ))
    .await;
}

#[tokio::test]
async fn a_server_logs_in_through_a_profile_of_a_proxy_and_a_hop() {
    let Some(socks) = env::address(env::SOCKS) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (host, port) = socks.rsplit_once(':').unwrap();
    let key = keys.join("id_ed25519");
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    logs_in_through(&format!(
        "schema_version = 1\n\n[proxy]\ntype = \"socks5\"\nhost = \"{host}\"\nport = {port}\nuser = \"{proxy_user}\"\n\n[[hops]]\nhost = \"{inner}\"\nport = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
        proxy_user = env::PROXY_USER,
        user = env::SSH_USER,
        key = key.display(),
    ))
    .await;
}
