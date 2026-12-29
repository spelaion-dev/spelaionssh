//! Comparing with, and synchronising from, a server that lists what it likes (FILE-11), against
//! an SFTP server of this test's own, in memory. It tries to get around the barrier: names that
//! are paths, links, names that differ only in case, a listing cut in the middle. None of them
//! may write or delete outside the folder, or be taken for "the folder is empty". Nothing here
//! needs testing/docker.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status,
    StatusCode,
};
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::compare::{Comparison, Found, SetAside, Side, compare};
use spelaionssh_core::files::{Files, RemotePath};
use spelaionssh_core::sync::{Action, Direction, Review};
use spelaionssh_core::transfers::{TransferId, TransferState, Transfers};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};

const LIMIT: Duration = Duration::from_secs(60);
const HOME: &[u8] = b"/home/spelaion";

// --- A server of this test's own --------------------------------------------------------------

#[derive(Clone, Debug)]
enum Node {
    Folder,
    /// Its content, and when it changed.
    File(Vec<u8>, u32),
    Link,
}

/// The server's files, and the names a folder's listing gives besides its entries, which
/// cannot be paths here.
#[derive(Default)]
struct Disk {
    nodes: BTreeMap<Vec<u8>, Node>,
    odd_names: HashMap<Vec<u8>, Vec<Vec<u8>>>,
    /// Folders whose listing fails after its first entries.
    cut: HashSet<Vec<u8>>,
    /// Every path the server was asked to remove.
    removed: Vec<Vec<u8>>,
}

type Shared = Arc<Mutex<Disk>>;

impl Disk {
    fn new() -> Shared {
        let mut disk = Disk::default();
        for folder in [b"/".as_slice(), b"/home", HOME] {
            disk.nodes.insert(folder.to_vec(), Node::Folder);
        }
        Arc::new(Mutex::new(disk))
    }

    fn absolute(path: &[u8]) -> Vec<u8> {
        let joined = if path.starts_with(b"/") {
            path.to_vec()
        } else {
            [HOME, b"/", path].concat()
        };
        let mut parts: Vec<&[u8]> = Vec::new();
        for part in joined.split(|byte| *byte == b'/') {
            match part {
                b"" | b"." => {}
                b".." => {
                    parts.pop();
                }
                part => parts.push(part),
            }
        }
        let mut out = Vec::new();
        for part in parts {
            out.push(b'/');
            out.extend_from_slice(part);
        }
        if out.is_empty() {
            out.push(b'/');
        }
        out
    }

    fn attributes(node: &Node) -> FileAttributes {
        let (mode, size, changed) = match node {
            Node::Folder => (0o040755, 0, 1_000_000),
            Node::File(data, changed) => (0o100644, data.len() as u64, *changed),
            Node::Link => (0o120777, 3, 1_000_000),
        };
        FileAttributes {
            size: Some(size),
            uid: Some(1000),
            gid: Some(1000),
            permissions: Some(mode),
            atime: Some(changed),
            mtime: Some(changed),
            ..FileAttributes::empty()
        }
    }

    fn children(&self, folder: &[u8]) -> Vec<(Vec<u8>, Node)> {
        let prefix = if folder == b"/" {
            b"/".to_vec()
        } else {
            [folder, b"/"].concat()
        };
        self.nodes
            .iter()
            .filter(|(path, _)| {
                path.starts_with(&prefix)
                    && path.len() > prefix.len()
                    && !path[prefix.len()..].contains(&b'/')
            })
            .map(|(path, node)| (path[prefix.len()..].to_vec(), node.clone()))
            .collect()
    }
}

/// One SFTP session on the disk: it lists and reads.
struct Sftp {
    disk: Shared,
    handles: HashMap<Vec<u8>, (Vec<u8>, bool)>,
    next: u64,
}

impl Sftp {
    fn handle(&mut self, path: Vec<u8>) -> SftpHandle {
        self.next += 1;
        let handle = format!("h{}", self.next).into_bytes();
        self.handles.insert(handle.clone(), (path, false));
        handle.into()
    }

    fn take_away(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        let path = Disk::absolute(path.as_bytes());
        let mut disk = self.disk.lock().unwrap();
        disk.removed.push(path.clone());
        if !disk.children(&path).is_empty() {
            return Err(StatusCode::Failure);
        }
        disk.nodes.remove(&path).ok_or(StatusCode::NoSuchFile)?;
        Ok(Status {
            id,
            status_code: StatusCode::Ok,
            error_message: "Ok".into(),
            language_tag: "en-US".into(),
        })
    }

