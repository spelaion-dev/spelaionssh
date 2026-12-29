//! Port forwards (SSH-67) against testing/docker, through both bastions, with no terminal open:
//! the connection is held for the forwards alone. The service behind the bastions is the
//! target's echo service, which listens only on the target's own loopback (127.0.0.1:7777).
//! Without testing/docker's variables the test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::forwards::{Forward, ForwardId, ForwardState, Forwards};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const LIMIT: Duration = Duration::from_secs(30);

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Waits until `id` listens, and gives its port.
async fn listening(forwards: &Forwards, id: ForwardId) -> u32 {
    let mut events = forwards.subscribe();
    tokio::time::timeout(LIMIT, async {
        loop {
            match forwards.state(id) {
                Some(ForwardState::Listening { port }) => return port,
                Some(ForwardState::Failed { message }) => panic!("failed: {message}"),
                _ => {}
            }
            events.recv().await;
        }
    })
    .await
    .expect("listening in time")
}

/// Sends a line on `stream` and expects it back.
async fn echoes(stream: &mut TcpStream, line: &[u8]) {
    stream.write_all(line).await.unwrap();
    let mut back = vec![0u8; line.len()];
    tokio::time::timeout(LIMIT, stream.read_exact(&mut back))
        .await
        .expect("the echo in time")
        .unwrap();
    assert_eq!(back, line);
}

/// A SOCKS5 CONNECT to `host:port` through the proxy on `127.0.0.1:proxy`.
async fn socks5(proxy: u16, host: &str, port: u16) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", proxy)).await.unwrap();
    stream.write_all(&[5, 1, 0]).await.unwrap();
    let mut choice = [0u8; 2];
    stream.read_exact(&mut choice).await.unwrap();
    assert_eq!(choice, [5, 0], "no authentication");
    let mut request = vec![5, 1, 0, 3, u8::try_from(host.len()).unwrap()];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).await.unwrap();
    let mut reply = [0u8; 10];
    stream.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[1], 0, "the proxy connected");
    stream
}

#[tokio::test(flavor = "multi_thread")]
async fn each_kind_of_forward_reaches_a_service_behind_the_bastions() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let key = keys.join("id_ed25519");
    let (host, port) = bastion.rsplit_once(':').unwrap();
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').unwrap();
    write(
        dir.path(),
        "tunnels/route.toml",
        &format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
             auth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\n\
             port = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
            user = env::SSH_USER,
            key = key.display(),
        ),
    );
    write(
        dir.path(),
        "servers/target.toml",
        &format!(
            "schema_version = 1\nhost = \"target\"\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\ntunnel = \"route\"\n",
            env::SSH_USER,
            key.display()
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
    let target = ConnectionKey::personal(ConnectionId::new("target"));
    let forwards = core.forwards();

    // Local: 127.0.0.1 here to the target's own loopback.
    let local = core
        .open_forward(
            &target,
            Forward::Local {
                port: 0,
                to_host: "127.0.0.1".into(),
                to_port: 7777,
            },
            Arc::new(NonInteractive),
        )
        .await
        .expect("started");
    let local_port = u16::try_from(listening(forwards, local).await).unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", local_port)).await.unwrap();
    echoes(&mut stream, b"through a local forward\n").await;
    drop(stream);
    // Dynamic: a SOCKS5 proxy here; the target's loopback by its name there.
    let dynamic = core
        .open_forward(
            &target,
            Forward::Dynamic { port: 0 },
            Arc::new(NonInteractive),
        )
        .await
        .expect("started");
    let proxy = u16::try_from(listening(forwards, dynamic).await).unwrap();
    let mut stream = socks5(proxy, "localhost", 7777).await;
    echoes(&mut stream, b"through a dynamic forward\n").await;
    drop(stream);

    // Remote: the target listens on its loopback and sends each connection to an echo server
    // here; reached from the target's side through the SOCKS proxy.
    let echo = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let echo_port = echo.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = echo.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = client.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    let remote = core
        .open_forward(
            &target,
            Forward::Remote {
                port: 0,
                to_host: "127.0.0.1".into(),
                to_port: echo_port,
            },
            Arc::new(NonInteractive),
        )
        .await
        .expect("started");
    let remote_port = u16::try_from(listening(forwards, remote).await).unwrap();
    let mut stream = socks5(proxy, "127.0.0.1", remote_port).await;
    echoes(&mut stream, b"through a remote forward\n").await;
    drop(stream);

    // Stopped: its listener closes, the others go on.
    forwards.stop(local);
    assert_eq!(forwards.state(local), Some(ForwardState::Stopped));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        TcpStream::connect(("127.0.0.1", local_port)).await.is_err(),
        "nothing listens"
    );
    let mut stream = socks5(proxy, "localhost", 7777).await;
    echoes(&mut stream, b"still forwarding\n").await;

    forwards.stop(dynamic);
    forwards.stop(remote);
    assert_eq!(forwards.clear_finished(), 3);
}

/// A Kubernetes forward is kubectl's (SSH-103): asked of a server's connection it is refused
/// before anything is read or listed. It needs no server.
#[tokio::test]
async fn a_kubernetes_forward_is_not_opened_on_a_server() {
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "servers/target.toml",
        "schema_version = 1\nhost = \"127.0.0.1\"\nport = 9\nuser = \"nobody\"\n",
    );
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    let target = ConnectionKey::personal(ConnectionId::new("target"));
    let refused = core
        .open_forward(
            &target,
            Forward::Kubernetes {
                port: 0,
                context: "admin".into(),
                namespace: "apps".into(),
                target: spelaionssh_core::forwards::KubeTarget::Service("web".into()),
                to_port: 80,
            },
            Arc::new(NonInteractive),
        )
        .await;
    assert!(refused.is_err());
    assert!(core.forwards().list().is_empty(), "nothing was listed");
}
