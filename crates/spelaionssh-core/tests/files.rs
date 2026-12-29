//! The file client (SSH-51, ADR-010) against testing/docker's target, reached through both
//! bastions (a network profile of two hops), while a shell runs on the same connection. Without
//! testing/docker's variables the test says it was skipped, and skipped is not tested.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use spelaion_transport::{AuthMethod, HopSpec, RouteSpec, connect};
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::files::{EntryKind, FilesError, RemotePath};
use spelaionssh_core::{
    Config, Core, CoreEvent, KnownHosts, NonInteractive, SessionState, Subscription, TerminalSize,
};
use spelaionssh_testing as env;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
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
    let connection = tokio::time::timeout(
        LIMIT,
        connect(&route, &known, Arc::new(NonInteractive), |_| {}),
    )
    .await
    .expect("in time")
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

/// The state `session` ends connecting in.
async fn settled(
    events: &mut Subscription<CoreEvent>,
    session: spelaionssh_core::SessionId,
) -> SessionState {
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

#[tokio::test(flavor = "multi_thread")]
async fn every_file_operation_through_two_hops_beside_a_shell() {
    let Some(bastion) = env::address(env::SSH_BASTION) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    // The files the test works in, made on the target: a folder of 10,000 entries, a FIFO, a
    // file, a link to it and a name that is not UTF-8.
    let base = format!("/tmp/spelaion-files-{}", std::process::id());
    run_on_target(
        &keys,
        &format!(
            "rm -rf {base} && mkdir -p {base}/many {base}/scratch && cd {base}/many && \
             seq 1 10000 | xargs touch && mkfifo {base}/fifo && printf hello > {base}/plain.txt \
             && ln -s plain.txt {base}/link && printf raw > \"{base}/$(printf 'na\\377me')\""
        ),
    )
    .await;

    // A server through both bastions, by its name inside.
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

    // A shell first, then the files on its connection: no second login.
    let mut events = core.subscribe();
    let shell = core
        .open(&target, SIZE, Arc::new(NonInteractive))
        .await
        .expect("resolves");
    assert_eq!(settled(&mut events, shell).await, SessionState::Connected);
    let files = core
        .open_files(&target, Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(files.connection_number(), 1, "on the shell's connection");
    let at = |name: &str| RemotePath::from(format!("{base}/{name}").as_str());

    // A folder of 10,000 entries starts arriving at once, in batches.
    let started = Instant::now();
    let mut listing = files.list(&at("many"));
    let first = listing.recv().await.expect("a batch").expect("listed");
    let first_after = started.elapsed();
    let mut total = first.len();
    let mut batches = 1;
    while let Some(batch) = listing.recv().await {
        total += batch.expect("listed").len();
        batches += 1;
    }
    assert_eq!(total, 10_000);
    assert!(batches > 1, "in batches, not at the end: {batches}");
    assert!(
        first_after < Duration::from_secs(2),
        "the first batch arrived after {first_after:?}"
    );

    // A FIFO is listed as one, never opened, and blocks nothing.
    let listed = files
        .list_all(&RemotePath::from(base.as_str()))
        .await
        .expect("listed");
    let kind_of = |name: &[u8]| {
        listed
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.metadata.kind)
    };
    assert_eq!(kind_of(b"fifo"), Some(EntryKind::Fifo));
    assert_eq!(kind_of(b"link"), Some(EntryKind::Link));
    assert_eq!(kind_of(b"plain.txt"), Some(EntryKind::File));
    assert_eq!(kind_of(b"many"), Some(EntryKind::Folder));
    let local = spelaionssh_testing::folder();
    let started = Instant::now();
    assert!(matches!(
        files
            .download(&at("fifo"), &local.path().join("fifo"))
            .await,
        Err(FilesError::NotARegularFile {
            kind: EntryKind::Fifo,
            ..
        })
    ));
    assert!(
        files.stat(&at("plain.txt")).await.is_ok(),
        "the channel still answers"
    );
    assert!(started.elapsed() < Duration::from_secs(2));

    // A name that is not UTF-8, byte for byte.
    let raw_name = b"na\xffme".to_vec();
    assert_eq!(kind_of(&raw_name), Some(EntryKind::File));
    let raw_path = RemotePath::from(base.as_str()).join(&raw_name);
    let saved = local.path().join("raw");
    assert_eq!(
        files.download(&raw_path, &saved).await.expect("downloaded"),
        3
    );
    assert_eq!(std::fs::read(&saved).unwrap(), b"raw");

    // Stat follows a link, lstat does not; the link's target as written.
    assert_eq!(files.stat(&at("link")).await.unwrap().kind, EntryKind::File);
    assert_eq!(
        files.lstat(&at("link")).await.unwrap().kind,
        EntryKind::Link
    );
    assert_eq!(
        files.read_link(&at("link")).await.unwrap().as_bytes(),
        b"plain.txt"
    );
    assert!(matches!(
        files.stat(&at("absent")).await,
        Err(FilesError::NoSuchFile { .. })
    ));
    let home = files.real_path(&RemotePath::from(".")).await.expect("home");
    assert!(home.as_bytes().starts_with(b"/"), "{}", home.display());

    // Upload and download, compared byte for byte; no partial file left.
    let content: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let source = local.path().join("source.bin");
    std::fs::write(&source, &content).unwrap();
    let uploaded = at("scratch/uploaded.bin");
    assert_eq!(
        files.upload(&source, &uploaded).await.expect("uploaded"),
        300_000
    );
    let back = local.path().join("back.bin");
    files.download(&uploaded, &back).await.expect("downloaded");
    assert_eq!(std::fs::read(&back).unwrap(), content);
    let scratch = files.list_all(&at("scratch")).await.unwrap();
    assert!(
        scratch
            .iter()
            .all(|entry| !entry.name.ends_with(b".spelaion-part")),
        "no partial file is left"
    );

    // Rename: onto an existing file only when told to replace it.
    let copy = at("scratch/copy.bin");
    files.upload(&source, &copy).await.expect("uploaded");
    assert!(
        files.rename(&copy, &uploaded, false).await.is_err(),
        "refused onto an existing file"
    );
    files
        .rename(&copy, &uploaded, true)
        .await
        .expect("replaced");
    assert!(matches!(
        files.stat(&copy).await,
        Err(FilesError::NoSuchFile { .. })
    ));

    // Permissions, setuid included, and times.
    files
        .set_permissions(&uploaded, 0o4750)
        .await
        .expect("chmod");
    assert_eq!(
        files.stat(&uploaded).await.unwrap().permissions,
        Some(0o4750)
    );
    files
        .set_times(&uploaded, 1_000_000_000, 1_000_000_000)
        .await
        .expect("times");
    assert_eq!(
        files.stat(&uploaded).await.unwrap().modified,
        Some(1_000_000_000)
    );

    // Links: symbolic (written as given) and hard.
    let symlink = at("scratch/to-uploaded");
    files
        .make_symlink(&symlink, &RemotePath::from("uploaded.bin"))
        .await
        .expect("symlink");
    assert_eq!(
        files.read_link(&symlink).await.unwrap().as_bytes(),
        b"uploaded.bin"
    );
    assert_eq!(files.stat(&symlink).await.unwrap().kind, EntryKind::File);
    let hard = at("scratch/hard.bin");
    files
        .make_hardlink(&uploaded, &hard)
        .await
        .expect("hard link");
    assert_eq!(files.stat(&hard).await.unwrap().size, Some(300_000));

    // The same owner many times, as every entry of a long folder names it: asked once, and the
    // files still answer after it (60,000 ids in one request are more than the server takes,
    // and it closes the channel).
    let many_roots = vec![0u32; 60_000];
    let (users, groups) = files.owner_names(&many_roots, &many_roots).await;
    assert_eq!(users.get(&0).map(String::as_str), Some("root"));
    assert_eq!(groups.get(&0).map(String::as_str), Some("root"));
    files
        .stat(&uploaded)
        .await
        .expect("the files still answer after many owners");

    // Owner and group names.
    let metadata = files.stat(&uploaded).await.unwrap();
    let (users, groups) = files
        .owner_names(&[metadata.uid.unwrap()], &[metadata.gid.unwrap()])
        .await;
    assert_eq!(
        users.get(&metadata.uid.unwrap()).map(String::as_str),
        Some(env::SSH_USER)
    );
    assert!(groups.contains_key(&metadata.gid.unwrap()), "{groups:?}");

    // Folders: made, removed when empty, refused when not, removed with their tree.
    let nested = at("scratch/a");
    files.make_folder(&nested).await.expect("mkdir");
    files.make_folder(&at("scratch/a/b")).await.expect("mkdir");
    files
        .upload(&source, &at("scratch/a/b/file.bin"))
        .await
        .expect("uploaded");
    files
        .make_symlink(&at("scratch/a/link-out"), &RemotePath::from(base.as_str()))
        .await
        .expect("a link out of the tree");
    assert!(files.remove_folder(&nested).await.is_err(), "not empty");
    files
        .remove_tree(&nested)
        .await
        .expect("removed with its tree");
    assert!(matches!(
        files.lstat(&nested).await,
        Err(FilesError::NoSuchFile { .. })
    ));
    // The link was removed, not followed: what it pointed to is there.
    assert!(files.stat(&at("plain.txt")).await.is_ok());
    files.remove_file(&hard).await.expect("rm");
    assert!(matches!(
        files.stat(&hard).await,
        Err(FilesError::NoSuchFile { .. })
    ));

    // The shell went on all along, on the same connection.
    let shell_state = core
        .sessions()
        .into_iter()
        .find(|summary| summary.session == shell)
        .map(|summary| summary.state);
    assert_eq!(shell_state, Some(SessionState::Connected));

    drop(files);
    core.close(shell);
    run_on_target(&keys, &format!("rm -rf {base}")).await;
}
