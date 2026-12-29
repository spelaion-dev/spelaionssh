//! Editing a server's file locally (FILE-5, SSH-56) against testing/docker's target: it is
//! downloaded to a private folder, each save is uploaded, a copy the server changed meanwhile
//! is never overwritten without asking, and closing deletes the local copy. Without
//! testing/docker's variables the test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::edits::{EditId, EditState, Edits, Resolution};
use spelaionssh_core::files::RemotePath;
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Waits until edit `id` is in a state `done` accepts.
async fn until(edits: &Edits, id: EditId, done: impl Fn(&EditState) -> bool) -> EditState {
    tokio::time::timeout(LIMIT, async {
        loop {
            if let Some(state) = edits.state(id)
                && done(&state)
            {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("edit state in time: {:?}", edits.state(id)))
}

/// A save, as an editor makes it: the whole file written again. The next one is a second
/// later, so the time the editor leaves is new even on a coarse clock.
async fn save(path: &Path, text: &str) {
    tokio::time::sleep(Duration::from_millis(1100)).await;
    std::fs::write(path, text).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_uploads_each_save_and_never_overwrites_a_changed_server_copy() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (host, port) = target.rsplit_once(':').unwrap();
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "servers/target.toml",
        &format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n",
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
    let files = Arc::new(
        core.open_files(&key, Arc::new(NonInteractive))
            .await
            .unwrap_or_else(|error| panic!("{error}")),
    );
    let remote =
        RemotePath::from(format!("/tmp/spelaion-edit-{}.conf", std::process::id()).as_str());
    let scratch = dir.path().join("scratch");
    std::fs::write(&scratch, "listen 80\n").unwrap();
    files
        .upload(&scratch, &remote)
        .await
        .expect("the file to edit");
    files
        .set_permissions(&remote, 0o640)
        .await
        .expect("its mode");
    let read_remote = || {
        let files = files.clone();
        let remote = remote.clone();
        let into = dir.path().join("read-back");
        async move {
            files.download(&remote, &into).await.expect("read back");
            std::fs::read_to_string(&into).unwrap()
        }
    };

    let edits = Edits::new(dir.path().join("edits"));
    let (id, local) = edits
        .open(7, key.clone(), files.clone(), remote.clone())
        .await
        .expect("opened for editing");
    assert!(
        local.starts_with(dir.path().join("edits")),
        "{}",
        local.display()
    );
    assert_eq!(
        local.file_name().unwrap(),
        remote.display().rsplit('/').next().unwrap()
    );
    assert_eq!(std::fs::read_to_string(&local).unwrap(), "listen 80\n");
    assert_eq!(edits.state(id), Some(EditState::Watching { uploads: 0 }));

    // Two saves, each uploaded, the file's mode kept.
    save(&local, "listen 8080\n").await;
    until(&edits, id, |state| {
        *state == EditState::Watching { uploads: 1 }
    })
    .await;
    assert_eq!(read_remote().await, "listen 8080\n");
    save(&local, "listen 8443\nssl on\n").await;
    until(&edits, id, |state| {
        *state == EditState::Watching { uploads: 2 }
    })
    .await;
    assert_eq!(read_remote().await, "listen 8443\nssl on\n");
    assert_eq!(
        files.stat(&remote).await.unwrap().permissions,
        Some(0o640),
        "its mode is kept"
    );

    // Someone changes the server's copy; the next save is a conflict and uploads nothing.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    std::fs::write(&scratch, "changed on the server\n").unwrap();
    files
        .upload(&scratch, &remote)
        .await
        .expect("changed meanwhile");
    save(&local, "my third save\n").await;
    until(&edits, id, |state| {
        matches!(state, EditState::Conflict { .. })
    })
    .await;
    assert_eq!(
        read_remote().await,
        "changed on the server\n",
        "a changed copy is never overwritten without asking"
    );
    // Another save while asked uploads nothing either.
    save(&local, "my fourth save\n").await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(read_remote().await, "changed on the server\n");

    // Taking the server's copy replaces the local one, and is not uploaded back.
    edits.resolve(id, Resolution::TakeServers).await;
    until(&edits, id, |state| {
        *state == EditState::Watching { uploads: 2 }
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(&local).unwrap(),
        "changed on the server\n"
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(edits.state(id), Some(EditState::Watching { uploads: 2 }));

    // A save after another change, overwritten on purpose.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    std::fs::write(&scratch, "changed again\n").unwrap();
    files
        .upload(&scratch, &remote)
        .await
        .expect("changed again");
    save(&local, "mine wins\n").await;
    until(&edits, id, |state| {
        matches!(state, EditState::Conflict { .. })
    })
    .await;
    edits.resolve(id, Resolution::Overwrite).await;
    until(&edits, id, |state| {
        *state == EditState::Watching { uploads: 3 }
    })
    .await;
    assert_eq!(read_remote().await, "mine wins\n");

    // Closing what opened it deletes the local copy and its folder.
    edits.close_owner(7);
    assert_eq!(edits.state(id), None);
    assert!(!local.exists());
    assert!(!local.parent().unwrap().exists());
    files.remove_file(&remote).await.expect("cleaned up");
}
