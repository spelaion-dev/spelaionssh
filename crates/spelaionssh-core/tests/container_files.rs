//! A container's files (SSH-97, CONT-5, ADR-015, ADR-022) against testing/docker's
//! `dockerhost`, reached through both bastions: bastion1 → bastion2 → dockerhost, every command
//! on an exec channel of that one connection, run in the container by the host's `docker`. Its
//! containers: `files` (every applet of busybox), `lean` (a shell, `stat`, `cat` and
//! `readlink` only), `app` (a shell and no `stat`), `bare` (no shell) and `idle` (not
//! running). Without the variables the tests say they were skipped.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use spelaionssh_config::ConnectionId;
use spelaionssh_core::containers::{ContainerEngine, ContainerSession, ContainerTarget};
use spelaionssh_core::files::{EntryKind, FileAction, Files, FilesError, RemotePath};
use spelaionssh_core::transfers::{Job, TransferState, Transfers, WhenExists};
use spelaionssh_core::{
    Config, ConnectionKey, Core, InputOrigin, KnownHosts, NonInteractive, OutputBatch, SessionId,
    SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(60);

/// A core whose personal folder has the Docker host behind both bastions.
fn fixture() -> Option<(Core, tempfile::TempDir)> {
    let bastion = env::address(env::SSH_BASTION)?;
    let _docker = env::address(env::SSH_DOCKER)?;
    let keys = env::keys()?;
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path();
    let key = keys.join("id_ed25519");
    let (host, port) = bastion.rsplit_once(':').expect("host:port");
    let (inner, inner_port) = env::inside::BASTION2.rsplit_once(':').expect("host:port");
    let write = |relative: &str, text: String| {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "tunnels/route.toml",
        format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
             auth = [\"key\"]\nidentity_file = '{key}'\n\n[[hops]]\nhost = \"{inner}\"\n\
             port = {inner_port}\nuser = \"{user}\"\nauth = [\"key\"]\nidentity_file = '{key}'\n",
            user = env::SSH_USER,
            key = key.display(),
        ),
    );
    write(
        "servers/dockerhost.toml",
        format!(
            "schema_version = 1\nhost = \"dockerhost\"\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\ntunnel = \"route\"\n\n[session]\nstart_directory = \"/tmp\"\n",
            env::SSH_USER,
            key.display()
        ),
    );
    let hostkey = |server: &str| {
        let text = std::fs::read_to_string(
            keys.join("hostkeys")
                .join(server)
                .join("ssh_host_ed25519_key.pub"),
        )
        .unwrap_or_else(|e| panic!("{server}'s host key: {e}"));
        let mut fields = text.split_whitespace();
        format!(
            "{} {}",
            fields.next().expect("type"),
            fields.next().expect("key")
        )
    };
    let known_hosts = root.join("known_hosts");
    std::fs::write(
        &known_hosts,
        format!(
            "[{host}]:{port} {}\nbastion2 {}\ndockerhost {}\n",
            hostkey("bastion1"),
            hostkey("bastion2"),
            hostkey("dockerhost")
        ),
    )
    .unwrap();
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known_hosts,
        },
    );
    Some((core, dir))
}

fn host() -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new("dockerhost"))
}

async fn open(core: &Core, container: &str) -> Result<Files, FilesError> {
    core.open_container_files(
        &host(),
        ContainerEngine::Docker,
        container,
        Arc::new(NonInteractive),
    )
    .await
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Bytes that are not text, different for each `seed`.
fn bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

/// A view of a container's shell that keeps what it got, acknowledging it.
#[derive(Default)]
struct Seen {
    bytes: Mutex<Vec<u8>>,
    core: Mutex<Option<(Core, ViewId)>>,
}

struct Sink(Arc<Seen>);

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        self.0.bytes.lock().unwrap().extend(batch.bytes);
        if let Some((core, view)) = self.0.core.lock().unwrap().as_ref() {
            core.acknowledge(*view, end);
        }
        Ok(())
    }
    fn screen(&self, drawing: Vec<u8>) -> Result<(), ViewGone> {
        self.0.bytes.lock().unwrap().extend(drawing);
        Ok(())
    }
    fn state(&self, _state: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
}

