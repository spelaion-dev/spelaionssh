//! A server's route from its network profile (SSH-33), end to end: the configuration resolves
//! the profile, `route::plan` turns it into the transport's route, and the transport logs in
//! through it to testing/docker's target. Without testing/docker's variables each test says it
//! was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use spelaion_transport::{
    HostInfo, Interaction, KnownHosts, NonInteractive, Secret, SecretRequest, connect_logged,
};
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
    logs_in_through_asking(profile, Arc::new(ProxyPassword)).await;
}

/// The same, with `ui` answering, and what the connection log says of it.
async fn logs_in_through_asking(profile: &str, ui: Arc<dyn Interaction>) -> Vec<String> {
    let Some(keys) = env::keys() else {
        return Vec::new();
    };
    let dir = spelaionssh_testing::folder();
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
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = log.clone();
    tokio::time::timeout(
        Duration::from_secs(30),
        connect_logged(
            &route,
            &known,
            ui,
            |_| {},
            move |event| sink.lock().unwrap().push(event.to_string()),
        ),
    )
    .await
    .expect("in time")
    .unwrap_or_else(|error| panic!("{error}"))
    .close()
    .await;
    log.lock().unwrap().clone()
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

/// A SOCKS4 proxy with a user id, alone and before a hop: the server's name is resolved on the
/// proxy's side (SOCKS4a: `target` and `bastion2` are names only there), nothing is asked, and
/// the connection log names the protocol.
#[tokio::test]
async fn a_server_logs_in_through_a_profile_of_a_socks4_proxy_with_and_without_a_hop() {
    let Some(socks4) = env::address(env::SOCKS4) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (host, port) = socks4.rsplit_once(':').unwrap();
    let alone = format!(
        "schema_version = 1\n\n[proxy]\ntype = \"socks4\"\nhost = \"{host}\"\nport = {port}\nuser = \"someone\"\n"
    );
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    let with_a_hop = format!(
        "{alone}\n[[hops]]\nhost = \"{inner}\"\nport = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
        user = env::SSH_USER,
        key = keys.join("id_ed25519").display(),
    );
    for profile in [alone, with_a_hop] {
        let log = logs_in_through_asking(&profile, Arc::new(NonInteractive)).await;
        let said = format!("through the SOCKS4 proxy {host}:{port}");
        assert!(log[0].ends_with(&said), "{log:#?}");
    }
}

/// testing/docker's keys and SOCKS proxy, or `None` (skipped) without its variables.
fn check_fixture() -> Option<(std::path::PathBuf, String, u16)> {
    let socks = env::address(env::SOCKS)?;
    let keys = env::keys()?;
    let (host, port) = socks.rsplit_once(':').unwrap();
    Some((keys, host.to_owned(), port.parse().unwrap()))
}

/// A profile of the SOCKS proxy, then bastion2, then `second` (an address inside the network).
fn proxy_and_two_hops(keys: &Path, proxy: (&str, u16), second: &str) -> String {
    let key = keys.join("id_ed25519");
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    let (second, second_port) = second.rsplit_once(':').unwrap();
    format!(
        "schema_version = 1\nconnect_timeout = 10\n\n[proxy]\ntype = \"socks5\"\nhost = \"{host}\"\nport = {port}\nuser = \"{proxy_user}\"\n\n[[hops]]\nhost = \"{inner}\"\nport = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{second}\"\nport = {second_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
        host = proxy.0,
        port = proxy.1,
        proxy_user = env::PROXY_USER,
        user = env::SSH_USER,
        key = key.display(),
    )
}

fn core_over(dir: &Path, keys: &Path) -> spelaionssh_core::Core {
    spelaionssh_core::Core::new(
        Config::load(dir, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(keys.join("known_hosts")),
            app_file: dir.join("app_known_hosts"),
        },
    )
}

fn outcomes(check: &spelaionssh_core::ConnectionCheck) -> Vec<(String, &'static str)> {
    use spelaionssh_core::{CheckOutcome, CheckPart};
    check
        .steps
        .iter()
        .map(|step| {
            let part = match &step.part {
                CheckPart::Tool { name } => format!("tool {name}"),
                CheckPart::Program { program, .. } => format!("program {program}"),
                CheckPart::Proxy { host, .. } => format!("proxy {host}"),
                CheckPart::Hop { number, host, .. } => format!("hop {number} {host}"),
                CheckPart::Server { host, .. } => format!("server {host}"),
            };
            let outcome = match &step.outcome {
                CheckOutcome::Reached => "reached",
                CheckOutcome::Failed { .. } => "failed",
                CheckOutcome::NotTried => "not tried",
            };
            (part, outcome)
        })
        .collect()
}

#[tokio::test]
async fn a_profile_of_a_proxy_and_two_hops_is_tested_part_by_part() {
    let Some((keys, host, port)) = check_fixture() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "tunnels/route.toml",
        &proxy_and_two_hops(&keys, (&host, port), env::inside::TARGET),
    );
    let core = core_over(dir.path(), &keys);
    let check = tokio::time::timeout(
        Duration::from_secs(60),
        core.check_profile("route", Arc::new(ProxyPassword)),
    )
    .await
    .expect("in time")
    .unwrap_or_else(|error| panic!("{error}"));
    assert!(check.passed(), "{check:?}");
    assert_eq!(
        outcomes(&check),
        [
            (format!("proxy {host}"), "reached"),
            ("hop 1 bastion2".to_owned(), "reached"),
            ("hop 2 target".to_owned(), "reached"),
        ]
    );
}

