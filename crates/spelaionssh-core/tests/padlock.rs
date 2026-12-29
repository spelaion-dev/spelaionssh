//! What a session says of each hop's key exchange, host key and the person's login, each
//! post-quantum or not (AUTH-10, ADR-029): `CoreEvent::KeyExchanges` and the session's summary,
//! against testing/docker's servers (its README). Without their variables the tests say they
//! were skipped, and skipped is not tested. What each case is made of (a certificate from a
//! hybrid authority, a hybrid key of the person's) is the transport's `tests/hop_keys.rs`.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::ConnectionId;
use spelaionssh_core::{
    Config, ConnectionKey, Core, CoreEvent, HopKeyExchange, HostInfo, HostKeyPart, Interaction,
    KnownHosts, LoginPart, Secret, SecretRequest, SessionState, TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };
const HYBRID: &str = "ssh-mldsa44-ed25519";

/// Answers the target's password, and nothing else.
struct Person;

#[async_trait]
impl Interaction for Person {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("every host key is pinned: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        match request {
            SecretRequest::Password { .. } => Some(Secret::new(env::SSH_PASSWORD)),
            other => panic!("only the password is asked: {other:?}"),
        }
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `type base64` of a `.pub` file of testing/docker's keys.
fn public(keys: &Path, file: &str) -> String {
    let text = std::fs::read_to_string(keys.join(file))
        .unwrap_or_else(|e| panic!("{file}: {e} (has testing/docker made its keys?)"));
    text.split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

fn split(addr: &str) -> (String, u16) {
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    (host.into(), port.parse().expect("port"))
}

/// Opens the personal folder `root`'s server `id`, with `known_hosts` as the app's own file,
/// and gives the hops its session announced, once its connection was up, and its summary's.
async fn hops_of(root: &Path, known_hosts: &str, id: &str) -> Vec<HopKeyExchange> {
    let app_file = root.join("known_hosts");
    std::fs::write(&app_file, known_hosts).unwrap();
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file,
        },
    );
    let mut events = core.subscribe();
    let session = core
        .open(
            &ConnectionKey::personal(ConnectionId::new(id)),
            SIZE,
            Arc::new(Person),
        )
        .await
        .expect("the server resolves");
    let mut announced = None;
    let waited = tokio::time::timeout(LIMIT, async {
        loop {
            match events.recv().await.expect("the core is there") {
                CoreEvent::KeyExchanges {
                    session: of,
                    exchanges,
                } if of == session => announced = Some(exchanges),
                CoreEvent::SessionChanged {
                    session: of,
                    state: SessionState::Connected,
                } if of == session => return,
                CoreEvent::SessionChanged {
                    session: of,
                    state: SessionState::Failed { failure },
                } if of == session => panic!("{id} failed: {failure:?}"),
                _ => {}
            }
        }
    })
    .await;
    assert!(waited.is_ok(), "{id} did not connect in time");
    let announced = announced.expect("announced before the session is connected");
    let summary = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == session)
        .expect("listed");
    assert_eq!(
        summary.key_exchanges, announced,
        "a window that comes later learns it"
    );
    core.close(session);
    announced
}

fn server(host: &str, port: u16, auth: &str, key: Option<&Path>) -> String {
    let mut text = format!(
        "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = {auth}\n",
        env::SSH_USER
    );
    if let Some(key) = key {
        text.push_str(&format!("identity_file = '{}'\n", key.display()));
    }
    text
}

fn classical_key() -> LoginPart {
    LoginPart::Key {
        algorithm: "ssh-ed25519".into(),
        post_quantum: false,
    }
}

