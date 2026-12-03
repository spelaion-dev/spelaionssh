//! The transfer queue (SSH-52, ADR-010, ADR-021) against testing/docker's target, beside a
//! shell on the same connection. Without testing/docker's variables each test says it was
//! skipped, and skipped is not tested.
//!
//! The big file is `SPELAION_TEST_BIG_MB` megabytes (64 by default; the item's 5 GB is
//! `SPELAION_TEST_BIG_MB=5120`, run by hand: CI's runners have neither the disk nor the time).
//! Key echo during an upload is measured always and checked against 20 ms only with
//! `SPELAION_TEST_TIMING=1`: a shared runner's timing is not trustworthy.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use spelaion_transport::{AuthMethod, HopSpec, RouteSpec, connect};
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::files::{Files, RemotePath};
use spelaionssh_core::transfers::{Job, TransferId, TransferState, Transfers, WhenExists};
use spelaionssh_core::{
    Config, Core, CoreEvent, InputOrigin, KnownHosts, NonInteractive, OutputBatch, SessionId,
    SessionState, Subscription, TerminalSize, ViewGone, ViewSink,
};
use spelaionssh_testing as env;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(60);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Runs `command` on the target, reached directly, and waits for it to end.
async fn run_on_target(keys: &Path, command: &str) {
    let target = env::address(env::SSH_TARGET).expect("the target");
    let (host, port) = target.rsplit_once(':').unwrap();
    let route = RouteSpec {
        hops: vec![HopSpec {
            host: host.into(),
            port: port.parse().unwrap(),
            user: env::SSH_USER.into(),
            auth: vec![AuthMethod::Key],
            identity_file: Some(keys.join("id_ed25519")),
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
    let connection = connect(&route, &known, Arc::new(NonInteractive), |_| {})
        .await
        .expect("the target");
    let mut channel = connection.open_session().await.expect("a channel");
    channel.exec(command).await.expect("the command");
    while tokio::time::timeout(LIMIT, channel.next())
        .await
        .expect("the command ends")
        .is_some()
    {}
    connection.close().await;
}

/// A view that hands its output to the test.
struct Sink(mpsc::UnboundedSender<OutputBatch>);

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        self.0.send(batch).map_err(|_| ViewGone)
    }
    fn screen(&self, _drawing: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
    fn state(&self, _state: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
}

/// The target reached directly, a shell on it with a view, and its files on the same
/// connection.
struct Setup {
    core: Core,
    key: ConnectionKey,
    shell: SessionId,
    output: mpsc::UnboundedReceiver<OutputBatch>,
    view: spelaionssh_core::ViewId,
    files: Arc<Files>,
    keys: PathBuf,
    base: String,
    _dir: tempfile::TempDir,
}

async fn settled(events: &mut Subscription<CoreEvent>, session: SessionId) -> SessionState {
    tokio::time::timeout(LIMIT, async {
        loop {
            match events.recv().await.expect("the core is there") {
                CoreEvent::SessionOpened {
                    session: id, state, ..
                }
                | CoreEvent::SessionChanged { session: id, state }
                    if id == session
                        && matches!(
                            state,
                            SessionState::Connected | SessionState::Failed { .. }
                        ) =>
                {
                    return state;
                }
                CoreEvent::SessionOpened { .. }
                | CoreEvent::SessionChanged { .. }
                | CoreEvent::SessionOnConnection { .. }
                | CoreEvent::SessionRemoved { .. }
                | CoreEvent::LegacyAlgorithms { .. }
                | CoreEvent::GroupChanged { .. }
                | CoreEvent::SecretNotSaved { .. } => {}
            }
        }
    })
    .await
    .expect("connected or failed in time")
}

async fn setup(name: &str) -> Option<Setup> {
    let target = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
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
    let key = ConnectionKey::personal(ConnectionId::new("target"));
    let mut events = core.subscribe();
    let shell = core
        .open(&key, SIZE, Arc::new(NonInteractive))
        .await
        .expect("resolves");
    assert_eq!(settled(&mut events, shell).await, SessionState::Connected);
    let (sender, output) = mpsc::unbounded_channel();
    let view = core
        .attach(shell, Arc::new(Sink(sender)))
        .expect("attached");
    let files = Arc::new(
        core.open_files(&key, Arc::new(NonInteractive))
            .await
            .unwrap_or_else(|error| panic!("{error}")),
    );
    assert_eq!(files.connection_number(), 1, "on the shell's connection");
    let base = format!("/tmp/spelaion-transfers-{name}-{}", std::process::id());
    run_on_target(&keys, &format!("rm -rf {base} && mkdir -p {base}")).await;
    Some(Setup {
        core,
        key,
        shell,
        output,
        view,
        files,
        keys,
        base,
        _dir: dir,
    })
}

impl Setup {
    fn transfers(&self) -> &Transfers {
        self.core.transfers()
    }

    fn remote(&self, name: &str) -> RemotePath {
        RemotePath::from(format!("{}/{name}", self.base).as_str())
    }

    fn add(&self, job: Job, exists: WhenExists) -> TransferId {
        self.transfers()
            .add(self.key.clone(), self.files.clone(), job, exists)
    }

    async fn finish(self) {
        run_on_target(&self.keys, &format!("rm -rf {}", self.base)).await;
        self.core.close(self.shell);
    }
}

/// Waits until `id` is in a state `done` accepts.
async fn until(
    transfers: &Transfers,
    id: TransferId,
    done: impl Fn(&TransferState) -> bool,
) -> TransferState {
    let mut events = transfers.subscribe();
    tokio::time::timeout(LIMIT * 5, async {
        loop {
            if let Some(state) = transfers.state(id)
                && done(&state)
            {
                return state;
            }
            events.recv().await.expect("the queue is there");
        }
    })
    .await
    .expect("in time")
}

/// A file of `megabytes`, made of a pattern that is not all zeros.
fn big_file(path: &Path, megabytes: u64) {
    use std::io::Write;
    let mut file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let block: Vec<u8> = (0..1024 * 1024u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    for index in 0..megabytes {
        let mut chunk = block.clone();
        chunk[..8].copy_from_slice(&index.to_be_bytes());
        file.write_all(&chunk).unwrap();
    }
    file.flush().unwrap();
}

/// Whether two local files have the same bytes, read in chunks.
async fn same_bytes(one: &Path, other: &Path) -> bool {
    let mut a = tokio::fs::File::open(one).await.unwrap();
    let mut b = tokio::fs::File::open(other).await.unwrap();
    let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let read = a.read(&mut x).await.unwrap();
        let mut filled = 0;
        while filled < read {
            let more = b.read(&mut y[filled..read]).await.unwrap();
            if more == 0 {
                return false;
            }
            filled += more;
        }
        if x[..read] != y[..read] {
            return false;
        }
        if read == 0 {
            return b.read(&mut y).await.unwrap() == 0;
        }
    }
}

fn big_megabytes() -> u64 {
    std::env::var("SPELAION_TEST_BIG_MB")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(64)
}

/// A tree of 10,000 files goes up and comes back, byte for byte; at most two transfers run at
/// once on the connection.
#[tokio::test(flavor = "multi_thread")]
async fn a_tree_of_ten_thousand_files_goes_up_and_comes_back() {
    let Some(setup) = setup("tree").await else {
        return;
    };
    let local = tempfile::tempdir().unwrap();
    let tree = local.path().join("tree");
    for folder in 0..10 {
        let dir = tree.join(format!("folder-{folder}")).join("inner");
        std::fs::create_dir_all(&dir).unwrap();
        for file in 0..1000 {
            std::fs::write(dir.join(format!("file-{file}")), format!("{folder}/{file}")).unwrap();
        }
    }
    let up = setup.add(
        Job::Upload {
            local: tree.clone(),
            remote: setup.remote("tree"),
        },
        WhenExists::Replace,
    );
    let state = until(setup.transfers(), up, |state| {
        matches!(
            state,
            TransferState::Done { .. } | TransferState::Failed { .. }
        )
    })
    .await;
    assert!(
        matches!(state, TransferState::Done { files: 10_000, .. }),
        "{state:?}"
    );

    let back = local.path().join("back");
    let down = setup.add(
        Job::Download {
            remote: setup.remote("tree"),
            local: back.clone(),
        },
        WhenExists::Replace,
    );
    let state = until(setup.transfers(), down, |state| {
        matches!(
            state,
            TransferState::Done { .. } | TransferState::Failed { .. }
        )
    })
    .await;
    assert!(
        matches!(state, TransferState::Done { files: 10_000, .. }),
        "{state:?}"
    );
    for folder in 0..10 {
        for file in 0..1000 {
            let path = back.join(format!("folder-{folder}/inner/file-{file}"));
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                format!("{folder}/{file}")
            );
        }
    }

    // Three at once: never more than two running on the connection.
    let small = local.path().join("small.bin");
    big_file(&small, 8);
    let mut events = setup.transfers().subscribe();
    let ids: Vec<TransferId> = (0..3)
        .map(|n| {
            setup.add(
                Job::Upload {
                    local: small.clone(),
                    remote: setup.remote(&format!("small-{n}.bin")),
                },
                WhenExists::Replace,
            )
        })
        .collect();
    let mut most = 0;
    while ids.iter().any(|id| {
        !matches!(
            setup.transfers().state(*id),
            Some(TransferState::Done { .. } | TransferState::Failed { .. })
        )
    }) {
        let running = setup
            .transfers()
            .list()
            .iter()
            .filter(|summary| matches!(summary.state, TransferState::Running { .. }))
            .count();
        most = most.max(running);
        tokio::time::timeout(LIMIT, events.recv())
            .await
            .expect("in time");
    }
    assert!(most <= 2, "{most} ran at once");
    for id in ids {
        assert!(matches!(
            setup.transfers().state(id),
            Some(TransferState::Done { .. })
        ));
    }
    setup.finish().await;
}

/// A big file goes up and comes back, each paused and resumed on the way, byte for byte; a
/// cancelled upload leaves nothing; typing in the shell of the same connection while it uploads
/// echoes quickly.
#[tokio::test(flavor = "multi_thread")]
async fn a_big_file_is_paused_resumed_and_cancelled() {
    let Some(mut setup) = setup("big").await else {
        return;
    };
    let megabytes = big_megabytes();
    let local = tempfile::tempdir().unwrap();
    let source = local.path().join("big.bin");
    big_file(&source, megabytes);
    let total = megabytes * 1024 * 1024;
    let remote = setup.remote("big.bin");

    // Upload, paused a quarter of the way, then resumed.
    let up = setup.add(
        Job::Upload {
            local: source.clone(),
            remote: remote.clone(),
        },
        WhenExists::Replace,
    );
    until(
        setup.transfers(),
        up,
        |state| matches!(state, TransferState::Running { done, .. } if *done > total / 4),
    )
    .await;
    setup.transfers().pause(up);
    let paused = until(setup.transfers(), up, |state| {
        !matches!(state, TransferState::Running { .. })
    })
    .await;
    let TransferState::Paused { done, .. } = paused else {
        panic!("{paused:?}");
    };
    assert!(done < total, "paused before the end");
    assert!(
        setup.files.lstat(&remote).await.is_err(),
        "nothing under the final name yet"
    );
    let partial = RemotePath::from(format!("{}/big.bin.spelaion-part", setup.base).as_str());
    assert!(
        setup.files.lstat(&partial).await.is_ok(),
        "the partial file is kept"
    );

    // While it uploads, keys typed in the shell echo.
    setup.transfers().resume(up);
    until(setup.transfers(), up, |state| {
        matches!(state, TransferState::Running { .. })
    })
    .await;
    let echoes = echo_times(&mut setup, 20).await;
    let state = until(setup.transfers(), up, |state| {
        matches!(
            state,
            TransferState::Done { .. } | TransferState::Failed { .. }
        )
    })
    .await;
    assert_eq!(
        state,
        TransferState::Done {
            bytes: total,
            files: 1
        }
    );
    assert_eq!(setup.files.stat(&remote).await.unwrap().size, Some(total));
    assert!(
        setup.files.lstat(&partial).await.is_err(),
        "renamed over its name"
    );

    let mut sorted = echoes.clone();
    sorted.sort();
    let median = sorted[sorted.len() / 2];
    let worst = sorted[sorted.len() - 1];
    eprintln!("key echo during the upload: median {median:?}, worst {worst:?}, all {echoes:?}");
    if std::env::var("SPELAION_TEST_TIMING").is_ok() {
        assert!(median < Duration::from_millis(20), "median {median:?}");
    }

    // Download, paused and resumed, compared byte for byte with the original.
    let back = local.path().join("back.bin");
    let down = setup.add(
        Job::Download {
            remote: remote.clone(),
            local: back.clone(),
        },
        WhenExists::Replace,
    );
    until(
        setup.transfers(),
        down,
        |state| matches!(state, TransferState::Running { done, .. } if *done > total / 4),
    )
    .await;
    setup.transfers().pause(down);
    until(setup.transfers(), down, |state| {
        matches!(state, TransferState::Paused { .. })
    })
    .await;
    setup.transfers().resume(down);
    let state = until(setup.transfers(), down, |state| {
        matches!(
            state,
            TransferState::Done { .. } | TransferState::Failed { .. }
        )
    })
    .await;
    assert!(
        matches!(state, TransferState::Done { files: 1, .. }),
        "{state:?}"
    );
    assert!(
        same_bytes(&source, &back).await,
        "the same bytes after both ways"
    );

    // Cancelled halfway: nothing left on the server, under either name.
    let other = setup.remote("cancelled.bin");
    let cancelled = setup.add(
        Job::Upload {
            local: source.clone(),
            remote: other.clone(),
        },
        WhenExists::Replace,
    );
    until(
        setup.transfers(),
        cancelled,
        |state| matches!(state, TransferState::Running { done, .. } if *done > 0),
    )
    .await;
    setup.transfers().cancel(cancelled);
    until(setup.transfers(), cancelled, |state| {
        matches!(state, TransferState::Cancelled)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(setup.files.lstat(&other).await.is_err());
    let other_partial =
        RemotePath::from(format!("{}/cancelled.bin.spelaion-part", setup.base).as_str());
    assert!(
        setup.files.lstat(&other_partial).await.is_err(),
        "the partial file is removed"
    );

    setup.finish().await;
}

/// Types `count` letters into the shell, one at a time, and returns how long each took to come
/// back as output.
async fn echo_times(setup: &mut Setup, count: usize) -> Vec<Duration> {
    // Let the prompt arrive first.
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(batch) = setup.output.try_recv() {
        setup.core.acknowledge(setup.view, batch.end());
    }
    let mut times = Vec::new();
    for index in 0..count {
        let letter = b'a' + (index % 26) as u8;
        let started = Instant::now();
        setup
            .core
            .write(setup.shell, vec![letter], InputOrigin::CommandBar);
        loop {
            let batch = tokio::time::timeout(Duration::from_secs(5), setup.output.recv())
                .await
                .expect("the echo in time")
                .expect("the view");
            setup.core.acknowledge(setup.view, batch.end());
            if batch.bytes.contains(&letter) {
                break;
            }
        }
        times.push(started.elapsed());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Clear the line typed.
    setup
        .core
        .write(setup.shell, vec![0x15], InputOrigin::CommandBar);
    times
}
