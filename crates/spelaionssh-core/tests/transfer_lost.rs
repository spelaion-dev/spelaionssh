//! A transfer whose file channel, or whose whole connection, ends in the middle (SSH-198), against
//! testing/docker's target. Without testing/docker's variables each test says it was skipped,
//! and skipped is not tested.
//!
//! The server side is killed from a connection of its own, by a script started before the
//! upload: once the upload's partial file has grown past [`KILL_AFTER`] bytes, it kills the
//! `sftp-server` that was not there when it began watching (the transfer's), or that process's
//! parent (the `sshd-session` of the transfer's connection). Nothing older is touched. A new
//! process is told by its id's absence from the list taken then, never by its id being higher:
//! the target runs for days, and its ids wrap past `pid_max` back to low numbers. The tests of
//! this file take [`ONE_AT_A_TIME`] so that they run one after the other; no other test may open
//! SFTP channels on the target meanwhile (`cargo test` runs one test binary at a time), and if
//! one did, the script would find two and kill nothing.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaion_transport::{AuthMethod, HopSpec, RouteSpec, connect};
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::files::{Files, RemotePath};
use spelaionssh_core::transfers::{
    Job, TransferFailure, TransferId, TransferState, Transfers, WhenExists,
};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(60);
/// Bytes of the upload on the server before its server side is killed: well into it, and far
/// from its end.
const KILL_AFTER: u64 = 4 * 1024 * 1024;
const MEGABYTES: u64 = 256;

/// Held by each test from its start to its end: the script tells the upload's `sftp-server` by
/// its being the only one that was not running when it began watching, and every test opens
/// some.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Runs `command` on the target, reached directly on a connection of its own, and returns what
/// it printed once it ended.
async fn run_on_target(keys: &Path, command: &str) -> String {
    start_on_target(keys, command, "")
        .await
        .await
        .expect("the command's task")
}

/// Starts `command` on the target, reached directly on a connection of its own, and returns once
/// its output has shown `ready`: with the task that gives everything it printed when it ends.
async fn start_on_target(
    keys: &Path,
    command: &str,
    ready: &'static str,
) -> tokio::task::JoinHandle<String> {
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
    let mut out = Vec::new();
    let mut ended = false;
    while !String::from_utf8_lossy(&out).contains(ready) {
        match tokio::time::timeout(LIMIT, channel.next())
            .await
            .expect("the command is ready")
        {
            Some(spelaion_transport::ChannelEvent::Data(bytes)) => out.extend_from_slice(&bytes),
            Some(_) => {}
            None => {
                ended = true;
                break;
            }
        }
    }
    tokio::spawn(async move {
        while !ended {
            match tokio::time::timeout(LIMIT, channel.next())
                .await
                .expect("the command ends")
            {
                Some(spelaion_transport::ChannelEvent::Data(bytes)) => {
                    out.extend_from_slice(&bytes);
                }
                Some(_) => {}
                None => ended = true,
            }
        }
        connection.close().await;
        String::from_utf8_lossy(&out).into_owned()
    })
}

/// What the script kills once the partial file has grown.
#[derive(Clone, Copy)]
enum Kill {
    /// The transfer's `sftp-server`: its channel closes, its connection stays.
    Channel,
    /// The `sshd-session` it runs under: the whole connection goes.
    Connection,
}