/// testing/docker's hybrid server, its hybrid key pinned: the host key is post-quantum. The
/// person's key is testing/docker's classical one, so the session is not post-quantum
/// throughout, though its padlock is green.
#[tokio::test(flavor = "multi_thread")]
async fn a_hybrid_host_key_is_said_post_quantum_beside_a_classical_login() {
    let (Some(addr), Some(keys)) = (env::address(env::SSH_HYBRID), env::keys()) else {
        return;
    };
    let (host, port) = split(&addr);
    let dir = spelaionssh_testing::folder();
    let identity = keys.join("id_ed25519");
    write(
        dir.path(),
        "servers/hybrid.toml",
        &server(&host, port, "[\"key\"]", Some(&identity)),
    );
    let pinned = format!(
        "[{host}]:{port} {}\n",
        public(&keys, "hostkeys/hybrid/ssh_host_mldsa44_ed25519_key.pub")
    );
    let hops = hops_of(dir.path(), &pinned, "hybrid").await;
    let [hop] = hops.as_slice() else {
        panic!("one hop: {hops:?}");
    };
    assert_eq!(hop.hop, 1);
    assert!(
        hop.post_quantum,
        "OpenSSH 10.6 agrees a post-quantum exchange: {hop:?}"
    );
    assert_eq!(
        hop.host_key,
        HostKeyPart::Key {
            algorithm: HYBRID.into(),
            post_quantum: true,
        }
    );
    assert_eq!(hop.login, classical_key());
    assert!(!HopKeyExchange::post_quantum_throughout(&hops));
}

/// The hybrid server's certificate, from testing/docker's classical host authority, is said as
/// a certificate whose authority is classical: not post-quantum.
#[tokio::test(flavor = "multi_thread")]
async fn a_hybrid_host_certificate_from_a_classical_authority_is_said_not_post_quantum() {
    let (Some(addr), Some(keys)) = (env::address(env::SSH_HYBRID), env::keys()) else {
        return;
    };
    let (host, port) = split(&addr);
    let dir = spelaionssh_testing::folder();
    let identity = keys.join("id_ed25519");
    write(
        dir.path(),
        "servers/hybrid.toml",
        &server(&host, port, "[\"key\"]", Some(&identity)),
    );
    let known = format!(
        "@cert-authority [{host}]:{port} {}\n[{host}]:{port} {}\n",
        public(&keys, "host_ca.pub"),
        public(&keys, "hostkeys/hybrid/ssh_host_mldsa44_ed25519_key.pub")
    );
    let hops = hops_of(dir.path(), &known, "hybrid").await;
    assert_eq!(
        hops.iter()
            .map(|hop| hop.host_key.clone())
            .collect::<Vec<_>>(),
        [HostKeyPart::Certificate {
            algorithm: HYBRID.into(),
            authority: "ssh-ed25519".into(),
            post_quantum: false,
        }]
    );
}

/// A classical host key, and a password: no key of the person's.
#[tokio::test(flavor = "multi_thread")]
async fn a_classical_host_key_and_a_password_are_said_so() {
    let (Some(addr), Some(keys)) = (env::address(env::SSH_TARGET), env::keys()) else {
        return;
    };
    let (host, port) = split(&addr);
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "servers/target.toml",
        &server(&host, port, "[\"password\"]", None),
    );
    let pinned = format!(
        "[{host}]:{port} {}\n",
        public(&keys, "hostkeys/target/ssh_host_ed25519_key.pub")
    );
    let hops = hops_of(dir.path(), &pinned, "target").await;
    let [hop] = hops.as_slice() else {
        panic!("one hop: {hops:?}");
    };
    assert_eq!(
        hop.host_key,
        HostKeyPart::Key {
            algorithm: "ssh-ed25519".into(),
            post_quantum: false,
        }
    );
    assert_eq!(hop.login, LoginPart::Password);
}

/// A server behind a profile of two bastions: three hops, each with its own exchange, host key
/// and login, counted from 1.
#[tokio::test(flavor = "multi_thread")]
async fn each_hop_of_a_route_is_said() {
    let (Some(bastion), Some(keys)) = (env::address(env::SSH_BASTION), env::keys()) else {
        return;
    };
    let (host, port) = split(&bastion);
    let (inner, inner_port) = split(env::inside::BASTION2);
    let key = keys.join("id_ed25519");
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "tunnels/route.toml",
        &format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\nport = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
            user = env::SSH_USER,
            key = key.display(),
        ),
    );
    let (target, target_port) = split(env::inside::TARGET);
    let mut text = server(&target, target_port, "[\"key\"]", Some(&key));
    text.push_str("tunnel = \"route\"\n");
    write(dir.path(), "servers/target.toml", &text);
    let known = std::fs::read_to_string(keys.join("known_hosts")).unwrap();
    let hops = hops_of(dir.path(), &known, "target").await;
    assert_eq!(
        hops.iter().map(|hop| hop.hop).collect::<Vec<_>>(),
        [1, 2, 3],
        "{hops:?}"
    );
    for hop in &hops {
        assert_eq!(
            hop.host_key,
            HostKeyPart::Key {
                algorithm: "ssh-ed25519".into(),
                post_quantum: false,
            },
            "{hop:?}"
        );
        assert_eq!(hop.login, classical_key(), "{hop:?}");
    }
    assert!(!HopKeyExchange::post_quantum_throughout(&hops));
}