    fn attrs(&self, id: u32, path: &[u8]) -> Result<Attrs, StatusCode> {
        let disk = self.disk.lock().unwrap();
        let node = disk.nodes.get(path).ok_or(StatusCode::NoSuchFile)?;
        Ok(Attrs {
            id,
            attrs: Disk::attributes(node),
        })
    }
}

impl russh_sftp::server::Handler for Sftp {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        Ok(Name {
            id,
            files: vec![File::dummy(Disk::absolute(path.as_bytes()))],
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        self.attrs(id, &Disk::absolute(path.as_bytes()))
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        self.attrs(id, &Disk::absolute(path.as_bytes()))
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        let (path, _) = self
            .handles
            .get(handle.as_bytes())
            .cloned()
            .ok_or(StatusCode::Failure)?;
        self.attrs(id, &path)
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, Self::Error> {
        let path = Disk::absolute(path.as_bytes());
        match self.disk.lock().unwrap().nodes.get(&path) {
            Some(Node::Folder) => {}
            Some(Node::File(..) | Node::Link) => return Err(StatusCode::Failure),
            None => return Err(StatusCode::NoSuchFile),
        }
        Ok(Handle {
            id,
            handle: self.handle(path),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        let (path, done) = self
            .handles
            .get_mut(handle.as_bytes())
            .ok_or(StatusCode::Failure)?;
        if *done {
            let cut = self.disk.lock().unwrap().cut.contains(path);
            return Err(if cut {
                StatusCode::Failure
            } else {
                StatusCode::Eof
            });
        }
        *done = true;
        let path = path.clone();
        let disk = self.disk.lock().unwrap();
        let mut files: Vec<File> = disk
            .children(&path)
            .into_iter()
            .map(|(name, node)| File::new(name, Disk::attributes(&node)))
            .collect();
        for name in disk.odd_names.get(&path).into_iter().flatten() {
            files.push(File::new(
                name.clone(),
                Disk::attributes(&Node::File(b"odd".to_vec(), 1_000_000)),
            ));
        }
        Ok(Name { id, files })
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let path = Disk::absolute(filename.as_bytes());
        if pflags.contains(OpenFlags::WRITE) {
            return Err(StatusCode::PermissionDenied);
        }
        match self.disk.lock().unwrap().nodes.get(&path) {
            Some(Node::File(..)) => {}
            Some(Node::Folder | Node::Link) => return Err(StatusCode::Failure),
            None => return Err(StatusCode::NoSuchFile),
        }
        Ok(Handle {
            id,
            handle: self.handle(path),
        })
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let (path, _) = self
            .handles
            .get(handle.as_bytes())
            .cloned()
            .ok_or(StatusCode::Failure)?;
        let disk = self.disk.lock().unwrap();
        let Some(Node::File(data, _)) = disk.nodes.get(&path) else {
            return Err(StatusCode::NoSuchFile);
        };
        let start = offset as usize;
        if start >= data.len() {
            return Err(StatusCode::Eof);
        }
        let end = (start + len as usize).min(data.len());
        Ok(Data {
            id,
            data: data[start..end].to_vec(),
        })
    }

    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
        self.take_away(id, path)
    }

    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
        self.take_away(id, path)
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        self.handles.remove(handle.as_bytes());
        Ok(Status {
            id,
            status_code: StatusCode::Ok,
            error_message: "Ok".into(),
            language_tag: "en-US".into(),
        })
    }
}

/// The SSH side: anyone with a key gets in, and an SFTP session on the disk.
struct Ssh {
    disk: Shared,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

impl russh::server::Handler for Ssh {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        _user: &str,
        _key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        match (name, self.channels.remove(&channel)) {
            ("sftp", Some(opened)) => {
                session.channel_success(channel)?;
                let sftp = Sftp {
                    disk: self.disk.clone(),
                    handles: HashMap::new(),
                    next: 0,
                };
                russh_sftp::server::run(opened.into_stream(), sftp).await;
            }
            _ => session.channel_failure(channel)?,
        }
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        _data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_failure(channel)?;
        Ok(())
    }
}

/// A core whose one server is `disk`, on a port of this machine, logging in with a key.
struct Setup {
    core: Core,
    key: ConnectionKey,
    disk: Shared,
    local: spelaionssh_testing::Folder,
    _dir: spelaionssh_testing::Folder,
}

async fn setup() -> Setup {
    let disk = Disk::new();
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        auth_rejection_time: Duration::from_millis(10),
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..Default::default()
    });
    let served = disk.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let config = config.clone();
            let handler = Ssh {
                disk: served.clone(),
                channels: HashMap::new(),
            };
            tokio::spawn(async move {
                if let Ok(session) = russh::server::run_stream(config, socket, handler).await {
                    let _ = session.await;
                }
            });
        }
    });
    let dir = spelaionssh_testing::folder();
    let client_key = PrivateKey::from(Ed25519Keypair::from_seed(&[9; 32]));
    let identity = dir.path().join("id_ed25519");
    std::fs::write(
        &identity,
        client_key.to_openssh(LineEnding::LF).unwrap().as_bytes(),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&identity, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let public = host_key.public_key().to_openssh().unwrap();
    let public: Vec<&str> = public.split_whitespace().take(2).collect();
    let known = dir.path().join("known_hosts");
    std::fs::write(&known, format!("[127.0.0.1]:{port} {}\n", public.join(" "))).unwrap();
    let servers = dir.path().join("servers");
    std::fs::create_dir_all(&servers).unwrap();
    std::fs::write(
        servers.join("odd.toml"),
        format!(
            "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"spelaion\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n",
            identity.display()
        ),
    )
    .unwrap();
    let core = Core::new(
        Config::load(dir.path(), &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: Some(known),
            app_file: dir.path().join("app_known_hosts"),
        },
    );
    Setup {
        core,
        key: ConnectionKey::personal(ConnectionId::new("odd")),
        disk,
        local: spelaionssh_testing::folder(),
        _dir: dir,
    }
}

