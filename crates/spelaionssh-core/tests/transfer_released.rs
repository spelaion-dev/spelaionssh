//! A finished transfer lets go of its server (SSH-204), against testing/docker's target. Without
//! testing/docker's variables the test says it was skipped, and skipped is not tested.
//!
//! The server logs in with a password, so that every new connection is seen: it asks for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::files::RemotePath;
use spelaionssh_core::transfers::{Job, TransferId, TransferState, Transfers, WhenExists};
use spelaionssh_core::{Config, Core, HostInfo, Interaction, KnownHosts, Secret, SecretRequest};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(60);

/// Answers the login password, counting how many times a connection asked for it.
#[derive(Default)]
struct Password {
    asked: AtomicUsize,
}

#[async_trait]
impl Interaction for Password {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("every key is pinned: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        match request {
            SecretRequest::Password { .. } => {
                self.asked.fetch_add(1, Ordering::SeqCst);
                Some(Secret::new(env::SSH_PASSWORD))
            }
            other => panic!("only the login password: {other:?}"),
        }
    }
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

/// A done, a failed and a cancelled transfer stay listed but hold no connection: once the
/// explorer closes, the server's connection closes, and trying the failed one again opens a new
/// one, asking for the password again; then it finishes from where it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_finished_transfer_holds_no_connection_and_its_retry_opens_one() {
    let (Some(target), Some(keys)) = (env::address(env::SSH_TARGET), env::keys()) else {
        return;
    };
    let (host, port) = target.rsplit_once(':').unwrap();
    let dir = spelaionssh_testing::folder();
    std::fs::create_dir_all(dir.path().join("servers")).unwrap();
    std::fs::write(
        dir.path().join("servers/target.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"password\"]\n",
            env::SSH_USER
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
    let password = Arc::new(Password::default());
    let files = Arc::new(
        core.open_files(&key, password.clone())
            .await
            .unwrap_or_else(|error| panic!("{error}")),
    );
    assert_eq!(password.asked.load(Ordering::SeqCst), 1);

    let base = format!("/tmp/spelaion-released-{}", std::process::id());
    let remote = |name: &str| RemotePath::from(format!("{base}/{name}").as_str());
    let _ = files.remove_tree(&RemotePath::from(base.as_str())).await;
    files
        .make_folder(&RemotePath::from(base.as_str()))
        .await
        .unwrap();
    let here = spelaionssh_testing::folder();
    let small = here.path().join("small.txt");
    std::fs::write(&small, "released\n").unwrap();
    let transfers = core.transfers();

    let uploaded = transfers.add(
        key.clone(),
        files.clone(),
        Job::Upload {
            local: small.clone(),
            remote: remote("small.txt"),
        },
        WhenExists::Replace,
    );
    assert_eq!(
        finished(transfers, uploaded).await,
        TransferState::Done {
            bytes: 9,
            files: 1,
            sync: None
        }
    );

    // Not there yet: it fails.
    let later = here.path().join("later.txt");
    let failed = transfers.add(
        key.clone(),
        files.clone(),
        Job::Download {
            remote: remote("later.txt"),
            local: later.clone(),
        },
        WhenExists::Replace,
    );
    assert!(
        matches!(
            finished(transfers, failed).await,
            TransferState::Failed { .. }
        ),
        "a missing file fails"
    );

    // Cancelled as soon as it is added (or done first, if it was that quick).
    let cancelled = transfers.add(
        key.clone(),
        files.clone(),
        Job::Download {
            remote: remote("small.txt"),
            local: here.path().join("cancelled.txt"),
        },
        WhenExists::Replace,
    );
    transfers.cancel(cancelled);
    assert!(matches!(
        finished(transfers, cancelled).await,
        TransferState::Cancelled | TransferState::Done { .. }
    ));

    // The file the failed transfer wanted, put there by the explorer; then it closes.
    files.upload(&small, &remote("later.txt")).await.unwrap();
    drop(files);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(transfers.list().len(), 3, "finished transfers stay listed");

    // Trying it again opens the server's files again, on a new connection: the password is
    // asked again, since the queue held no connection open.
    core.resume_transfer(failed, password.clone())
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        password.asked.load(Ordering::SeqCst),
        2,
        "the retry opened a new connection"
    );
    assert_eq!(
        finished(transfers, failed).await,
        TransferState::Done {
            bytes: 9,
            files: 1,
            sync: None
        }
    );
    assert_eq!(std::fs::read_to_string(&later).unwrap(), "released\n");

    // Resuming one that is done does nothing, and asks nothing.
    core.resume_transfer(uploaded, password.clone())
        .await
        .unwrap();
    assert_eq!(password.asked.load(Ordering::SeqCst), 2);
    assert!(matches!(
        transfers.state(uploaded),
        Some(TransferState::Done { .. })
    ));

    // The retry's files were let go of too: cleaning up connects once more.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let files = core.open_files(&key, password.clone()).await.unwrap();
    assert_eq!(
        password.asked.load(Ordering::SeqCst),
        3,
        "the retried transfer, done, held no connection"
    );
    files
        .remove_tree(&RemotePath::from(base.as_str()))
        .await
        .unwrap();
}