#[tokio::test]
async fn a_servers_test_names_the_hop_that_failed_and_tries_nothing_after_it() {
    let Some((keys, host, port)) = check_fixture() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    // The second hop's name does not exist inside the network: bastion2 cannot reach it.
    write(
        dir.path(),
        "tunnels/route.toml",
        &proxy_and_two_hops(&keys, (&host, port), "nowhere-9f3a:22"),
    );
    write(
        dir.path(),
        "servers/target.toml",
        &format!(
            "schema_version = 1\nhost = \"target\"\nuser = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\ntunnel = \"route\"\n",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        ),
    );
    let core = core_over(dir.path(), &keys);
    let check = tokio::time::timeout(
        Duration::from_secs(60),
        core.check_connection(
            &ConnectionKey::personal(ConnectionId::new("target")),
            Arc::new(ProxyPassword),
        ),
    )
    .await
    .expect("in time")
    .unwrap_or_else(|error| panic!("{error}"));
    assert!(!check.passed());
    assert_eq!(
        outcomes(&check),
        [
            (format!("proxy {host}"), "reached"),
            ("hop 1 bastion2".to_owned(), "reached"),
            ("hop 2 nowhere-9f3a".to_owned(), "failed"),
            ("server target".to_owned(), "not tried"),
        ]
    );
    let spelaionssh_core::CheckOutcome::Failed { kind, message } = &check.steps[2].outcome else {
        unreachable!()
    };
    assert!(message.contains("nowhere-9f3a"), "{message}");
    // The same kind a session that did not connect has, for the page to word: the hop counted
    // from 1 and its host, which the hop before it could not reach (SSH-206).
    let spelaionssh_core::FailureKind::NotForwarded { hop, .. } = kind else {
        panic!("{kind:?}")
    };
    assert_eq!((hop.number, hop.host.as_str()), (2, "nowhere-9f3a"));
}

#[tokio::test]
async fn a_telnet_device_behind_a_profile_is_the_last_part_of_its_test() {
    let Some((keys, host, port)) = check_fixture() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let key = keys.join("id_ed25519");
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    write(
        dir.path(),
        "tunnels/route.toml",
        &format!(
            "schema_version = 1\nconnect_timeout = 10\n\n[proxy]\ntype = \"socks5\"\nhost = \"{host}\"\nport = {port}\nuser = \"{proxy_user}\"\n\n[[hops]]\nhost = \"{inner}\"\nport = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
            proxy_user = env::PROXY_USER,
            user = env::SSH_USER,
            key = key.display(),
        ),
    );
    let (telnet, telnet_port) = env::inside::TELNET.rsplit_once(':').unwrap();
    write(
        dir.path(),
        "servers/switch.toml",
        &format!(
            "schema_version = 1\nprotocol = \"telnet\"\nhost = \"{telnet}\"\nport = {telnet_port}\ntunnel = \"route\"\n"
        ),
    );
    // Nothing listens on this port of the device.
    write(
        dir.path(),
        "servers/closed.toml",
        &format!(
            "schema_version = 1\nprotocol = \"telnet\"\nhost = \"{telnet}\"\nport = 2399\ntunnel = \"route\"\n"
        ),
    );
    let core = core_over(dir.path(), &keys);
    let test = |id: &'static str| {
        let core = core.clone();
        async move {
            tokio::time::timeout(
                Duration::from_secs(60),
                core.check_connection(
                    &ConnectionKey::personal(ConnectionId::new(id)),
                    Arc::new(ProxyPassword),
                ),
            )
            .await
            .expect("in time")
            .unwrap_or_else(|error| panic!("{error}"))
        }
    };
    let open = test("switch").await;
    assert!(open.passed(), "{open:?}");
    let closed = test("closed").await;
    assert_eq!(
        outcomes(&closed),
        [
            (format!("proxy {host}"), "reached"),
            ("hop 1 bastion2".to_owned(), "reached"),
            (format!("server {telnet}"), "failed"),
        ]
    );
}

