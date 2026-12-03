//! SSH-110: how long a session channel's first output takes, on a connection that is up,
//! straight to testing/docker's target and through both bastions. A measurement, run only with
//! `SPELAION_TEST_TIMING=1` (a shared runner's timing is not trustworthy); it prints each
//! stage and asserts nothing about time.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use spelaion_transport::{
    AuthMethod, ChannelEvent, Connection, HopSpec, KnownHosts, NonInteractive, RouteSpec, connect,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(20);
const ROUNDS: usize = 8;

fn hop(addr: &str, keys: &std::path::Path) -> HopSpec {
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    HopSpec {
        host: host.into(),
        port: port.parse().expect("port"),
        user: env::SSH_USER.into(),
        auth: vec![AuthMethod::Key],
        identity_file: Some(keys.join("id_ed25519")),
        password: None,
        command: None,
        certificate: None,
    }
}

async fn open(hops: Vec<HopSpec>, keys: &std::path::Path, dir: &std::path::Path) -> Connection {
    let route = RouteSpec {
        hops,
        ..Default::default()
    };
    let known = KnownHosts {
        team_files: Vec::new(),
        user_file: Some(keys.join("known_hosts")),
        app_file: dir.join("app_known_hosts"),
    };
    tokio::time::timeout(LIMIT, connect(&route, &known, Arc::new(NonInteractive), |_| {}))
        .await
        .expect("in time")
        .expect("connected")
}

/// Opens a channel, runs `echo x` and returns (open, exec reply, first byte) from the start.
async fn once(connection: &Connection) -> (Duration, Duration, Duration) {
    let started = Instant::now();
    let mut channel = connection.open_session().await.expect("a channel");
    let opened = started.elapsed();
    channel.exec("echo x").await.expect("runs");
    let replied = started.elapsed();
    let first = loop {
        match channel.next().await.expect("output") {
            ChannelEvent::Data(_) => break started.elapsed(),
            ChannelEvent::Stderr(_)
            | ChannelEvent::Eof
            | ChannelEvent::ExitStatus(_)
            | ChannelEvent::ExitSignal { .. } => {}
        }
    };
    while channel.next().await.is_some() {}
    (opened, replied, first)
}

#[tokio::test(flavor = "multi_thread")]
async fn first_output_straight_and_through_two_hops() {
    if std::env::var("SPELAION_TEST_TIMING").is_err() {
        eprintln!("SPELAION_TEST_TIMING not set: the measurement is skipped");
        return;
    }
    let (Some(target), Some(bastion), Some(keys)) = (
        env::address(env::SSH_TARGET),
        env::address(env::SSH_BASTION),
        env::keys(),
    ) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let routes: [(&str, Vec<HopSpec>); 2] = [
        ("straight", vec![hop(&target, &keys)]),
        (
            "two hops",
            vec![
                hop(&bastion, &keys),
                hop(env::inside::BASTION2, &keys),
                hop(env::inside::TARGET, &keys),
            ],
        ),
    ];
    for (label, hops) in routes {
        let connection = open(hops, &keys, dir.path()).await;
        let mut firsts = Vec::new();
        for round in 0..ROUNDS {
            let (opened, replied, first) = once(&connection).await;
            eprintln!(
                "{label:>9} #{round}: open {:>6.1} ms, exec {:>6.1} ms, first byte {:>6.1} ms",
                ms(opened),
                ms(replied),
                ms(first)
            );
            firsts.push(first);
        }
        firsts.sort();
        eprintln!("{label:>9}: median first byte {:.1} ms", ms(firsts[ROUNDS / 2]));
        connection.close().await;
    }
    let _: PathBuf = dir.path().to_path_buf();
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
