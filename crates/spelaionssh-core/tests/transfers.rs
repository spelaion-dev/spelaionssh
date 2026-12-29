//! The transfer queue (SSH-52, ADR-010, ADR-021) against testing/docker's target, beside a
//! shell on the same connection. Without testing/docker's variables each test says it was
//! skipped, and skipped is not tested.
//!
//! The big file is `SPELAION_TEST_BIG_MB` megabytes (64 by default). Nothing waits on how fast
//! bytes go: a partial file is made first for resuming, and pausing or cancelling acts on a
//! queued transfer. Key echo during an upload is measured, and checked against 20 ms, only with
//! `SPELAION_TEST_TIMING=1`, by hand with a big file (`SPELAION_TEST_BIG_MB=5120`): a shared
//! runner's timing is not trustworthy.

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
    let dir = spelaionssh_testing::folder();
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
    _dir: spelaionssh_testing::Folder,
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
                | CoreEvent::KeyExchanges { .. }
                | CoreEvent::SessionNotices { .. }
                | CoreEvent::GroupChanged { .. }
                | CoreEvent::SecretNotSaved { .. }
                | CoreEvent::HostKeyOffers { .. }
                | CoreEvent::ServerFigures { .. }
                | CoreEvent::SessionLogFailed { .. }
                | CoreEvent::SessionLog { .. } => {}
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
    let dir = spelaionssh_testing::folder();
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