#[tokio::test]
async fn a_changed_host_key_fails_its_part_of_the_test_and_is_never_offered() {
    let Some((keys, host, port)) = check_fixture() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "tunnels/route.toml",
        &proxy_and_two_hops(&keys, (&host, port), env::inside::TARGET),
    );
    // bastion2 is pinned to the target's keys: its own key is a changed one.
    let known = std::fs::read_to_string(keys.join("known_hosts")).unwrap();
    let pinned: String = known
        .lines()
        .filter(|line| line.starts_with("target "))
        .map(|line| format!("bastion2 {}\n", line.trim_start_matches("target ")))
        .collect();
    assert!(!pinned.is_empty(), "the target's keys are in the fixture");
    let user_file = dir.path().join("pinned_known_hosts");
    std::fs::write(&user_file, pinned).unwrap();
    let core = spelaionssh_core::Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(user_file),
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    // `ProxyPassword` panics if a key is offered for confirmation.
    let check = tokio::time::timeout(
        Duration::from_secs(60),
        core.check_profile("route", Arc::new(ProxyPassword)),
    )
    .await
    .expect("in time")
    .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        outcomes(&check),
        [
            (format!("proxy {host}"), "reached"),
            ("hop 1 bastion2".to_owned(), "failed"),
            ("hop 2 target".to_owned(), "not tried"),
        ]
    );
    assert!(
        !dir.path().join("app_known_hosts").exists(),
        "nothing was learned"
    );
}

/// A profile that needs a program before its route (`[before]`, SSH-398), which is not on this
/// machine: every way of opening a server through it, and its own test, end before a single
/// connection is made, to its first hop either. Alone in the file it leaves the direct route, so
/// the target itself is what listens here.
#[tokio::test]
async fn nothing_connects_while_the_program_its_profile_needs_first_does_not_run() {
    use spelaionssh_core::forwards::{Forward, ForwardState};
    use spelaionssh_core::{SessionState, TerminalSize};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let before = "schema_version = 1\n[before]\nprogram = \"no-such-vpn\"\nargs = [\"--key\", \"hunter2\"]\n";
    let hop = format!("[[hops]]\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\n");
    for profile in [before.to_owned(), format!("{before}{hop}")] {
        let dir = spelaionssh_testing::folder();
        write(dir.path(), "tunnels/route.toml", &profile);
        write(
            dir.path(),
            "servers/target.toml",
            &format!(
                "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\ntunnel = \"route\"\n"
            ),
        );
        let core = core_over(dir.path(), dir.path());
        let key = ConnectionKey::personal(ConnectionId::new("target"));
        let ui = || Arc::new(NonInteractive);
        let forward = Forward::Local {
            port: 0,
            to_host: "127.0.0.1".into(),
            to_port: 7777,
        };
        let size = TerminalSize { cols: 80, rows: 24 };
        let session = core.open(&key, size, ui()).await.expect("it resolves");
        let forward = core
            .open_forward(&key, forward, ui())
            .await
            .expect("it resolves");
        let mut refused = vec![core.open_files(&key, ui()).await.err().unwrap().to_string()];
        for check in [
            core.check_connection(&key, ui()).await.expect("it is run"),
            core.check_profile("route", ui()).await.expect("it is run"),
        ] {
            let (first, rest) = check.steps.split_first().expect("the program");
            let spelaionssh_core::CheckOutcome::Failed { message, .. } = &first.outcome else {
                panic!("{check:?}")
            };
            refused.push(message.clone());
            assert!(
                rest.iter()
                    .all(|step| step.outcome == spelaionssh_core::CheckOutcome::NotTried),
                "{check:?}"
            );
        }
        tokio::time::timeout(Duration::from_secs(30), async {
            while refused.len() < 5 {
                refused.truncate(3);
                for summary in core.sessions().iter().filter(|s| s.session == session) {
                    if let SessionState::Failed { failure, .. } = &summary.state {
                        refused.push(failure.message.to_string());
                    }
                }
                if let Some(ForwardState::Failed { message }) = core.forwards().state(forward) {
                    refused.push(message.to_string());
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the session and the forward fail in time");
        for message in refused {
            assert!(
                message.contains("no-such-vpn") && !message.contains("hunter2"),
                "{message}"
            );
        }
        let connected = tokio::time::timeout(Duration::from_millis(300), listener.accept()).await;
        assert!(connected.is_err(), "something connected: {connected:?}");
    }
}