/// A POSIX `sh` script for the target. It notes the `sftp-server`s already running, prints
/// `watching`, and waits up to 50 s for `partial` to pass [`KILL_AFTER`] bytes. Then the
/// upload's `sftp-server` is the one not in that list: OpenSSH's processes cannot be looked into
/// by their own user (which file one holds open), but their command lines and parents can be
/// read. It kills that process, or its parent, and prints `killed <pid>`; with none, or more than
/// one, it kills nothing and says so. Ids are compared for being in the list, never for size:
/// they wrap past `pid_max`, so a new process can have a lower id than every old one (SSH-282).
/// An id is reused only after the whole range has gone round, far more processes than a test
/// starts. The list is made in the script's own shell, never in a `$(…)` subshell: a subshell's
/// command line is the script's, which names `sftp-server`, and it would count itself as new.
fn killer(directory: &str, kill: Kill) -> String {
    let victim = match kill {
        Kill::Channel => "$pid",
        Kill::Connection => "$(awk '/^PPid:/ { print $2 }' /proc/$pid/status)",
    };
    format!(
        "end=$(($(date +%s) + 50))\n\
         sftp_servers() {{\n\
           servers=' '\n\
           for p in $(ls /proc | grep -E '^[0-9]+$'); do\n\
             if tr '\\0' ' ' < /proc/$p/cmdline 2>/dev/null | grep -q sftp-server; then servers=\"$servers$p \"; fi\n\
           done\n\
         }}\n\
         sftp_servers; before=$servers\n\
         echo watching\n\
         while [ $(date +%s) -lt $end ]; do\n\
           set -- '{directory}'/.spelaion-upload-*/part-*; f=$1\n\
           s=$(stat -c %s \"$f\" 2>/dev/null || echo 0)\n\
           if [ \"$s\" -gt {KILL_AFTER} ]; then\n\
             found=''\n\
             sftp_servers\n\
             for p in $servers; do\n\
               case \"$before\" in *\" $p \"*) ;; *) found=\"$found $p\" ;; esac\n\
             done\n\
             set -- $found\n\
             if [ $# -ne 1 ]; then echo \"sftp-servers started meanwhile: $found\"; exit 1; fi\n\
             pid=$1; victim={victim}; kill -KILL $victim && echo killed $victim\n\
             printf 'file %s\\n' \"$f\"\n\
             exit 0\n\
           fi\n\
           sleep 0.01\n\
         done\n\
         echo never grew"
    )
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

/// Waits until `id` is done, failed or cancelled.
async fn finished(transfers: &Transfers, id: TransferId) -> TransferState {
    let mut events = transfers.subscribe();
    tokio::time::timeout(LIMIT, async {
        loop {
            if let Some(
                state @ (TransferState::Done { .. }
                | TransferState::Failed { .. }
                | TransferState::Cancelled),
            ) = transfers.state(id)
            {
                return state;
            }
            let _ = tokio::time::timeout(Duration::from_secs(1), events.recv()).await;
        }
    })
    .await
    .expect("the transfer ended in time")
}

struct Setup {
    core: Core,
    key: ConnectionKey,
    files: Arc<Files>,
    keys: std::path::PathBuf,
    base: String,
    _dir: spelaionssh_testing::Folder,
}

async fn setup(name: &str) -> Option<Setup> {
    let target = env::address(env::SSH_TARGET)?;
    let keys = env::keys()?;
    let (host, port) = target.rsplit_once(':').unwrap();
    let dir = spelaionssh_testing::folder();
    std::fs::create_dir_all(dir.path().join("servers")).unwrap();
    std::fs::write(
        dir.path().join("servers/target.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        ),
    )
    .unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(keys.join("known_hosts")),
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    let key = ConnectionKey::personal(ConnectionId::new("target"));
    let files = Arc::new(
        core.open_files(&key, Arc::new(NonInteractive))
            .await
            .unwrap_or_else(|error| panic!("{error}")),
    );
    let base = format!("/tmp/spelaion-lost-{name}-{}", std::process::id());
    run_on_target(&keys, &format!("rm -rf {base} && mkdir -p {base}")).await;
    Some(Setup {
        core,
        key,
        files,
        keys,
        base,
        _dir: dir,
    })
}

/// Uploads a big file and kills `kill` on the server once part of it arrived. Returns how the
/// upload failed, the partial file's path, and the local file.
async fn upload_and_kill(
    setup: &Setup,
    kill: Kill,
    local: &Path,
) -> (TransferFailure, RemotePath, TransferId) {
    let source = local.join("big.bin");
    big_file(&source, MEGABYTES);
    let remote = RemotePath::from(format!("{}/big.bin", setup.base).as_str());
    let killing = start_on_target(&setup.keys, &killer(&setup.base, kill), "watching").await;
    let id = setup.core.transfers().add(
        setup.key.clone(),
        setup.files.clone(),
        Job::Upload {
            local: source.clone(),
            remote,
        },
        WhenExists::Replace,
    );
    let state = finished(setup.core.transfers(), id).await;
    let said = killing.await.unwrap();
    assert!(said.contains("\nkilled "), "the script: {said:?}");
    let partial = said
        .lines()
        .find_map(|line| line.strip_prefix("file "))
        .unwrap();
    let TransferState::Failed { failure } = state else {
        panic!("the upload went on: {state:?}");
    };
    let message = failure.to_string();
    assert!(!message.contains("sender dropped"), "{message}");
    assert!(!message.contains("session closed"), "{message}");
    (failure, RemotePath::from(partial), id)
}

/// The transfer's `sftp-server` killed: the server closed the file channel, the message says so
/// with the file and the server, and resuming continues from the partial file.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_file_channel_says_so_and_resuming_continues() {
    let _one = ONE_AT_A_TIME.lock().await;
    let Some(setup) = setup("channel").await else {
        return;
    };
    let local = spelaionssh_testing::folder();
    let (failure, partial, id) = upload_and_kill(&setup, Kill::Channel, local.path()).await;
    let remote = RemotePath::from(format!("{}/big.bin", setup.base).as_str());
    assert_eq!(
        failure,
        TransferFailure::ChannelClosed {
            path: remote.display(),
            server: "target".into(),
        }
    );
    assert_eq!(
        failure.to_string(),
        format!("{}: target closed the file channel", remote.display())
    );

    let had = setup
        .files
        .lstat(&partial)
        .await
        .expect("the partial file stays")
        .size
        .unwrap();
    assert!(had > KILL_AFTER, "{had}");
    setup
        .core
        .resume_transfer(id, Arc::new(NonInteractive))
        .await
        .unwrap();
    let total = MEGABYTES * 1024 * 1024;
    assert_eq!(
        finished(setup.core.transfers(), id).await,
        TransferState::Done {
            bytes: total,
            files: 1,
            sync: None
        }
    );
    assert_eq!(setup.files.stat(&remote).await.unwrap().size, Some(total));
    assert!(matches!(
        setup.files.lstat(&partial).await,
        Err(spelaionssh_core::files::FilesError::NoSuchFile { .. })
    ));
    run_on_target(&setup.keys, &format!("rm -rf {}", setup.base)).await;
}

/// The transfer's connection killed on the server: the message says the connection to the
/// server was lost, with the file, and nothing reconnects.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_connection_says_so() {
    let _one = ONE_AT_A_TIME.lock().await;
    let Some(setup) = setup("connection").await else {
        return;
    };
    let local = spelaionssh_testing::folder();
    let (failure, _, _) = upload_and_kill(&setup, Kill::Connection, local.path()).await;
    let remote = RemotePath::from(format!("{}/big.bin", setup.base).as_str());
    assert_eq!(
        failure,
        TransferFailure::ConnectionLost {
            path: remote.display(),
            server: "target".into(),
        }
    );
    assert_eq!(
        failure.to_string(),
        format!("{}: the connection to target was lost", remote.display())
    );
    run_on_target(&setup.keys, &format!("rm -rf {}", setup.base)).await;
}