/// Waits until `id` is in a state `done` accepts. It fails when the transfer's state has not
/// changed for `LIMIT`: a stalled transfer is caught, and a slow machine (a tree of 10,000 files
/// while other builds run) is not mistaken for one.
async fn until(
    transfers: &Transfers,
    id: TransferId,
    done: impl Fn(&TransferState) -> bool,
) -> TransferState {
    let mut events = transfers.subscribe();
    let mut last = transfers.state(id);
    let mut changed = tokio::time::Instant::now();
    loop {
        let state = transfers.state(id);
        if let Some(state) = &state
            && done(state)
        {
            return state.clone();
        }
        if state != last {
            last = state;
            changed = tokio::time::Instant::now();
        }
        let left = LIMIT
            .checked_sub(changed.elapsed())
            .unwrap_or_else(|| panic!("no change for {LIMIT:?}; the state: {last:?}"));
        // Woken by the queue's events; and at least every second, to see the time pass.
        let _ = tokio::time::timeout(left.min(Duration::from_secs(1)), events.recv()).await;
    }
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
    let local = spelaionssh_testing::folder();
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

/// Resuming continues from what is there, both ways, byte for byte; a transfer is paused,
/// resumed and cancelled; a cancelled upload leaves nothing. Deterministic: downloading resumes
/// from a partial file made first, and pausing or cancelling acts on a transfer that is queued (the
/// third of three added together, since two run at once), never on a race with the bytes.
/// Key echo in a shell of the same connection during an upload is measured with
/// `SPELAION_TEST_TIMING=1` (a big file, by hand).
#[tokio::test(flavor = "multi_thread")]
async fn a_big_file_is_paused_resumed_and_cancelled() {
    let Some(mut setup) = setup("big").await else {
        return;
    };
    let megabytes = big_megabytes();
    let local = spelaionssh_testing::folder();
    let source = local.path().join("big.bin");
    big_file(&source, megabytes);
    let total = megabytes * 1024 * 1024;
    // A previous app's predictable partial is unrelated to this upload and stays intact.
    let half = local.path().join("half.bin");
    let bytes = std::fs::read(&source).unwrap();
    std::fs::write(&half, b"unrelated file").unwrap();
    let remote = setup.remote("big.bin");
    let partial = RemotePath::from(format!("{}/big.bin.spelaion-part", setup.base).as_str());
    setup
        .files
        .upload(&half, &partial)
        .await
        .expect("the unrelated file");
    let up = setup.add(
        Job::Upload {
            local: source.clone(),
            remote: remote.clone(),
        },
        WhenExists::Resume,
    );
    let state = until(setup.transfers(), up, finished).await;
    assert_eq!(
        state,
        TransferState::Done {
            bytes: total,
            files: 1,
            sync: None
        }
    );
    assert_eq!(setup.files.stat(&remote).await.unwrap().size, Some(total));
    let unchanged = local.path().join("unrelated.txt");
    setup.files.download(&partial, &unchanged).await.unwrap();
    assert_eq!(std::fs::read(unchanged).unwrap(), b"unrelated file");

    // Resume a download: a quarter of it is here already.
    let back = local.path().join("back.bin");
    std::fs::write(&back, &bytes[..bytes.len() / 4]).unwrap();
    let down = setup.add(
        Job::Download {
            remote: remote.clone(),
            local: back.clone(),
        },
        WhenExists::Resume,
    );
    let state = until(setup.transfers(), down, finished).await;
    assert!(
        matches!(state, TransferState::Done { files: 1, .. }),
        "{state:?}"
    );
    assert!(
        same_bytes(&source, &back).await,
        "the same bytes after both ways"
    );

    // Pause, resume and cancel: of three added together the third waits, and is paused there;
    // of three more, the sixth is cancelled while it waits.
    let ids: Vec<TransferId> = (0..3)
        .map(|n| {
            setup.add(
                Job::Upload {
                    local: source.clone(),
                    remote: setup.remote(&format!("copy-{n}.bin")),
                },
                WhenExists::Replace,
            )
        })
        .collect();
    assert!(matches!(
        setup.transfers().state(ids[2]),
        Some(TransferState::Queued { .. })
    ));
    setup.transfers().pause(ids[2]);
    assert!(matches!(
        setup.transfers().state(ids[2]),
        Some(TransferState::Paused { .. })
    ));
    for id in &ids[..2] {
        let state = until(setup.transfers(), *id, finished).await;
        assert!(matches!(state, TransferState::Done { .. }), "{state:?}");
    }
    assert!(
        matches!(
            setup.transfers().state(ids[2]),
            Some(TransferState::Paused { .. })
        ),
        "a paused transfer stays paused"
    );
    setup.transfers().resume(ids[2]);
    let state = until(setup.transfers(), ids[2], finished).await;
    assert!(matches!(state, TransferState::Done { .. }), "{state:?}");

    let more: Vec<TransferId> = (3..6)
        .map(|n| {
            setup.add(
                Job::Upload {
                    local: source.clone(),
                    remote: setup.remote(&format!("copy-{n}.bin")),
                },
                WhenExists::Replace,
            )
        })
        .collect();
    setup.transfers().cancel(more[2]);
    assert_eq!(
        setup.transfers().state(more[2]),
        Some(TransferState::Cancelled)
    );
    // A running one too: cancelled, unless it was quicker.
    setup.transfers().cancel(more[0]);
    let first = until(setup.transfers(), more[0], finished).await;
    let second = until(setup.transfers(), more[1], finished).await;
    assert!(matches!(second, TransferState::Done { .. }), "{second:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let cancelled_name = setup.remote("copy-5.bin");
    assert!(
        setup.files.lstat(&cancelled_name).await.is_err(),
        "never started"
    );
    if first == TransferState::Cancelled {
        assert!(
            setup
                .files
                .lstat(&setup.remote("copy-3.bin"))
                .await
                .is_err()
        );
        let entries = setup.files.list_all(&setup.remote("")).await.unwrap();
        assert!(
            entries
                .iter()
                .all(|entry| !entry.name.starts_with(b".spelaion-upload-"))
        );
    } else {
        assert!(matches!(first, TransferState::Done { .. }), "{first:?}");
    }

    // Key echo while an upload runs, only where timing is trusted.
    if std::env::var("SPELAION_TEST_TIMING").is_ok() {
        let timed = setup.add(
            Job::Upload {
                local: source.clone(),
                remote: setup.remote("timed.bin"),
            },
            WhenExists::Replace,
        );
        let echoes = echo_times(&mut setup, 20).await;
        let state = until(setup.transfers(), timed, finished).await;
        let mut sorted = echoes.clone();
        sorted.sort();
        let median = sorted[sorted.len() / 2];
        eprintln!("key echo during the upload ({state:?}): median {median:?}, all {echoes:?}");
        assert!(median < Duration::from_millis(20), "median {median:?}");
    }

    setup.finish().await;
}

/// Sets when a local file was modified, in seconds since 1970.
fn set_modified(path: &Path, seconds: u64) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

fn finished(state: &TransferState) -> bool {
    matches!(
        state,
        TransferState::Done { .. } | TransferState::Failed { .. } | TransferState::Cancelled
    )
}

/// The text of every file of the folder `name` on the server, by name.
async fn remote_texts(setup: &Setup, name: &str) -> Vec<(String, String)> {
    let scratch = spelaionssh_testing::folder();
    let mut texts = Vec::new();
    for entry in setup.files.list_all(&setup.remote(name)).await.unwrap() {
        let file = String::from_utf8(entry.name).unwrap();
        let copy = scratch.path().join("copy");
        let from = setup.remote(&format!("{name}/{file}"));
        setup.files.download(&from, &copy).await.unwrap();
        texts.push((file, std::fs::read_to_string(&copy).unwrap()));
    }
    texts.sort();
    texts
}

fn local_texts(folder: &Path) -> Vec<(String, String)> {
    let mut texts: Vec<(String, String)> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().into_string().unwrap(),
                std::fs::read_to_string(entry.path()).unwrap(),
            )
        })
        .collect();
    texts.sort();
    texts
}