impl Setup {
    async fn files(&self) -> Arc<Files> {
        Arc::new(
            self.core
                .open_files(&self.key, Arc::new(NonInteractive))
                .await
                .unwrap_or_else(|error| panic!("{error}")),
        )
    }

    fn add(&self, path: &[u8], node: Node) {
        self.disk.lock().unwrap().nodes.insert(path.to_vec(), node);
    }

    fn transfers(&self) -> &Transfers {
        self.core.transfers()
    }
}

/// Waits until `id` is done, failed or cancelled.
async fn finished(transfers: &Transfers, id: TransferId) -> TransferState {
    let mut events = transfers.subscribe();
    let deadline = tokio::time::Instant::now() + LIMIT;
    loop {
        if let Some(
            state @ (TransferState::Done { .. }
            | TransferState::Failed { .. }
            | TransferState::Cancelled),
        ) = transfers.state(id)
        {
            return state;
        }
        let left = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .unwrap_or_else(|| panic!("not finished in {LIMIT:?}: {:?}", transfers.state(id)));
        let _ = tokio::time::timeout(left.min(Duration::from_millis(200)), events.recv()).await;
    }
}

const SHARED: &str = "/home/spelaion/shared";

impl Setup {
    /// A file of the shared folder on the server, changed at 1,000,000.
    fn there(&self, name: &str, text: &str) {
        self.add(
            format!("{SHARED}/{name}").as_bytes(),
            Node::File(text.as_bytes().to_vec(), 1_000_000),
        );
    }

    fn folder_there(&self, name: &str) {
        let path = format!("{SHARED}/{name}");
        self.add(path.trim_end_matches('/').as_bytes(), Node::Folder);
    }

    /// A file of this computer's folder, changed at 1,000,000.
    fn here(&self, name: &str, text: &str) {
        let path = self.local.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000))
            .unwrap();
    }

    async fn compare(&self, files: &Arc<Files>) -> Comparison {
        compare(
            files.clone(),
            self.local.path().to_owned(),
            RemotePath::from(SHARED),
            Arc::new(AtomicU64::new(0)),
        )
        .await
        .unwrap_or_else(|error| panic!("{error}"))
    }

    /// Runs everything `comparison` offers in `direction`, deletions included.
    async fn sync(
        &self,
        files: &Arc<Files>,
        comparison: Comparison,
        direction: Direction,
    ) -> Option<TransferState> {
        let mut review = Review::new(Arc::new(comparison));
        review.choose(direction, true);
        let id = self
            .core
            .start_sync(&self.key, files.clone(), &review, review.revision(), true)
            .ok()?;
        Some(finished(self.transfers(), id).await)
    }

    fn removed(&self) -> Vec<String> {
        let disk = self.disk.lock().unwrap();
        disk.removed
            .iter()
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect()
    }
}