/// One hop with these parts, for the rule of "post-quantum throughout".
fn hop(exchange: bool, host_key: HostKeyPart, login: LoginPart) -> HopKeyExchange {
    HopKeyExchange {
        hop: 1,
        name: if exchange {
            "mlkem768x25519-sha256"
        } else {
            "curve25519-sha256"
        }
        .into(),
        post_quantum: exchange,
        host_key,
        login,
    }
}

fn hybrid_host() -> HostKeyPart {
    HostKeyPart::Key {
        algorithm: HYBRID.into(),
        post_quantum: true,
    }
}

fn hybrid_login() -> LoginPart {
    LoginPart::Key {
        algorithm: HYBRID.into(),
        post_quantum: true,
    }
}

/// Post-quantum throughout only when every part of every hop is; a password or a challenge
/// counts neither for nor against; no hop is not.
#[test]
fn post_quantum_throughout_needs_every_part_of_every_hop() {
    let throughout = HopKeyExchange::post_quantum_throughout;
    assert!(!throughout(&[]));
    assert!(throughout(&[hop(true, hybrid_host(), hybrid_login())]));
    for login in [LoginPart::Password, LoginPart::KeyboardInteractive] {
        assert!(throughout(&[hop(true, hybrid_host(), login)]));
    }
    let certificate = LoginPart::Certificate {
        algorithm: HYBRID.into(),
        authority: HYBRID.into(),
        post_quantum: true,
    };
    assert!(throughout(&[hop(true, hybrid_host(), certificate)]));
    // Any one part classical, on any hop.
    assert!(!throughout(&[hop(false, hybrid_host(), hybrid_login())]));
    assert!(!throughout(&[hop(true, hybrid_host(), classical_key())]));
    for host_key in [
        HostKeyPart::Key {
            algorithm: "ssh-ed25519".into(),
            post_quantum: false,
        },
        HostKeyPart::Certificate {
            algorithm: HYBRID.into(),
            authority: "ssh-ed25519".into(),
            post_quantum: false,
        },
        HostKeyPart::ClassicalAuthorityTrusted {
            algorithm: HYBRID.into(),
        },
    ] {
        assert!(!throughout(&[hop(true, host_key, hybrid_login())]));
    }
    let good = hop(true, hybrid_host(), hybrid_login());
    let weak = HopKeyExchange {
        hop: 2,
        ..hop(true, hybrid_host(), classical_key())
    };
    assert!(!throughout(&[good.clone(), weak]));
    assert!(throughout(&[
        good.clone(),
        HopKeyExchange { hop: 2, ..good }
    ]));
}

/// The parts cross to the app as their `kind` and fields: what the page's generated types
/// read.
#[test]
fn the_parts_cross_by_their_kind() {
    let json = serde_json::to_value(hop(true, hybrid_host(), LoginPart::Password)).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "hop": 1,
            "name": "mlkem768x25519-sha256",
            "post_quantum": true,
            "host_key": { "kind": "key", "algorithm": HYBRID, "post_quantum": true },
            "login": { "kind": "password" },
        })
    );
    let under = serde_json::to_value(HostKeyPart::ClassicalAuthorityTrusted {
        algorithm: HYBRID.into(),
    })
    .unwrap();
    assert_eq!(
        under,
        serde_json::json!({ "kind": "classical_authority_trusted", "algorithm": HYBRID })
    );
}