/// What the container itself says a file's SHA-256 is, from a shell in it: an independent
/// look at what arrived there.
async fn checksum_in_container(core: &Core, container: &str, path: &str) -> String {
    let shell: SessionId = core
        .open_container(
            &host(),
            ContainerTarget {
                engine: ContainerEngine::Docker,
                name: container.into(),
                session: ContainerSession::Shell,
            },
            TerminalSize {
                cols: 200,
                rows: 24,
            },
            Arc::new(NonInteractive),
        )
        .expect("opens");
    let seen = Arc::new(Seen::default());
    let view = core
        .attach(shell, Arc::new(Sink(seen.clone())))
        .expect("attached");
    *seen.core.lock().unwrap() = Some((core.clone(), view));
    let text = || String::from_utf8_lossy(&seen.bytes.lock().unwrap()).into_owned();
    // `docker exec -it` drops what is typed before its input is attached: Enter until the
    // shell answers, then the question.
    let answered = tokio::time::timeout(LIMIT, async {
        loop {
            core.write(
                shell,
                b"echo rea$((1))dy\n".to_vec(),
                InputOrigin::View(view),
            );
            tokio::time::sleep(Duration::from_millis(300)).await;
            if text().contains("rea1dy") {
                break;
            }
        }
        core.write(
            shell,
            format!("echo sum-$(sha256sum {path} | cut -c1-64)-end\n").into_bytes(),
            InputOrigin::View(view),
        );
        loop {
            // The answer, not the echo of the line typed: 64 hex digits between the marks.
            let now = text();
            let found = now.match_indices("sum-").find_map(|(at, _)| {
                let digits = now.get(at + 4..at + 68)?;
                (digits.bytes().all(|b| b.is_ascii_hexdigit())
                    && now.get(at + 68..at + 72) == Some("-end"))
                .then(|| digits.to_owned())
            });
            if let Some(digits) = found {
                return digits;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the container's sha256sum; output {:?}", text()));
    core.close(shell);
    core.end_container_shells(LIMIT).await;
    answered
}

async fn until_finished(
    transfers: &Transfers,
    id: spelaionssh_core::transfers::TransferId,
) -> TransferState {
    let waited = tokio::time::timeout(LIMIT, async {
        loop {
            match transfers.state(id) {
                Some(
                    state @ (TransferState::Done { .. }
                    | TransferState::Failed { .. }
                    | TransferState::Cancelled),
                ) => return state,
                _ => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    })
    .await;
    waited.unwrap_or_else(|_| panic!("transfer {id:?} did not finish: {:?}", transfers.state(id)))
}

fn names(entries: &[spelaionssh_core::files::Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| String::from_utf8_lossy(&entry.name).into_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_container_s_files_through_two_hops_are_listed_and_copied_both_ways_checksums_equal() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    let files = Arc::new(
        open(&core, "files")
            .await
            .expect("the container's files open"),
    );
    assert_eq!(files.container(), Some("files"));
    assert!(files.unavailable().is_empty(), "{:?}", files.unavailable());
    assert!(files.without_sftp_subsystem());
    assert_eq!(
        files
            .real_path(&RemotePath::from("."))
            .await
            .unwrap()
            .display(),
        "/",
        "the container's working folder"
    );
    // The host's start directory is the host's: the container's files start in its own `.`.
    let start = files.start_folder().await;
    assert_eq!(start.path.display(), "/");
    assert!(
        start.not_opened.is_none(),
        "nothing to say about the host's directory"
    );

    // Listed: the image's own file, with its size and kind.
    let data = files.list_all(&RemotePath::from("/data")).await.unwrap();
    let hello = data
        .iter()
        .find(|entry| entry.name == b"hello.txt")
        .unwrap_or_else(|| panic!("hello.txt in {:?}", names(&data)));
    assert_eq!(hello.metadata.kind, EntryKind::File);
    assert_eq!(hello.metadata.size, Some(9));
    let root = files.list_all(&RemotePath::from("/")).await.unwrap();
    for folder in ["bin", "data", "tmp"] {
        let entry = root
            .iter()
            .find(|entry| entry.name == folder.as_bytes())
            .unwrap_or_else(|| panic!("{folder} in {:?}", names(&root)));
        assert_eq!(entry.metadata.kind, EntryKind::Folder);
    }

    // Uploaded and downloaded directly: the container's own checksum, and the copy's.
    let local = tempfile::tempdir().unwrap();
    let blob = bytes(97, 3 * 1024 * 1024 + 17);
    let sent = local.path().join("blob.bin");
    std::fs::write(&sent, &blob).unwrap();
    let remote = RemotePath::from("/tmp/blob.bin");
    assert_eq!(
        files.upload(&sent, &remote).await.unwrap(),
        blob.len() as u64
    );
    assert_eq!(
        files.stat(&remote).await.unwrap().size,
        Some(blob.len() as u64)
    );
    assert!(
        files
            .lstat(&RemotePath::from("/tmp/blob.bin.spelaion-part"))
            .await
            .is_err(),
        "no partial file left"
    );
    assert_eq!(
        checksum_in_container(&core, "files", "/tmp/blob.bin").await,
        sha256(&blob),
        "the container's sha256sum of what was uploaded"
    );
    let back = local.path().join("back.bin");
    assert_eq!(
        files.download(&remote, &back).await.unwrap(),
        blob.len() as u64
    );
    assert_eq!(sha256(&std::fs::read(&back).unwrap()), sha256(&blob));

    // Through the queue: a folder up and back, every file's checksum compared.
    let tree = local.path().join("tree");
    std::fs::create_dir_all(tree.join("inner")).unwrap();
    let parts = [
        ("one.bin", bytes(1, 200_000)),
        ("two.txt", b"two\n".to_vec()),
        ("inner/three.bin", bytes(3, 1_000_001)),
        ("inner/empty", Vec::new()),
    ];
    for (name, content) in &parts {
        std::fs::write(tree.join(name), content).unwrap();
    }
    let transfers = core.transfers();
    let up = transfers.add(
        host(),
        files.clone(),
        Job::Upload {
            local: tree.clone(),
            remote: RemotePath::from("/tmp/tree"),
        },
        WhenExists::Replace,
    );
    match until_finished(transfers, up).await {
        TransferState::Done { files: count, .. } => assert_eq!(count, parts.len() as u64),
        other => panic!("the upload: {other:?}"),
    }
    let down_to = local.path().join("down");
    let down = transfers.add(
        host(),
        files.clone(),
        Job::Download {
            remote: RemotePath::from("/tmp/tree"),
            local: down_to.clone(),
        },
        WhenExists::Replace,
    );
    match until_finished(transfers, down).await {
        TransferState::Done { files: count, .. } => assert_eq!(count, parts.len() as u64),
        other => panic!("the download: {other:?}"),
    }
    for (name, content) in &parts {
        let got = std::fs::read(down_to.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(sha256(&got), sha256(content), "{name}");
    }
    assert_eq!(
        checksum_in_container(&core, "files", "/tmp/tree/inner/three.bin").await,
        sha256(&parts[2].1)
    );

    // Synchronised (FILE-11): its times kept, so that compared again it is the same.
    std::fs::write(tree.join("two.txt"), b"changed here\n").unwrap();
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000);
    for (name, _) in &parts {
        let file = std::fs::File::options()
            .write(true)
            .open(tree.join(name))
            .unwrap();
        file.set_modified(old).unwrap();
    }
    std::fs::remove_file(tree.join("inner/empty")).unwrap();
    let compare = || {
        spelaionssh_core::compare::compare(
            files.clone(),
            tree.clone(),
            RemotePath::from("/tmp/tree"),
            Arc::new(std::sync::atomic::AtomicU64::new(0)),
        )
    };
    let mut review =
        spelaionssh_core::sync::Review::new(Arc::new(compare().await.expect("compared")));
    review.choose(spelaionssh_core::sync::Direction::ToServer, true);
    let sync = core
        .start_sync(&host(), files.clone(), &review, review.revision(), true)
        .expect("started");
    match until_finished(transfers, sync).await {
        TransferState::Done { files: count, .. } => assert_eq!(count, 3),
        other => panic!("{other:?}: {:?}", transfers.sync_problems(sync)),
    }
    let groups = compare().await.expect("compared").groups();
    assert_eq!((groups.same, groups.only_there), (3, 0), "{groups:?}");

    // Changed: a folder made, renamed (never over one that exists), its mode set, deleted.
    let made = RemotePath::from("/tmp/made");
    files.make_folder(&made).await.unwrap();
    assert!(
        files
            .rename(&made, &RemotePath::from("/tmp/tree"), false)
            .await
            .is_err(),
        "a rename onto an existing folder is refused"
    );
    let renamed = RemotePath::from("/tmp/made-renamed");
    files.rename(&made, &renamed, false).await.unwrap();
    files.set_permissions(&renamed, 0o750).await.unwrap();
    assert_eq!(files.stat(&renamed).await.unwrap().permissions, Some(0o750));
    files
        .remove_tree(&RemotePath::from("/tmp/tree"))
        .await
        .unwrap();
    files.remove_folder(&renamed).await.unwrap();
    files.remove_file(&remote).await.unwrap();
    let left = names(&files.list_all(&RemotePath::from("/tmp")).await.unwrap());
    for gone in ["tree", "made-renamed", "blob.bin"] {
        assert!(!left.iter().any(|name| name == gone), "{gone} in {left:?}");
    }
    // A folder that is not there is said so.
    assert!(matches!(
        files.list_all(&RemotePath::from("/no-such-folder")).await,
        Err(FilesError::NoSuchFile { .. })
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_name_made_to_run_a_command_runs_nothing_in_the_container_or_on_its_host() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    let files = open(&core, "files").await.expect("opens");
    let hostile = "a'b; touch pwned-$(id -u) #`id` \"$HOME\" -x";
    let folder = RemotePath::from("/tmp/hostile");
    let _ = files.remove_tree(&folder).await;
    files.make_folder(&folder).await.unwrap();
    let local = tempfile::tempdir().unwrap();
    let sent = local.path().join("x");
    std::fs::write(&sent, b"hostile\n").unwrap();

    // Through every operation that takes a name.
    let named = folder.join(hostile.as_bytes());
    files.upload(&sent, &named).await.unwrap();
    let listed = names(&files.list_all(&folder).await.unwrap());
    assert_eq!(listed, vec![hostile.to_owned()]);
    assert_eq!(files.lstat(&named).await.unwrap().size, Some(8));
    let back = local.path().join("back");
    files.download(&named, &back).await.unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), b"hostile\n");
    files.set_permissions(&named, 0o600).await.unwrap();
    let other = folder.join(format!("{hostile}-2").as_bytes());
    files.rename(&named, &other, false).await.unwrap();
    let hostile_folder = folder.join(format!("-{hostile}").as_bytes());
    files.make_folder(&hostile_folder).await.unwrap();
    files
        .make_symlink(&folder.join(b"link"), &other)
        .await
        .unwrap();
    assert_eq!(files.read_link(&folder.join(b"link")).await.unwrap(), other);
    files.remove_file(&other).await.unwrap();
    files.remove_tree(&hostile_folder).await.unwrap();
    files.remove_tree(&folder).await.unwrap();

    // Nothing ran: no `pwned-…` where the container's commands run, nor on the host.
    for place in ["/", "/tmp"] {
        let there = names(&files.list_all(&RemotePath::from(place)).await.unwrap());
        assert!(
            !there.iter().any(|name| name.starts_with("pwned")),
            "in the container's {place}: {there:?}"
        );
    }
    let host_files = core
        .open_files(&host(), Arc::new(NonInteractive))
        .await
        .expect("the host's own files");
    let home = names(&host_files.list_all(&RemotePath::from(".")).await.unwrap());
    assert!(
        !home.iter().any(|name| name.starts_with("pwned")),
        "in the host's home: {home:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_container_cannot_do_is_refused_saying_why_before_anything_is_sent() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    // No shell: nothing of its files can be reached.
    match open(&core, "bare").await {
        Err(error @ FilesError::NoShellInContainer { .. }) => {
            assert_eq!(
                error,
                FilesError::NoShellInContainer {
                    container: "bare".into()
                }
            );
        }
        Err(other) => panic!("bare: {other}"),
        Ok(_) => panic!("bare opened"),
    }
    // A shell but no `stat`: no listing, so nothing.
    match open(&core, "app").await {
        Err(FilesError::ContainerLacks { container, program }) => {
            assert_eq!((container.as_str(), program), ("app", "stat"));
        }
        Err(other) => panic!("app: {other}"),
        Ok(_) => panic!("app opened"),
    }
    // Not running: the engine's own words.
    match open(&core, "idle").await {
        Err(FilesError::Failed { path, message }) => {
            assert_eq!(path, "idle");
            assert!(message.contains("not running"), "{message}");
        }
        Err(other) => panic!("idle: {other}"),
        Ok(_) => panic!("idle opened"),
    }
    // A name no container can have is refused before the host is asked anything.
    for name in ["a;id", "-u root", "a b", "a$(id)", ""] {
        match open(&core, name).await {
            Err(FilesError::Failed { message, .. }) => {
                assert!(message.contains("is not a container's name"), "{message}");
            }
            Err(other) => panic!("{name:?}: {other}"),
            Ok(_) => panic!("{name:?} opened"),
        }
    }

    // Browsed and downloaded from; what needs a program its image lacks is refused, naming it.
    let lean = open(&core, "lean").await.expect("lean opens");
    assert_eq!(
        lean.unavailable(),
        vec![
            (FileAction::Upload, "mv"),
            (FileAction::MakeFolder, "mkdir"),
            (FileAction::Rename, "mv"),
            (FileAction::Delete, "rm"),
            (FileAction::Permissions, "chmod"),
        ]
    );
    let local = tempfile::tempdir().unwrap();
    let got = local.path().join("hello.txt");
    lean.download(&RemotePath::from("/data/hello.txt"), &got)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&got).unwrap(), b"spelaion\n");
    let lacks = |program: &'static str| FilesError::ContainerLacks {
        container: "lean".into(),
        program,
    };
    assert_eq!(
        lean.make_folder(&RemotePath::from("/tmp/x")).await,
        Err(lacks("mkdir"))
    );
    assert_eq!(
        lean.upload(&got, &RemotePath::from("/tmp/x")).await,
        Err(lacks("mv"))
    );
    assert_eq!(
        lean.set_permissions(&RemotePath::from("/data/hello.txt"), 0o600)
            .await,
        Err(lacks("chmod"))
    );
    assert_eq!(
        lean.remove_file(&RemotePath::from("/data/hello.txt")).await,
        Err(lacks("rm"))
    );
    assert!(
        lean.lstat(&RemotePath::from("/tmp/x.spelaion-part"))
            .await
            .is_err(),
        "nothing was written"
    );
}

/// SSH-228: an upload whose command in the container ends before it has read the file (here
/// it cannot create it) fails, saying why, instead of waiting forever for the channel to take
/// the rest. 8 MiB is far more than one window of the channel. Nothing is retried, and no
/// partial file is left.
#[tokio::test(flavor = "multi_thread")]
async fn an_upload_whose_command_ends_early_fails_saying_why_and_does_not_wait() {
    let Some((core, _dir)) = fixture() else {
        return;
    };
    let files = Arc::new(
        open(&core, "files")
            .await
            .expect("the container's files open"),
    );
    let local = tempfile::tempdir().unwrap();
    let big = local.path().join("big.bin");
    std::fs::write(&big, bytes(228, 8 * 1024 * 1024)).unwrap();
    let nowhere = RemotePath::from("/no-such-folder-228/big.bin");
    let said = |text: &str| {
        text.contains("nonexistent directory")
            || text.contains("No such file")
            || text.contains("no-such-folder-228")
    };

    // Directly: an error, in time.
    let direct = tokio::time::timeout(Duration::from_secs(30), files.upload(&big, &nowhere))
        .await
        .expect("the upload ended instead of waiting");
    match direct {
        Err(error) => assert!(said(&format!("{error} {error:?}")), "{error:?}"),
        Ok(sent) => panic!("an upload into a folder that does not exist sent {sent} bytes"),
    }

    // Through the queue: Failed, with the reason, in time.
    let transfers = core.transfers();
    let id = transfers.add(
        host(),
        files.clone(),
        Job::Upload {
            local: big.clone(),
            remote: nowhere.clone(),
        },
        WhenExists::Replace,
    );
    let started = std::time::Instant::now();
    match until_finished(transfers, id).await {
        TransferState::Failed { failure } => {
            assert!(said(&format!("{failure:?}")), "{failure:?}")
        }
        other => panic!("the upload: {other:?}"),
    }
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "it failed in {:?}",
        started.elapsed()
    );

    // The connection is still good: a file the container can write goes up whole.
    let fine = RemotePath::from("/tmp/after-228.bin");
    assert_eq!(files.upload(&big, &fine).await.unwrap(), 8 * 1024 * 1024);
    files.remove_file(&fine).await.unwrap();
}
