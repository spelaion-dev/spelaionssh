//! What a download writes here, against an SFTP server of this test's own, in memory, that
//! lists what it likes. It tries to get around the barrier: a folder whose listing holds a name
//! that cannot be one local name (`a/b`, `../escape`; on Windows a device, a stream, a drive) is
//! not downloaded at all, and a resumed download never writes through another link to its file.
//! Nothing here needs testing/docker.

use std::collections::{BTreeMap, HashMap};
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
use spelaionssh_core::files::{Files, RemotePath};
use spelaionssh_core::transfers::{Job, TransferId, TransferState, Transfers, WhenExists};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};

const LIMIT: Duration = Duration::from_secs(60);
const HOME: &[u8] = b"/home/spelaion";

// --- A server of this test's own --------------------------------------------------------------

#[derive(Clone, Debug)]
enum Node {
    Folder,
    File(Vec<u8>),
}

/// The server's files, and the names a folder's listing gives besides its entries, which
/// cannot be paths here.
#[derive(Default)]
struct Disk {
    nodes: BTreeMap<Vec<u8>, Node>,
    odd_names: HashMap<Vec<u8>, Vec<Vec<u8>>>,
    /// Writes asked of the server: a download asks none.
    writes: usize,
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
        let (mode, size) = match node {
            Node::Folder => (0o040755, 0),
            Node::File(data) => (0o100644, data.len() as u64),
        };
        FileAttributes {
            size: Some(size),
            uid: Some(1000),
            gid: Some(1000),
            permissions: Some(mode),
            atime: Some(0),
            mtime: Some(0),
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
            Some(Node::File(_)) => return Err(StatusCode::Failure),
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
            return Err(StatusCode::Eof);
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
                Disk::attributes(&Node::File(b"odd".to_vec())),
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
        if pflags.intersects(
            OpenFlags::WRITE | OpenFlags::APPEND | OpenFlags::CREATE | OpenFlags::TRUNCATE,
        ) {
            self.disk.lock().unwrap().writes += 1;
            return Err(StatusCode::PermissionDenied);
        }
        match self.disk.lock().unwrap().nodes.get(&path) {
            Some(Node::File(_)) => {}
            Some(Node::Folder) => return Err(StatusCode::Failure),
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
        let Some(Node::File(data)) = disk.nodes.get(&path) else {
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

    async fn write(
        &mut self,
        _id: u32,
        _handle: SftpHandle,
        _offset: u64,
        _data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        self.disk.lock().unwrap().writes += 1;
        Err(StatusCode::PermissionDenied)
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

/// `megabytes` of a pattern that is not all zeros.
fn pattern(megabytes: usize) -> Vec<u8> {
    (0..megabytes * 1024 * 1024)
        .map(|i| ((i as u32).wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect()
}

// --- The tests -------------------------------------------------------------------------------

/// A folder whose listing holds a name that is a path (`a/b`, `../escape`) is not downloaded:
/// no file or folder of it is written, here or above the destination. On Windows a name that
/// is a device, a stream, a drive or ends in a dot is refused the same way.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_listing_a_name_that_is_a_path_is_not_downloaded() {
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
    for name in names {
        let setup = setup().await;
        setup.add(b"/home/spelaion/shared", Node::Folder);
        setup.add(
            b"/home/spelaion/shared/fine.txt",
            Node::File(b"fine".to_vec()),
        );
        setup
            .disk
            .lock()
            .unwrap()
            .odd_names
            .insert(b"/home/spelaion/shared".to_vec(), vec![name.to_vec()]);
        let into = setup.local.path().join("downloads").join("shared");
        let id = setup.transfers().add(
            setup.key.clone(),
            setup.files().await,
            Job::Download {
                remote: RemotePath::from("/home/spelaion/shared"),
                local: into.clone(),
            },
            WhenExists::Replace,
        );
        let shown = String::from_utf8_lossy(name).into_owned();
        match finished(setup.transfers(), id).await {
            TransferState::Failed { failure } => {
                let said = failure.to_string();
                assert!(
                    said.contains("cannot be a file's name here"),
                    "{shown}: {said}"
                );
            }
            other => panic!("{shown}: {other:?}"),
        }
        assert!(!into.exists(), "{shown}: nothing of the folder written");
        assert!(
            !setup.local.path().join("downloads").join("escape").exists()
                && !setup.local.path().join("escape").exists(),
            "{shown}: nothing above it"
        );
    }
}

/// A download resumed into the file it left appends to it. One into a file with another link
/// writes a new file instead, renamed over its name, and the other link keeps its bytes. A
/// downloaded file gets the mode any new file gets here, not a private one.
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_download_appends_only_to_a_file_of_its_own() {
    let setup = setup().await;
    let bytes = pattern(3);
    setup.add(b"/home/spelaion/big.bin", Node::File(bytes.clone()));
    let files = setup.files().await;
    let into = setup.local.path().join("big.bin");
    let resume = |files: Arc<Files>| {
        setup.transfers().add(
            setup.key.clone(),
            files,
            Job::Download {
                remote: RemotePath::from("/home/spelaion/big.bin"),
                local: into.clone(),
            },
            WhenExists::Resume,
        )
    };

    std::fs::write(&into, &bytes[..1024 * 1024]).unwrap();
    let id = resume(files.clone());
    assert!(matches!(
        finished(setup.transfers(), id).await,
        TransferState::Done { .. }
    ));
    assert!(std::fs::read(&into).unwrap() == bytes);

    let other = setup.local.path().join("other-name.bin");
    std::fs::write(&into, &bytes[..1024 * 1024]).unwrap();
    std::fs::hard_link(&into, &other).unwrap();
    let id = resume(files);
    assert!(matches!(
        finished(setup.transfers(), id).await,
        TransferState::Done { .. }
    ));
    assert!(std::fs::read(&into).unwrap() == bytes);
    assert!(
        std::fs::read(&other).unwrap() == bytes[..1024 * 1024],
        "the other link keeps its bytes"
    );
    assert_eq!(
        setup.disk.lock().unwrap().writes,
        0,
        "nothing asked to be written"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&into).unwrap().permissions().mode() & 0o777;
        assert_ne!(
            mode, 0o600,
            "the ordinary mode of a new file, not a private one"
        );
    }
}
