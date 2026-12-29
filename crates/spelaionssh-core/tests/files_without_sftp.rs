//! Files of a server without the SFTP subsystem (SSH-57, FILE-6): listings and changes by
//! commands, contents by SCP, against testing/docker's target without SFTP. Without
//! testing/docker's variables the test says it was skipped, and skipped is not tested. It tries
//! to get around the quoting too: a name made to run a command is only a name.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::files::{EntryKind, FilesError, Missing, RemotePath};
use spelaionssh_core::transfers::{Job, TransferState, WhenExists};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};
use spelaionssh_testing as env;

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_sftp_is_browsed_and_transferred_by_commands_and_scp() {
    let Some(address) = env::address(env::SSH_NOSFTP) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (host, port) = address.rsplit_once(':').unwrap();
    let dir = spelaionssh_testing::folder();
    write(
        dir.path(),
        "servers/nosftp.toml",
        &format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        ),
    );
    // The test's own known_hosts: the server's key under the address it is reached by.
    let host_key =
        std::fs::read_to_string(keys.join("hostkeys/target-nosftp/ssh_host_ed25519_key.pub"))
            .unwrap();
    let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
    let known = dir.path().join("known_hosts");
    std::fs::write(&known, format!("[{host}]:{port} {}\n", typed.join(" "))).unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    let key = ConnectionKey::personal(ConnectionId::new("nosftp"));
    let files = Arc::new(
        core.open_files(&key, Arc::new(NonInteractive))
            .await
            .unwrap_or_else(|error| panic!("{error}")),
    );
    assert!(files.without_sftp_subsystem());
    assert_eq!(
        files.missing(),
        [
            Missing::NamesNotUtf8,
            Missing::Times,
            Missing::OwnerNames,
            Missing::Resume
        ]
    );

    let base = format!("/tmp/spelaion-nosftp-{}", std::process::id());
    let at = |name: &str| RemotePath::from(format!("{base}/{name}").as_str());
    let _ = files.remove_tree(&RemotePath::from(base.as_str())).await;
    files
        .make_folder(&RemotePath::from(base.as_str()))
        .await
        .expect("mkdir");

    // Up and back by SCP, byte for byte.
    let local = spelaionssh_testing::folder();
    let content: Vec<u8> = (0..700_000u32).map(|i| (i % 253) as u8).collect();
    let source = local.path().join("source.bin");
    std::fs::write(&source, &content).unwrap();
    assert_eq!(
        files
            .upload(&source, &at("up.bin"))
            .await
            .expect("uploaded"),
        700_000
    );
    let back = local.path().join("back.bin");
    assert_eq!(
        files
            .download(&at("up.bin"), &back)
            .await
            .expect("downloaded"),
        700_000
    );
    assert_eq!(std::fs::read(&back).unwrap(), content);

    // Listed by a command, with what each entry is.
    files.make_folder(&at("folder")).await.expect("mkdir");
    files
        .make_symlink(&at("link"), &RemotePath::from("up.bin"))
        .await
        .expect("symlink");
    let listed = files
        .list_all(&RemotePath::from(base.as_str()))
        .await
        .expect("listed");
    let kind_of = |name: &[u8]| {
        listed
            .iter()
            .find(|e| e.name == name)
            .map(|e| e.metadata.kind)
    };
    assert_eq!(kind_of(b"up.bin"), Some(EntryKind::File));
    assert_eq!(kind_of(b"folder"), Some(EntryKind::Folder));
    assert_eq!(kind_of(b"link"), Some(EntryKind::Link));
    assert!(
        listed
            .iter()
            .all(|e| !e.name.starts_with(b".spelaion-upload-")),
        "no partial file left"
    );
    assert_eq!(
        files.read_link(&at("link")).await.unwrap().as_bytes(),
        b"up.bin"
    );
    assert_eq!(files.stat(&at("link")).await.unwrap().kind, EntryKind::File);
    assert_eq!(files.stat(&at("up.bin")).await.unwrap().size, Some(700_000));
    assert!(matches!(
        files.stat(&at("absent")).await,
        Err(FilesError::NoSuchFile { .. })
    ));

    // Changes by commands.
    files
        .set_permissions(&at("up.bin"), 0o640)
        .await
        .expect("chmod");
    assert_eq!(
        files.stat(&at("up.bin")).await.unwrap().permissions,
        Some(0o640)
    );
    files
        .upload(&source, &at("copy.bin"))
        .await
        .expect("uploaded");
    assert!(
        files
            .rename(&at("copy.bin"), &at("up.bin"), false)
            .await
            .is_err(),
        "not replaced"
    );
    files
        .rename(&at("copy.bin"), &at("up.bin"), true)
        .await
        .expect("replaced");
    files
        .make_hardlink(&at("up.bin"), &at("hard.bin"))
        .await
        .expect("hard link");
    assert_eq!(
        files.stat(&at("hard.bin")).await.unwrap().size,
        Some(700_000)
    );
    files.remove_file(&at("hard.bin")).await.expect("rm");

    // What is missing says so.
    assert!(files.set_times(&at("up.bin"), 1, 1).await.is_err());
    let not_utf8 = RemotePath::from(base.as_str()).join(b"na\xffme");
    match files.stat(&not_utf8).await {
        Err(FilesError::Failed { message, .. }) => assert!(message.contains("UTF-8"), "{message}"),
        other => panic!("{other:?}"),
    }

    // A name made to run a command is a name: nothing runs (it would leave pwned-<uid> in the
    // home folder).
    let tricky = at("a'b; touch pwned-$(id -u) #");
    files
        .upload(&source, &tricky)
        .await
        .expect("uploaded under that name");
    assert_eq!(files.stat(&tricky).await.unwrap().size, Some(700_000));
    let back_tricky = local.path().join("tricky");
    files
        .download(&tricky, &back_tricky)
        .await
        .expect("downloaded");
    files.set_permissions(&tricky, 0o600).await.expect("chmod");
    files
        .rename(&tricky, &at("plain"), true)
        .await
        .expect("renamed");
    let home = files.real_path(&RemotePath::from(".")).await.expect("home");
    let in_home = files.list_all(&home).await.expect("home listed");
    assert!(
        in_home
            .iter()
            .all(|entry| !entry.name.starts_with(b"pwned")),
        "nothing ran"
    );

    // A folder through the queue, by SCP.
    let tree = local.path().join("tree");
    for n in 0..20 {
        std::fs::create_dir_all(tree.join("inner")).unwrap();
        std::fs::write(tree.join("inner").join(format!("f{n}")), format!("{n}")).unwrap();
    }
    let up = core.transfers().add(
        key.clone(),
        files.clone(),
        Job::Upload {
            local: tree.clone(),
            remote: at("tree"),
        },
        WhenExists::Replace,
    );
    let mut events = core.transfers().subscribe();
    let state = tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            if let Some(state @ (TransferState::Done { .. } | TransferState::Failed { .. })) =
                core.transfers().state(up)
            {
                return state;
            }
            events.recv().await;
        }
    })
    .await
    .expect("in time");
    assert!(
        matches!(state, TransferState::Done { files: 20, .. }),
        "{state:?}"
    );
    let inner = files.list_all(&at("tree/inner")).await.expect("listed");
    assert_eq!(inner.len(), 20);

    // What to do when a file exists, without SFTP too: beside it, or only a newer one.
    let choices = local.path().join("choices");
    std::fs::create_dir(&choices).unwrap();
    std::fs::write(choices.join("a.txt"), "one").unwrap();
    let modified = |seconds: u64| {
        let file = std::fs::File::options()
            .write(true)
            .open(choices.join("a.txt"))
            .unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    };
    let mut sizes = Vec::new();
    for (exists, text, seconds) in [
        (WhenExists::Rename, "one", 1_000_000),
        (WhenExists::Rename, "three", 1_000_000),
        (WhenExists::NewerOnly, "not newer", 1_000_000),
        (WhenExists::NewerOnly, "a newer one", 4_000_000_000),
    ] {
        std::fs::write(choices.join("a.txt"), text).unwrap();
        modified(seconds);
        let id = core.transfers().add(
            key.clone(),
            files.clone(),
            Job::Upload {
                local: choices.clone(),
                remote: at("choices"),
            },
            exists,
        );
        core.transfers().settled().await;
        let state = core.transfers().state(id);
        assert!(
            matches!(state, Some(TransferState::Done { .. })),
            "{state:?}"
        );
        let mut there: Vec<(Vec<u8>, Option<u64>)> = files
            .list_all(&at("choices"))
            .await
            .expect("listed")
            .into_iter()
            .map(|entry| (entry.name, entry.metadata.size))
            .collect();
        there.sort();
        sizes.push(there);
    }
    let entry = |name: &str, size: u64| (name.as_bytes().to_vec(), Some(size));
    assert_eq!(sizes[0], [entry("a.txt", 3)]);
    assert_eq!(sizes[1], [entry("a (2).txt", 5), entry("a.txt", 3)]);
    assert_eq!(sizes[2], sizes[1], "a file that is not newer stays out");
    assert_eq!(sizes[3], [entry("a (2).txt", 5), entry("a.txt", 11)]);

    files
        .remove_tree(&RemotePath::from(base.as_str()))
        .await
        .expect("cleaned up");
    assert!(matches!(
        files.lstat(&RemotePath::from(base.as_str())).await,
        Err(FilesError::NoSuchFile { .. })
    ));
}