fn aside(comparison: &Comparison) -> Vec<(String, SetAside)> {
    comparison
        .rows
        .iter()
        .filter_map(|row| match &row.found {
            Found::SetAside(why) => Some((row.name.clone(), why.clone())),
            _ => None,
        })
        .collect()
}

// --- The tests -------------------------------------------------------------------------------

/// A name that is a path (`a/b`, `..` within one), or that means something else on Windows, is
/// set aside, and synchronising the rest writes nothing outside the folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_is_a_path_is_never_reached() {
    let mut names: Vec<&[u8]> = vec![b"a/b", b"../escape", b"/etc/passwd"];
    if cfg!(windows) {
        names.extend([
            b"NUL.txt".as_slice(),
            b"notes:hidden",
            b"C:x",
            b"trailing.",
            b"back\\slash",
        ]);
    }
    let setup = setup().await;
    setup.folder_there("");
    setup.folder_there("inner");
    setup.there("inner/fine.txt", "fine");
    let odd: Vec<Vec<u8>> = names.iter().map(|name| name.to_vec()).collect();
    setup
        .disk
        .lock()
        .unwrap()
        .odd_names
        .insert(format!("{SHARED}/inner").into_bytes(), odd);
    let files = setup.files().await;
    let comparison = setup.compare(&files).await;
    let set_aside = aside(&comparison);
    assert_eq!(set_aside.len(), names.len(), "{set_aside:?}");
    assert!(
        set_aside
            .iter()
            .all(|(_, why)| *why == SetAside::NameNotHere)
    );
    let state = setup
        .sync(&files, comparison.clone(), Direction::ToComputer)
        .await;
    assert!(
        matches!(state, Some(TransferState::Done { files: 1, .. })),
        "{state:?}"
    );
    let inner: Vec<_> = std::fs::read_dir(setup.local.path().join("inner"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(inner, ["fine.txt"]);
    assert_eq!(std::fs::read_dir(setup.local.path()).unwrap().count(), 1);

    // Nor deleted, by way of the folder that holds them.
    std::fs::remove_dir_all(setup.local.path().join("inner")).unwrap();
    let comparison = setup.compare(&files).await;
    setup.sync(&files, comparison, Direction::ToServer).await;
    assert_eq!(setup.removed(), [format!("{SHARED}/inner/fine.txt")]);
}

/// A folder whose listing failed, or was cut after some entries, is not an empty one: nothing
/// in it, on either side, is copied or deleted, and the folder above it is not removed.
#[tokio::test(flavor = "multi_thread")]
async fn a_listing_that_was_cut_deletes_nothing() {
    let setup = setup().await;
    for folder in ["", "docs", "gone", "gone/inner"] {
        setup.folder_there(folder);
    }
    setup.there("docs/a.txt", "one");
    setup.there("gone/inner/b.txt", "two");
    setup.here("docs/a.txt", "one");
    setup.here("docs/only-here.txt", "precious");
    {
        let mut disk = setup.disk.lock().unwrap();
        disk.cut.insert(format!("{SHARED}/docs").into_bytes());
        disk.cut.insert(format!("{SHARED}/gone/inner").into_bytes());
    }
    let files = setup.files().await;
    let comparison = setup.compare(&files).await;
    let set_aside = aside(&comparison);
    assert!(
        matches!(
            &set_aside[..],
            [
                (docs, SetAside::NotRead { side: Side::There, .. }),
                (inner, SetAside::NotRead { side: Side::There, .. }),
            ] if docs == "docs" && inner == "inner"
        ),
        "{set_aside:?}"
    );
    for direction in [Direction::ToComputer, Direction::ToServer] {
        let mut review = Review::new(Arc::new(comparison.clone()));
        review.choose(direction, true);
        assert!(
            review
                .rows()
                .iter()
                .all(|row| row.action != Action::Delete && row.action != Action::Copy),
            "{direction:?}: {:?}",
            review.rows()
        );
    }
    setup.sync(&files, comparison, Direction::ToServer).await;
    assert_eq!(setup.removed(), Vec::<String>::new());
    assert!(setup.local.path().join("docs/only-here.txt").exists());

    // The folder compared itself: there is no comparison at all.
    setup
        .disk
        .lock()
        .unwrap()
        .cut
        .insert(SHARED.as_bytes().to_vec());
    let whole = compare(
        files.clone(),
        setup.local.path().to_owned(),
        RemotePath::from(SHARED),
        Arc::new(AtomicU64::new(0)),
    )
    .await;
    assert!(whole.is_err(), "{whole:?}");
}

/// A link is never followed nor touched, and keeps the folder it is in.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_is_set_aside_and_keeps_its_folder() {
    let setup = setup().await;
    setup.folder_there("");
    setup.folder_there("gone");
    setup.add(format!("{SHARED}/gone/link").as_bytes(), Node::Link);
    setup.add(format!("{SHARED}/both").as_bytes(), Node::Link);
    setup.here("both/file.txt", "mine");
    let files = setup.files().await;
    let comparison = setup.compare(&files).await;
    assert_eq!(
        aside(&comparison),
        [
            ("both".to_owned(), SetAside::Link),
            ("link".to_owned(), SetAside::Link)
        ]
    );
    for direction in [Direction::ToServer, Direction::ToComputer] {
        let state = setup.sync(&files, comparison.clone(), direction).await;
        assert!(
            !matches!(state, Some(TransferState::Failed { .. })),
            "{state:?}"
        );
    }
    assert_eq!(setup.removed(), Vec::<String>::new());
    assert!(setup.local.path().join("both/file.txt").exists());
}