fn texts(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
        .collect()
}

/// Rename (FILE-4): folders merge, a file that is there stays as it is, and the new one takes
/// the first free name beside it, both ways.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_exists_is_kept_and_the_new_one_renamed() {
    let Some(setup) = setup("rename").await else {
        return;
    };
    let local = spelaionssh_testing::folder();
    let source = local.path().join("folder");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("a.txt"), "first").unwrap();
    let upload = Job::Upload {
        local: source.clone(),
        remote: setup.remote("folder"),
    };
    for text in ["first", "second", "third"] {
        std::fs::write(source.join("a.txt"), text).unwrap();
        let id = setup.add(upload.clone(), WhenExists::Rename);
        let state = until(setup.transfers(), id, finished).await;
        assert!(
            matches!(state, TransferState::Done { files: 1, .. }),
            "{state:?}"
        );
    }
    let all = texts(&[
        ("a (2).txt", "second"),
        ("a (3).txt", "third"),
        ("a.txt", "first"),
    ]);
    assert_eq!(remote_texts(&setup, "folder").await, all);

    let back = local.path().join("back");
    std::fs::create_dir(&back).unwrap();
    std::fs::write(back.join("a.txt"), "mine").unwrap();
    let id = setup.add(
        Job::Download {
            remote: setup.remote("folder/a.txt"),
            local: back.join("a.txt"),
        },
        WhenExists::Rename,
    );
    let state = until(setup.transfers(), id, finished).await;
    assert!(
        matches!(state, TransferState::Done { files: 1, .. }),
        "{state:?}"
    );
    assert_eq!(
        local_texts(&back),
        texts(&[("a (2).txt", "first"), ("a.txt", "mine")])
    );
    setup.finish().await;
}