/// A login whose shell is not a POSIX one (ADR-022): `fish` would run part of a file's name as
/// a command, and `tcsh` would use another name than the one chosen. Neither is sent a quoted
/// path or a script: asked first with a fixed probe, its files are not offered by commands.
#[tokio::test(flavor = "multi_thread")]
async fn a_login_shell_that_is_not_posix_gets_no_command_with_a_path() {
    let Some(address) = env::address(env::SSH_NOSFTP) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let (host, port) = address.rsplit_once(':').unwrap();
    for user in env::SSH_USERS_NOT_POSIX {
        let dir = spelaionssh_testing::folder();
        write(
            dir.path(),
            "servers/nosftp.toml",
            &format!(
                "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\n",
                keys.join("id_ed25519").display()
            ),
        );
        let host_key =
            std::fs::read_to_string(keys.join("hostkeys/target-nosftp/ssh_host_ed25519_key.pub"))
                .unwrap();
        let typed: Vec<&str> = host_key.split_whitespace().take(2).collect();
        let known = dir.path().join("known_hosts");
        std::fs::write(&known, format!("[{host}]:{port} {}\n", typed.join(" "))).unwrap();
        let core = Core::new(
            Config::load(dir.path(), &[]),
            KnownHosts {
                team_files: Vec::new(),
                user_file: Some(known),
                app_file: dir.path().join("app_known_hosts"),
            },
        );
        let key = ConnectionKey::personal(ConnectionId::new("nosftp"));
        match core.open_files(&key, Arc::new(NonInteractive)).await {
            Err(FilesError::NoSftp(message)) => {
                assert!(message.contains("POSIX shell"), "{user}: {message}");
            }
            Err(other) => panic!("{user}: {other}"),
            Ok(_) => panic!("{user}: its files were opened by commands"),
        }
    }
}