/// Names that differ only in case, where this computer takes them for one: neither is written
/// over the other, nor deleted as missing.
#[tokio::test(flavor = "multi_thread")]
async fn names_that_differ_only_in_case_are_set_aside_where_they_are_one() {
    let setup = setup().await;
    setup.folder_there("");
    setup.there("README", "upper");
    setup.there("Readme", "mixed");
    setup.there("notes", "theirs");
    setup.here("NOTES", "mine");
    // What this computer does with case, whatever its system.
    let one = setup.local.path().join("notes").exists();
    let files = setup.files().await;
    let comparison = setup.compare(&files).await;
    let set_aside = aside(&comparison);
    if one {
        assert_eq!(set_aside.len(), 4, "{set_aside:?}");
        assert!(
            set_aside
                .iter()
                .all(|(_, why)| *why == SetAside::OnlyCaseDiffers)
        );
        let state = setup.sync(&files, comparison, Direction::ToComputer).await;
        assert_eq!(state, None, "nothing to do");
        let kept = std::fs::read_to_string(setup.local.path().join("NOTES")).unwrap();
        assert_eq!(kept, "mine");
    } else {
        assert_eq!(set_aside, []);
        assert_eq!(comparison.groups().only_there, 3);
        assert_eq!(comparison.groups().only_here, 1);
    }
}

/// A server that gives no usable times: the sizes alone decide, and the comparison says so.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_times_is_compared_by_size_and_says_so() {
    let setup = setup().await;
    setup.folder_there("");
    for (name, text) in [("same", "abc"), ("longer", "abcd")] {
        setup.add(
            format!("{SHARED}/{name}").as_bytes(),
            Node::File(text.as_bytes().to_vec(), 0),
        );
        setup.here(name, "xyz");
    }
    let files = setup.files().await;
    let comparison = setup.compare(&files).await;
    assert!(comparison.server_without_times);
    assert_eq!(comparison.by_size, 2);
    assert_eq!(
        (comparison.groups().same, comparison.groups().different),
        (1, 1)
    );
    // Copied, it is the same when compared again, though its time is this computer's.
    let state = setup.sync(&files, comparison, Direction::ToComputer).await;
    assert!(
        matches!(state, Some(TransferState::Done { files: 1, .. })),
        "{state:?}"
    );
    assert_eq!(setup.compare(&files).await.groups().same, 2);
}

/// A comparison that is dropped stops: the entries read do not go on growing.
#[tokio::test(flavor = "multi_thread")]
async fn a_comparison_dropped_stops_reading() {
    let setup = setup().await;
    setup.folder_there("");
    for folder in 0..3000 {
        setup.folder_there(&format!("f{folder}"));
        setup.there(&format!("f{folder}/file"), "x");
    }
    let files = setup.files().await;
    let read = Arc::new(AtomicU64::new(0));
    let count = || read.load(std::sync::atomic::Ordering::Relaxed);
    let comparing = tokio::spawn(compare(
        files.clone(),
        setup.local.path().to_owned(),
        RemotePath::from(SHARED),
        read.clone(),
    ));
    while count() < 3001 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    comparing.abort();
    assert!(comparing.await.unwrap_err().is_cancelled());
    tokio::time::sleep(Duration::from_millis(100)).await;
    let stopped = count();
    assert!(stopped < 6000, "it had not finished: {stopped}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(count(), stopped);
}