/// Newer only (FILE-4): what is there is replaced only by a file changed after it, both ways;
/// what is not there is copied.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_newer_file_replaces_the_one_there() {
    let Some(setup) = setup("newer").await else {
        return;
    };
    let base = &setup.base;
    run_on_target(
        &setup.keys,
        &format!(
            "mkdir {base}/f && cd {base}/f && for n in older newer close; do echo -n theirs > $n; \
             touch -d @1000000 $n; done"
        ),
    )
    .await;
    let local = spelaionssh_testing::folder();
    let source = local.path().join("f");
    std::fs::create_dir(&source).unwrap();
    for (name, seconds) in [
        ("older", 999_000),
        ("newer", 1_000_100),
        ("close", 1_000_001),
        ("only", 5),
    ] {
        std::fs::write(source.join(name), "mine").unwrap();
        set_modified(&source.join(name), seconds);
    }
    let id = setup.add(
        Job::Upload {
            local: source.clone(),
            remote: setup.remote("f"),
        },
        WhenExists::NewerOnly,
    );
    let state = until(setup.transfers(), id, finished).await;
    assert!(
        matches!(state, TransferState::Done { files: 2, .. }),
        "{state:?}"
    );
    assert_eq!(
        remote_texts(&setup, "f").await,
        texts(&[
            ("close", "theirs"),
            ("newer", "mine"),
            ("older", "theirs"),
            ("only", "mine"),
        ])
    );

    run_on_target(
        &setup.keys,
        &format!(
            "cd {base}/f && rm only newer && echo -n theirs > new && echo -n theirs > newer && \
             touch -d @1000099 newer"
        ),
    )
    .await;
    let id = setup.add(
        Job::Download {
            remote: setup.remote("f"),
            local: source.clone(),
        },
        WhenExists::NewerOnly,
    );
    let state = until(setup.transfers(), id, finished).await;
    assert!(
        matches!(state, TransferState::Done { files: 2, .. }),
        "{state:?}"
    );
    assert_eq!(
        local_texts(&source),
        texts(&[
            ("close", "mine"),
            ("new", "theirs"),
            ("newer", "mine"),
            ("older", "theirs"),
            ("only", "mine"),
        ])
    );
    setup.finish().await;
}

/// A pause keeps what the person chose: resumed, a transfer told to skip the files that are
/// there still skips them, instead of taking them for its own partial files. The third of three
/// transfers waits its turn, so it is paused before it starts.
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_transfer_still_skips_what_was_there() {
    let Some(setup) = setup("skip").await else {
        return;
    };
    let local = spelaionssh_testing::folder();
    let big = local.path().join("big.bin");
    big_file(&big, 16);
    let source = local.path().join("a.txt");
    std::fs::write(&source, "mine").unwrap();
    run_on_target(
        &setup.keys,
        &format!("cd {} && echo -n their-longer-text > a.txt", setup.base),
    )
    .await;
    let ahead: Vec<TransferId> = (0..2)
        .map(|n| {
            setup.add(
                Job::Upload {
                    local: big.clone(),
                    remote: setup.remote(&format!("big-{n}")),
                },
                WhenExists::Replace,
            )
        })
        .collect();
    let jobs = [
        Job::Upload {
            local: source.clone(),
            remote: setup.remote("a.txt"),
        },
        Job::Download {
            remote: setup.remote("a.txt"),
            local: source.clone(),
        },
    ];
    let skipped: Vec<TransferId> = jobs
        .into_iter()
        .map(|job| setup.add(job, WhenExists::Skip))
        .collect();
    for id in &skipped {
        setup.transfers().pause(*id);
        assert!(matches!(
            setup.transfers().state(*id),
            Some(TransferState::Paused { .. })
        ));
    }
    for id in &skipped {
        setup.transfers().resume(*id);
    }
    for id in ahead.iter().chain(&skipped) {
        let state = until(setup.transfers(), *id, finished).await;
        assert!(matches!(state, TransferState::Done { .. }), "{state:?}");
    }
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "mine");
    let there = setup.files.stat(&setup.remote("a.txt")).await.unwrap();
    assert_eq!(there.size, Some("their-longer-text".len() as u64));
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
