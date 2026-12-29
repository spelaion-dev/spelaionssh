//! A path found on the server (FILE-7, SSH-58) against testing/docker's target, through SFTP,
//! and its server without SFTP, through ADR-022's commands: what the explorer opens for a path
//! selected in a terminal or pasted. A folder and a file whose names hold spaces, a quote and a
//! command (which never runs) are found by their absolute path; a relative path is taken from
//! the home folder; a link is followed; a path that does not exist is said to be missing.
//! Without testing/docker's variables a test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;

use spelaionssh_config::ConnectionId;
use spelaionssh_core::files::{EntryKind, Files, FilesError, Located, RemotePath};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;

/// The files of the server `name` (`target` or `target-nosftp`) at `address`.
async fn files(root: &Path, keys: &Path, name: &str, address: &str) -> Files {
    let (host, port) = address.rsplit_once(':').unwrap();
    std::fs::create_dir_all(root.join("servers")).unwrap();
    std::fs::write(
        root.join(format!("servers/{name}.toml")),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        ),
    )
    .unwrap();
    let host_key =
        std::fs::read_to_string(keys.join(format!("hostkeys/{name}/ssh_host_ed25519_key.pub")))
            .unwrap();
    let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
    let known = root.join("known_hosts");
    std::fs::write(&known, format!("[{host}]:{port} {}\n", typed.join(" "))).unwrap();
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: root.join("app_known_hosts"),
        },
    );
    core.open_files(
        &ConnectionKey::personal(ConnectionId::new(name)),
        Arc::new(NonInteractive),
    )
    .await
    .expect("the files open")
}

/// A name no other run uses.
fn unique() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
    )
}

fn located(path: &str, kind: EntryKind) -> Located {
    Located {
        path: RemotePath::from(path),
        kind,
    }
}

/// Every case, on `files`.
async fn finds_what_a_terminal_names(files: &Files) {
    let run = unique();
    let home = files
        .real_path(&RemotePath::from("."))
        .await
        .expect("the home folder")
        .display();
    let base = format!("{home}/locate {run}");
    // A name a terminal could show, made to break a command line that held it unquoted.
    let folder = format!("{base}/it's \"here\"; touch pwned-{run} #");
    files
        .make_folder(&RemotePath::from(base.as_str()))
        .await
        .expect("the base");
    files
        .make_folder(&RemotePath::from(folder.as_str()))
        .await
        .expect("the folder");
    let local = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(local.path(), b"log\n").unwrap();
    let file = format!("{folder}/app $(id).log");
    files
        .upload(local.path(), &RemotePath::from(file.as_str()))
        .await
        .expect("the file");
    let link = format!("{base}/to-the-file");
    files
        .make_symlink(
            &RemotePath::from(link.as_str()),
            &RemotePath::from(file.as_str()),
        )
        .await
        .expect("the link");

    let find = |path: String| async move { files.locate(&RemotePath::from(path.as_str())).await };
    assert_eq!(
        find(folder.clone()).await.expect("the folder"),
        located(&folder, EntryKind::Folder)
    );
    assert_eq!(
        find(file.clone()).await.expect("the file"),
        located(&file, EntryKind::File)
    );
    // Relative: from the home folder.
    let relative = file.strip_prefix(&format!("{home}/")).unwrap().to_owned();
    assert_eq!(
        find(relative).await.expect("the relative path"),
        located(&file, EntryKind::File)
    );
    assert_eq!(
        find(".".into()).await.expect("the home folder"),
        located(&home, EntryKind::Folder)
    );
    // `..` and a link: the server's own absolute form, the link followed.
    assert_eq!(
        find(format!("{folder}/../to-the-file"))
            .await
            .expect("through .."),
        located(&file, EntryKind::File)
    );
    assert_eq!(
        find(link.clone()).await.expect("the link"),
        located(&file, EntryKind::File)
    );
    // Missing: said so, the last part or one before it.
    for missing in [
        format!("{folder}/nothing"),
        format!("{base}/no folder/app.log"),
    ] {
        match find(missing.clone()).await {
            Err(FilesError::NoSuchFile { .. }) => {}
            other => panic!("{missing}: {other:?}"),
        }
    }
    // The name's command never ran, in the home folder or anywhere the test made.
    for place in [home.as_str(), base.as_str(), folder.as_str()] {
        match files
            .lstat(&RemotePath::from(format!("{place}/pwned-{run}").as_str()))
            .await
        {
            Err(FilesError::NoSuchFile { .. }) => {}
            other => panic!("pwned-{run} in {place}: {other:?}"),
        }
    }
    files
        .remove_tree(&RemotePath::from(base.as_str()))
        .await
        .expect("cleaned up");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_from_a_terminal_is_found_through_sftp() {
    let Some(address) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let files = files(dir.path(), &keys, "target", &address).await;
    assert!(!files.without_sftp_subsystem());
    finds_what_a_terminal_names(&files).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_from_a_terminal_is_found_without_sftp() {
    let Some(address) = env::address(env::SSH_NOSFTP) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let dir = spelaionssh_testing::folder();
    let files = files(dir.path(), &keys, "target-nosftp", &address).await;
    assert!(files.without_sftp_subsystem());
    finds_what_a_terminal_names(&files).await;
}
