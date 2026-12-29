//! The upload's private staging, against an SFTP server of this test's own, in memory: one that answers as Windows' OpenSSH does (uid 0 and made-up modes
//! everywhere), one whose shared team folder is setgid and group-writable, and one where
//! another account acts at the worst moment (it swaps the staging folder for a link, takes it
//! over, opens it up, or replaces the file in it). They try to get around the barrier: nothing
//! is written to, renamed from or removed out of a staging folder that is not the upload's own,
//! and a resumed upload never reads its file back. Only the last test needs testing/docker: a
//! real team folder on a filesystem of its own.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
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
use spelaionssh_core::compare::compare;
use spelaionssh_core::files::{Files, FilesError, RemotePath};
use spelaionssh_core::sync::{Direction, Review};
use spelaionssh_core::transfers::{
    Job, SyncTrouble, TransferId, TransferState, Transfers, WhenExists,
};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};

const LIMIT: Duration = Duration::from_secs(60);
/// This account's uid on the POSIX servers, and another account's.
const OURS: u32 = 1000;
const THEIRS: u32 = 1001;
/// The team's group, which owns the shared folder.
const TEAM: u32 = 4242;
/// What every write past this offset gets from a server told to fail once: an error, as a
/// full disk or a lost channel would. Past the queue's first checkpoint (64 MiB).
const FAIL_AT: u64 = 66 * 1024 * 1024;
/// How long the server holds the first write queued behind a failed one, so that it and those
/// behind it land after the client heard of the failure, as on a busy server. The server
/// answers in order, so all of them wait.
const BEHIND_FAILURE: Duration = Duration::from_millis(200);

// --- A server of this test's own --------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Flavor {
    /// A POSIX server whose umask is 002, as a team's often is.
    Posix,
    /// Windows' OpenSSH: every uid 0, a drive as the first component of every path, `/` with
    /// mode 0o377, folders 0o777 and files 0o666 whatever their ACLs say.
    Windows,
}

/// What another account does once the upload has made its staging file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tamper {
    /// Moves the staging folder away and leaves a link to it under its name.
    FolderSwappedForLink,
    /// The folder is someone else's (taken over, or swapped for one of theirs).
    FolderOwnedByThem,
    /// The folder can be entered and changed by others.
    FolderOpened,
    /// The file in it was replaced by one of theirs.
    PartReplaced,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Folder,
    File,
    Link,
}

#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    uid: u32,
    gid: u32,
    /// Permission bits, setgid included.
    mode: u32,
    data: Vec<u8>,
    target: Vec<u8>,
}

impl Node {
    fn folder(uid: u32, gid: u32, mode: u32) -> Self {
        Node {
            kind: Kind::Folder,
            uid,
            gid,
            mode,
            data: Vec::new(),
            target: Vec::new(),
        }
    }

    fn file(uid: u32, gid: u32, mode: u32, data: &[u8]) -> Self {
        Node {
            kind: Kind::File,
            uid,
            gid,
            mode,
            data: data.to_vec(),
            target: Vec::new(),
        }
    }
}

/// The server's files, and what the test reads afterwards of what was asked of it.
struct Disk {
    flavor: Flavor,
    home: Vec<u8>,
    nodes: BTreeMap<Vec<u8>, Node>,
    /// Names a folder's listing gives besides its entries, which cannot be paths here.
    odd_names: HashMap<Vec<u8>, Vec<Vec<u8>>>,
    tamper: Option<Tamper>,
    /// Fails, once, every write past [`FAIL_AT`].
    fail_once: bool,
    /// The attributes every file was created with.
    created_with: Vec<(Vec<u8>, FileAttributes)>,
    /// Each write: the file and its offset.
    writes: Vec<(Vec<u8>, u64)>,
    /// Reads of files in a staging folder.
    staged_reads: usize,
    /// The time it gives every file, whatever time it was asked to set.
    clock: u32,
}

type Shared = Arc<Mutex<Disk>>;

impl Disk {
    fn new(flavor: Flavor) -> Shared {
        let home: Vec<u8> = match flavor {
            Flavor::Posix => b"/home/spelaion".to_vec(),
            Flavor::Windows => b"/C:/Users/spelaion".to_vec(),
        };
        let mut disk = Disk {
            flavor,
            home: home.clone(),
            nodes: BTreeMap::new(),
            odd_names: HashMap::new(),
            tamper: None,
            fail_once: false,
            created_with: Vec::new(),
            writes: Vec::new(),
            staged_reads: 0,
            clock: 0,
        };
        match flavor {
            Flavor::Posix => {
                disk.add(b"/", Node::folder(0, 0, 0o755));
                disk.add(b"/home", Node::folder(0, 0, 0o755));
                disk.add(&home, Node::folder(OURS, OURS, 0o700));
                disk.add(b"/srv", Node::folder(0, 0, 0o755));
                // The team's folder: setgid, its group may write in it, and it is root's.
                disk.add(b"/srv/team", Node::folder(0, TEAM, 0o2775));
                disk.add(b"/elsewhere", Node::folder(THEIRS, THEIRS, 0o777));
            }
            Flavor::Windows => {
                disk.add(b"/", Node::folder(0, 0, 0o377));
                disk.add(b"/C:", Node::folder(0, 0, 0o777));
                disk.add(b"/C:/Users", Node::folder(0, 0, 0o777));
                disk.add(&home, Node::folder(0, 0, 0o777));
            }
        }
        Arc::new(Mutex::new(disk))
    }

    fn add(&mut self, path: &[u8], node: Node) {
        self.nodes.insert(path.to_vec(), node);
    }

    fn uid(&self) -> u32 {
        match self.flavor {
            Flavor::Posix => OURS,
            Flavor::Windows => 0,
        }
    }

    /// `path` made absolute and plain, as `realpath` gives it.
    fn absolute(&self, path: &[u8]) -> Vec<u8> {
        let joined = if path.starts_with(b"/") {
            path.to_vec()
        } else {
            [self.home.as_slice(), b"/", path].concat()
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

    fn parent(path: &[u8]) -> Vec<u8> {
        match path.iter().rposition(|byte| *byte == b'/') {
            Some(0) | None => b"/".to_vec(),
            Some(slash) => path[..slash].to_vec(),
        }
    }

    fn attributes(&self, node: &Node) -> FileAttributes {
        let kind = match node.kind {
            Kind::Folder => 0o040000,
            Kind::File => 0o100000,
            Kind::Link => 0o120000,
        };
        let (uid, gid, mode) = match self.flavor {
            Flavor::Posix => (node.uid, node.gid, node.mode),
            // Made up, as Windows' OpenSSH makes them up; `/` is 0o377 with no kind.
            Flavor::Windows => (
                0,
                0,
                match node.kind {
                    Kind::Folder => 0o777,
                    Kind::File | Kind::Link => 0o666,
                },
            ),
        };
        let permissions = if self.flavor == Flavor::Windows && node.mode == 0o377 {
            0o377
        } else {
            kind | mode
        };
        FileAttributes {
            size: Some(node.data.len() as u64),
            uid: Some(uid),
            gid: Some(gid),
            permissions: Some(permissions),
            atime: Some(self.clock),
            mtime: Some(self.clock),
            ..FileAttributes::empty()
        }
    }

    /// Where an open file is now: a handle holds the file, not its path, so a folder of its
    /// path swapped for a link to where the folder went still leads to it.
    fn held(&self, path: &[u8]) -> Vec<u8> {
        let mut resolved = Vec::new();
        for part in path
            .split(|byte| *byte == b'/')
            .filter(|part| !part.is_empty())
        {
            resolved.push(b'/');
            resolved.extend_from_slice(part);
            if let Some(node) = self.nodes.get(&resolved)
                && node.kind == Kind::Link
            {
                resolved = node.target.clone();
            }
        }
        resolved
    }

    fn staged(path: &[u8]) -> bool {
        path.windows(17).any(|part| part == b".spelaion-upload-")
    }

    /// Another account acts on the staging folder holding `part`, which was just made.
    fn tamper_with(&mut self, part: &[u8]) {
        let Some(tamper) = self.tamper.take() else {
            return;
        };
        let folder = Disk::parent(part);
        match tamper {
            Tamper::FolderSwappedForLink => {
                let moved = b"/elsewhere/moved".to_vec();
                let inside: Vec<(Vec<u8>, Node)> = self
                    .nodes
                    .range(folder.clone()..)
                    .take_while(|(path, _)| path.starts_with(&folder))
                    .map(|(path, node)| (path.clone(), node.clone()))
                    .collect();
                for (path, node) in inside {
                    self.nodes.remove(&path);
                    let mut to = moved.clone();
                    to.extend_from_slice(&path[folder.len()..]);
                    self.nodes.insert(to, node);
                }
                let mut link = Node::folder(THEIRS, THEIRS, 0o777);
                link.kind = Kind::Link;
                link.target = moved;
                self.nodes.insert(folder, link);
            }
            Tamper::FolderOwnedByThem => {
                self.nodes.get_mut(&folder).expect("the folder").uid = THEIRS;
            }
            Tamper::FolderOpened => {
                self.nodes.get_mut(&folder).expect("the folder").mode = 0o777;
            }
            Tamper::PartReplaced => {
                let node = self.nodes.get_mut(part).expect("the file");
                node.uid = THEIRS;
                node.data = b"theirs".to_vec();
            }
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

/// One SFTP session on the disk.
struct Sftp {
    disk: Shared,
    handles: HashMap<Vec<u8>, (Vec<u8>, bool)>,
    next: u64,
    /// The handle a write just failed on: the next write to it is held [`BEHIND_FAILURE`].
    failed: Option<Vec<u8>>,
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".into(),
        language_tag: "en-US".into(),
    }
}

impl Sftp {
    fn handle(&mut self, path: Vec<u8>) -> Vec<u8> {
        self.next += 1;
        let handle = format!("h{}", self.next).into_bytes();
        self.handles.insert(handle.clone(), (path, false));
        handle
    }

    fn path_of(&self, handle: &SftpHandle) -> Result<Vec<u8>, StatusCode> {
        let path = self
            .handles
            .get(handle.as_bytes())
            .map(|(path, _)| path.clone())
            .ok_or(StatusCode::Failure)?;
        Ok(self.disk.lock().unwrap().held(&path))
    }
}

impl russh_sftp::server::Handler for Sftp {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        let disk = self.disk.lock().unwrap();
        let path = disk.absolute(path.as_bytes());
        Ok(Name {
            id,
            files: vec![File::dummy(path)],
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let disk = self.disk.lock().unwrap();
        let mut path = disk.absolute(path.as_bytes());
        loop {
            let node = disk.nodes.get(&path).ok_or(StatusCode::NoSuchFile)?;
            if node.kind == Kind::Link {
                path = node.target.clone();
                continue;
            }
            return Ok(Attrs {
                id,
                attrs: disk.attributes(node),
            });
        }
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let disk = self.disk.lock().unwrap();
        let path = disk.absolute(path.as_bytes());
        let node = disk.nodes.get(&path).ok_or(StatusCode::NoSuchFile)?;
        Ok(Attrs {
            id,
            attrs: disk.attributes(node),
        })
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        let path = self.path_of(&handle)?;
        let disk = self.disk.lock().unwrap();
        let node = disk.nodes.get(&path).ok_or(StatusCode::NoSuchFile)?;
        Ok(Attrs {
            id,
            attrs: disk.attributes(node),
        })
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, Self::Error> {
        let path = {
            let disk = self.disk.lock().unwrap();
            let path = disk.absolute(path.as_bytes());
            match disk.nodes.get(&path) {
                Some(node) if node.kind == Kind::Folder => path,
                Some(_) => return Err(StatusCode::Failure),
                None => return Err(StatusCode::NoSuchFile),
            }
        };
        Ok(Handle {
            id,
            handle: self.handle(path).into(),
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
            .map(|(name, node)| File::new(name, disk.attributes(&node)))
            .collect();
        for name in disk.odd_names.get(&path).into_iter().flatten() {
            files.push(File::new(
                name.clone(),
                disk.attributes(&Node::file(OURS, OURS, 0o644, b"odd")),
            ));
        }
        Ok(Name { id, files })
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        pflags: OpenFlags,
        attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let path = {
            let mut disk = self.disk.lock().unwrap();
            let path = disk.absolute(filename.as_bytes());
            let exists = disk.nodes.contains_key(&path);
            if pflags.contains(OpenFlags::CREATE) && !exists {
                let parent = disk
                    .nodes
                    .get(&Disk::parent(&path))
                    .cloned()
                    .ok_or(StatusCode::NoSuchFile)?;
                if parent.kind != Kind::Folder {
                    return Err(StatusCode::Failure);
                }
                // As a POSIX server makes it: the umask (002) off the mode asked, or 0666;
                // a setgid folder's group.
                let mode = attrs.permissions.unwrap_or(0o666) & 0o777 & !0o002;
                let gid = if parent.mode & 0o2000 != 0 {
                    parent.gid
                } else {
                    OURS
                };
                let uid = disk.uid();
                disk.add(&path, Node::file(uid, gid, mode, b""));
                disk.created_with.push((path.clone(), attrs));
                if Disk::staged(&path) {
                    disk.tamper_with(&path);
                }
            } else if pflags.contains(OpenFlags::CREATE | OpenFlags::EXCLUDE) {
                return Err(StatusCode::Failure);
            } else {
                let node = disk.nodes.get_mut(&path).ok_or(StatusCode::NoSuchFile)?;
                if node.kind != Kind::File {
                    return Err(StatusCode::Failure);
                }
                if pflags.contains(OpenFlags::TRUNCATE) {
                    node.data.clear();
                }
            }
            path
        };
        Ok(Handle {
            id,
            handle: self.handle(path).into(),
        })
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let path = self.path_of(&handle)?;
        let mut disk = self.disk.lock().unwrap();
        if Disk::staged(&path) {
            disk.staged_reads += 1;
        }
        let node = disk.nodes.get(&path).ok_or(StatusCode::NoSuchFile)?;
        let start = offset as usize;
        if start >= node.data.len() {
            return Err(StatusCode::Eof);
        }
        let end = (start + len as usize).min(node.data.len());
        Ok(Data {
            id,
            data: node.data[start..end].to_vec(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let path = self.path_of(&handle)?;
        if self.failed.as_deref() == Some(handle.as_bytes()) {
            self.failed = None;
            tokio::time::sleep(BEHIND_FAILURE).await;
        }
        let mut disk = self.disk.lock().unwrap();
        if disk.fail_once && offset >= FAIL_AT {
            disk.fail_once = false;
            self.failed = Some(handle.as_bytes().to_vec());
            return Err(StatusCode::Failure);
        }
        disk.writes.push((path.clone(), offset));
        let node = disk.nodes.get_mut(&path).ok_or(StatusCode::NoSuchFile)?;
        let end = offset as usize + data.len();
        if node.data.len() < end {
            node.data.resize(end, 0);
        }
        node.data[offset as usize..end].copy_from_slice(&data);
        Ok(ok(id))
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        self.handles.remove(handle.as_bytes());
        Ok(ok(id))
    }

    async fn fsetstat(
        &mut self,
        id: u32,
        handle: SftpHandle,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let path = self.path_of(&handle)?;
        let mut disk = self.disk.lock().unwrap();
        let node = disk.nodes.get_mut(&path).ok_or(StatusCode::NoSuchFile)?;
        if let Some(size) = attrs.size {
            node.data.resize(size as usize, 0);
        }
        Ok(ok(id))
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: SftpString,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let disk = self.disk.lock().unwrap();
        let path = disk.absolute(path.as_bytes());
        disk.nodes.get(&path).ok_or(StatusCode::NoSuchFile)?;
        Ok(ok(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let mut disk = self.disk.lock().unwrap();
        let path = disk.absolute(path.as_bytes());
        if disk.nodes.contains_key(&path) {
            return Err(StatusCode::Failure);
        }
        let parent = disk
            .nodes
            .get(&Disk::parent(&path))
            .cloned()
            .ok_or(StatusCode::NoSuchFile)?;
        if parent.kind != Kind::Folder {
            return Err(StatusCode::Failure);
        }
        // A setgid folder's folders are setgid and of its group, as on Linux.
        let mode = attrs.permissions.unwrap_or(0o777) & 0o777 & !0o002 | (parent.mode & 0o2000);
        let gid = if parent.mode & 0o2000 != 0 {
            parent.gid
        } else {
            OURS
        };
        let uid = disk.uid();
        disk.add(&path, Node::folder(uid, gid, mode));
        Ok(ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
        let mut disk = self.disk.lock().unwrap();
        let path = disk.absolute(path.as_bytes());
        match disk.nodes.get(&path) {
            Some(node) if node.kind == Kind::Folder && disk.children(&path).is_empty() => {
                disk.nodes.remove(&path);
                Ok(ok(id))
            }
            Some(_) => Err(StatusCode::Failure),
            None => Err(StatusCode::NoSuchFile),
        }
    }

    async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, Self::Error> {
        let mut disk = self.disk.lock().unwrap();
        let path = disk.absolute(filename.as_bytes());
        match disk.nodes.get(&path) {
            Some(node) if node.kind != Kind::Folder => {
                disk.nodes.remove(&path);
                Ok(ok(id))
            }
            Some(_) => Err(StatusCode::Failure),
            None => Err(StatusCode::NoSuchFile),
        }
    }

    /// As rename(2): a file renamed over another replaces it.
    async fn rename(
        &mut self,
        id: u32,
        oldpath: SftpString,
        newpath: SftpString,
    ) -> Result<Status, Self::Error> {
        let mut disk = self.disk.lock().unwrap();
        let from = disk.absolute(oldpath.as_bytes());
        let to = disk.absolute(newpath.as_bytes());
        let node = disk.nodes.remove(&from).ok_or(StatusCode::NoSuchFile)?;
        disk.nodes.insert(to, node);
        Ok(ok(id))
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
                    failed: None,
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

async fn setup(flavor: Flavor) -> Setup {
    let disk = Disk::new(flavor);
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

    fn local_file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.local.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn disk(&self) -> std::sync::MutexGuard<'_, Disk> {
        self.disk.lock().unwrap()
    }

    fn data(&self, path: &[u8]) -> Option<Vec<u8>> {
        self.disk().nodes.get(path).map(|node| node.data.clone())
    }

    /// The staging folders left under `folder`.
    fn stages(&self, folder: &[u8]) -> Vec<Vec<u8>> {
        self.disk()
            .children(folder)
            .into_iter()
            .map(|(name, _)| name)
            .filter(|name| name.starts_with(b".spelaion-upload-"))
            .collect()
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

/// `megabytes` of a pattern that is not all zeros, with `mark` in each megabyte.
fn pattern(megabytes: usize, mark: u8) -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..megabytes * 1024 * 1024)
        .map(|i| ((i as u32).wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    for chunk in bytes.chunks_mut(1024 * 1024) {
        chunk[0] = mark;
    }
    bytes
}

// --- Windows' OpenSSH ----------------------------------------------------------------------

/// Windows' OpenSSH reports uid 0 and a mode it makes up for every file, `/` as 0o377: the
/// upload's staging is not judged by them, and an upload there works, through the explorer's
/// upload, the queue and the editor's save alike (they share the staging).
#[tokio::test(flavor = "multi_thread")]
async fn an_upload_to_windows_openssh_is_staged_beside_its_target_and_renamed_over_it() {
    let setup = setup(Flavor::Windows).await;
    let files = setup.files().await;
    let dest = b"/C:/Users/spelaion/dest".to_vec();
    setup.disk().add(&dest, Node::folder(0, 0, 0o777));
    let target = [dest.as_slice(), b"/report.txt"].concat();
    setup
        .disk()
        .add(&target, Node::file(0, 0, 0o666, b"the old report"));

    let local = setup.local_file("report.txt", b"the new report");
    let written = files
        .upload(&local, &RemotePath::new(target.clone()))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(written, 14);
    assert_eq!(setup.data(&target).unwrap(), b"the new report");
    assert!(setup.stages(&dest).is_empty(), "nothing left beside it");

    // Through the queue too.
    let local = setup.local_file("queued.txt", b"queued");
    let queued = [dest.as_slice(), b"/queued.txt"].concat();
    let id = setup.transfers().add(
        setup.key.clone(),
        files.clone(),
        Job::Upload {
            local,
            remote: RemotePath::new(queued.clone()),
        },
        WhenExists::Replace,
    );
    assert!(
        matches!(
            finished(setup.transfers(), id).await,
            TransferState::Done { files: 1, .. }
        ),
        "{:?}",
        setup.transfers().state(id)
    );
    assert_eq!(setup.data(&queued).unwrap(), b"queued");
    assert!(setup.stages(&dest).is_empty());
}

// --- A shared team folder ------------------------------------------------------------------

/// A setgid folder of the team's, which its group may write in: the file is staged in it, so
/// it is renamed within its own filesystem, and gets the folder's group and the mode the
/// server's umask gives any new file there (0664 with umask 002), as an ordinary upload would.
#[tokio::test(flavor = "multi_thread")]
async fn an_upload_into_a_team_folder_keeps_its_group_and_the_server_s_umask() {
    let setup = setup(Flavor::Posix).await;
    let files = setup.files().await;
    let local = setup.local_file("notes.txt", b"team notes");
    let target = b"/srv/team/notes.txt".to_vec();
    files
        .upload(&local, &RemotePath::new(target.clone()))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    let disk = setup.disk();
    let node = disk.nodes.get(&target).expect("uploaded");
    assert_eq!(node.data, b"team notes");
    assert_eq!(node.gid, TEAM, "the setgid folder's group");
    assert_eq!(
        node.mode, 0o664,
        "the server's umask, not a mode of the app's"
    );
    let (made, attributes) = disk.created_with.last().expect("a file was made");
    assert!(
        made.starts_with(b"/srv/team/.spelaion-upload-"),
        "staged in the target's folder: {}",
        String::from_utf8_lossy(made)
    );
    assert_eq!(attributes.permissions, None, "no mode asked for");
    drop(disk);
    assert!(setup.stages(b"/srv/team").is_empty(), "nothing left");
}

// --- A server that keeps its own times -----------------------------------------------------

/// A synchronised file whose time the server does not take (FILE-11): the file is copied, and
/// the job says that comparing again will show it as different.
#[tokio::test(flavor = "multi_thread")]
async fn a_synchronised_file_whose_time_is_not_kept_is_said() {
    let setup = setup(Flavor::Posix).await;
    setup.disk().clock = 1_000_000;
    let files = setup.files().await;
    setup.local_file("notes.txt", b"team notes");
    let comparison = compare(
        files.clone(),
        setup.local.path().to_owned(),
        RemotePath::from("/srv/team"),
        Arc::default(),
    )
    .await
    .unwrap_or_else(|error| panic!("{error}"));
    let mut review = Review::new(Arc::new(comparison));
    review.choose(Direction::ToServer, false);
    let id = setup
        .core
        .start_sync(&setup.key, files, &review, review.revision(), false)
        .unwrap();
    let state = finished(setup.transfers(), id).await;
    assert!(
        matches!(state, TransferState::Done { files: 1, sync: Some(counts), .. } if counts.times_not_kept == 1),
        "{state:?}"
    );
    let problems = setup.transfers().sync_problems(id);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].path, "notes.txt");
    assert_eq!(problems[0].what, SyncTrouble::TimeNotKept);
    assert_eq!(setup.data(b"/srv/team/notes.txt").unwrap(), b"team notes");
}

// --- Another account at the worst moment ---------------------------------------------------

/// Whatever another account does to the staging once its file is made, nothing is written to
/// it, nothing is renamed over the target, and nothing of theirs is removed.
#[tokio::test(flavor = "multi_thread")]
async fn a_staging_folder_that_stops_being_the_upload_s_own_is_never_written_or_published() {
    for tamper in [
        Tamper::FolderSwappedForLink,
        Tamper::FolderOwnedByThem,
        Tamper::FolderOpened,
        Tamper::PartReplaced,
    ] {
        let setup = setup(Flavor::Posix).await;
        let files = setup.files().await;
        let target = b"/srv/team/plan.txt".to_vec();
        setup
            .disk()
            .add(&target, Node::file(OURS, TEAM, 0o664, b"the plan"));
        setup.disk().tamper = Some(tamper);
        let local = setup.local_file("plan.txt", b"a new plan");
        let error = files
            .upload(&local, &RemotePath::new(target.clone()))
            .await
            .expect_err("refused");
        assert!(
            matches!(error, FilesError::UploadNotProtected { ref path } if path == "/srv/team/plan.txt"),
            "{tamper:?}: {error:?}"
        );
        let disk = setup.disk();
        assert!(
            disk.writes.is_empty(),
            "{tamper:?}: written {:?}",
            disk.writes
        );
        assert_eq!(
            disk.nodes.get(&target).unwrap().data,
            b"the plan",
            "{tamper:?}: the target is untouched"
        );
        if tamper == Tamper::PartReplaced {
            let theirs: Vec<&Node> = disk
                .nodes
                .iter()
                .filter(|(path, _)| Disk::staged(path))
                .map(|(_, node)| node)
                .filter(|node| node.kind == Kind::File)
                .collect();
            assert_eq!(theirs.len(), 1, "their file stays");
            assert_eq!(theirs[0].data, b"theirs");
        }
        if tamper == Tamper::FolderSwappedForLink {
            assert!(
                disk.nodes.contains_key(b"/elsewhere/moved".as_slice()),
                "what the link leads to is not removed"
            );
        }
    }
}

// --- Resuming ------------------------------------------------------------------------------

/// The queue's upload that failed past its first checkpoint, tried again: it continues from
/// the checkpoint, writing nothing before it and reading nothing back.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_upload_continues_from_its_checkpoint_without_reading_anything_back() {
    let setup = setup(Flavor::Posix).await;
    let bytes = pattern(70, 1);
    let local = setup.local_file("big.bin", &bytes);
    let target = b"/srv/team/big.bin".to_vec();
    setup.disk().fail_once = true;
    let id = setup.transfers().add(
        setup.key.clone(),
        setup.files().await,
        Job::Upload {
            local,
            remote: RemotePath::new(target.clone()),
        },
        WhenExists::Replace,
    );
    assert!(
        matches!(
            finished(setup.transfers(), id).await,
            TransferState::Failed { .. }
        ),
        "{:?}",
        setup.transfers().state(id)
    );
    assert!(setup.data(&target).is_none(), "nothing under its name yet");
    setup.disk().writes.clear();

    setup
        .core
        .resume_transfer(id, Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(
        matches!(
            finished(setup.transfers(), id).await,
            TransferState::Done { files: 1, .. }
        ),
        "{:?}",
        setup.transfers().state(id)
    );
    assert!(setup.data(&target).unwrap() == bytes, "the same bytes");
    let disk = setup.disk();
    let first = disk.writes.iter().map(|(_, offset)| *offset).min().unwrap();
    assert_eq!(first, 64 * 1024 * 1024, "continued from the checkpoint");
    assert_eq!(disk.staged_reads, 0, "nothing read back");
    drop(disk);
    assert!(setup.stages(b"/srv/team").is_empty());
}

/// A failed upload whose staging changed, or whose local file changed, before it is tried
/// again starts over in a new staging folder: what changed is never continued, and a staging
/// folder that is not its own any more is left as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_upload_whose_staging_or_file_changed_starts_over() {
    #[derive(Debug, Clone, Copy)]
    enum Change {
        FolderOpened,
        FolderOwnedByThem,
        FolderSwappedForLink,
        PartShortened,
        PartReplaced,
        LocalFileChanged,
    }
    for change in [
        Change::FolderOpened,
        Change::FolderOwnedByThem,
        Change::FolderSwappedForLink,
        Change::PartShortened,
        Change::PartReplaced,
        Change::LocalFileChanged,
    ] {
        let setup = setup(Flavor::Posix).await;
        let bytes = pattern(70, 1);
        let local = setup.local_file("big.bin", &bytes);
        let target = b"/srv/team/big.bin".to_vec();
        setup.disk().fail_once = true;
        let id = setup.transfers().add(
            setup.key.clone(),
            setup.files().await,
            Job::Upload {
                local: local.clone(),
                remote: RemotePath::new(target.clone()),
            },
            WhenExists::Replace,
        );
        assert!(matches!(
            finished(setup.transfers(), id).await,
            TransferState::Failed { .. }
        ));
        let stage = setup.stages(b"/srv/team").pop().expect("a staging folder");
        let folder = [b"/srv/team/".as_slice(), &stage].concat();
        let part = {
            let disk = setup.disk();
            let (name, _) = disk.children(&folder).pop().expect("its file");
            [folder.as_slice(), b"/", &name].concat()
        };
        let mut expected = bytes.clone();
        {
            let mut disk = setup.disk();
            match change {
                Change::FolderOpened => disk.nodes.get_mut(&folder).unwrap().mode = 0o777,
                Change::FolderOwnedByThem => disk.nodes.get_mut(&folder).unwrap().uid = THEIRS,
                Change::FolderSwappedForLink => {
                    disk.tamper = Some(Tamper::FolderSwappedForLink);
                    disk.tamper_with(&part);
                }
                Change::PartShortened => disk.nodes.get_mut(&part).unwrap().data.truncate(1024),
                Change::PartReplaced => {
                    let node = disk.nodes.get_mut(&part).unwrap();
                    node.uid = THEIRS;
                    node.data = vec![b'x'; 65 * 1024 * 1024];
                }
                Change::LocalFileChanged => {
                    // The same size, written again (its modification time moves on).
                    std::thread::sleep(Duration::from_millis(1100));
                    expected = pattern(70, 2);
                    std::fs::write(&local, &expected).unwrap();
                }
            }
            disk.writes.clear();
        }
        setup
            .core
            .resume_transfer(id, Arc::new(NonInteractive))
            .await
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(
            matches!(
                finished(setup.transfers(), id).await,
                TransferState::Done { files: 1, .. }
            ),
            "{change:?}: {:?}",
            setup.transfers().state(id)
        );
        assert!(setup.data(&target).unwrap() == expected, "{change:?}");
        let disk = setup.disk();
        assert!(
            disk.writes.iter().any(|(_, offset)| *offset == 0),
            "{change:?}: started over"
        );
        assert!(
            disk.writes.iter().all(|(path, _)| *path != part),
            "{change:?}: the old staging file was not written"
        );
        assert_eq!(disk.staged_reads, 0, "{change:?}: nothing read back");
        match change {
            Change::FolderOpened | Change::FolderOwnedByThem => {
                assert!(
                    disk.nodes.contains_key(&part),
                    "{change:?}: a folder not the upload's own is left as it is"
                );
            }
            Change::PartReplaced => {
                assert!(disk.nodes.contains_key(&part), "{change:?}: theirs stays");
            }
            Change::FolderSwappedForLink => {
                assert!(disk.nodes.contains_key(b"/elsewhere/moved".as_slice()));
            }
            Change::PartShortened | Change::LocalFileChanged => {
                assert!(
                    !disk.nodes.contains_key(&folder),
                    "{change:?}: its own staging is removed"
                );
            }
        }
    }
}

/// A failed upload cleared from the list takes its staging folder with it, once its server's
/// files are open again.
#[tokio::test(flavor = "multi_thread")]
async fn clearing_a_failed_upload_removes_its_staging() {
    let setup = setup(Flavor::Posix).await;
    let local = setup.local_file("big.bin", &pattern(70, 1));
    setup.disk().fail_once = true;
    let id = setup.transfers().add(
        setup.key.clone(),
        setup.files().await,
        Job::Upload {
            local,
            remote: RemotePath::from("/srv/team/big.bin"),
        },
        WhenExists::Replace,
    );
    assert!(matches!(
        finished(setup.transfers(), id).await,
        TransferState::Failed { .. }
    ));
    assert_eq!(setup.stages(b"/srv/team").len(), 1);
    assert_eq!(setup.transfers().clear_finished(), 1);

    // Another transfer on the same server's files: the left staging goes.
    let small = setup.local_file("small.txt", b"small");
    let next = setup.transfers().add(
        setup.key.clone(),
        setup.files().await,
        Job::Upload {
            local: small,
            remote: RemotePath::from("/home/spelaion/small.txt"),
        },
        WhenExists::Replace,
    );
    assert!(matches!(
        finished(setup.transfers(), next).await,
        TransferState::Done { .. }
    ));
    let deadline = tokio::time::Instant::now() + LIMIT;
    while !setup.stages(b"/srv/team").is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the staging is still there"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

// --- A real team folder, against testing/docker ----------------------------------------------

/// Runs `command` on testing/docker's target as its user and gives its output.
async fn on_target(keys: &std::path::Path, command: &str) -> String {
    use spelaion_transport::{AuthMethod, ChannelEvent, HopSpec, RouteSpec};
    let target = spelaionssh_testing::address(spelaionssh_testing::SSH_TARGET).expect("the target");
    let (host, port) = target.rsplit_once(':').unwrap();
    let route = RouteSpec {
        hops: vec![HopSpec {
            host: host.into(),
            port: port.parse().unwrap(),
            user: spelaionssh_testing::SSH_USER.into(),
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
    let connection = spelaion_transport::connect(&route, &known, Arc::new(NonInteractive), |_| {})
        .await
        .expect("the target");
    let mut channel = connection.open_session().await.expect("a channel");
    channel.exec(command).await.expect("the command");
    let mut out = Vec::new();
    while let Some(event) = tokio::time::timeout(LIMIT, channel.next())
        .await
        .expect("the command ends")
    {
        if let ChannelEvent::Data(bytes) = event {
            out.extend(bytes);
        }
    }
    connection.close().await;
    String::from_utf8_lossy(&out).into_owned()
}

/// The target's /srv/team: setgid, group-writable, on a filesystem other than the home's. An
/// upload there is staged in it and renamed within it, and the file gets the team's group and
/// the mode sshd's umask gives any new file, as an ordinary upload would. Without
/// testing/docker's variables it is skipped, and that is not tested.
#[tokio::test(flavor = "multi_thread")]
async fn an_upload_into_a_real_team_folder_on_its_own_filesystem_keeps_its_group() {
    let Some(target) = spelaionssh_testing::address(spelaionssh_testing::SSH_TARGET) else {
        return;
    };
    let Some(keys) = spelaionssh_testing::keys() else {
        return;
    };
    let (host, port) = target.rsplit_once(':').unwrap();
    let dir = spelaionssh_testing::folder();
    let servers = dir.path().join("servers");
    std::fs::create_dir_all(&servers).unwrap();
    std::fs::write(
        servers.join("target.toml"),
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\nauth = [\"key\"]\n\
             identity_file = '{}'\n",
            spelaionssh_testing::SSH_USER,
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
    let name = format!("team-{}.txt", std::process::id());
    let remote = format!("/srv/team/{name}");
    let devices = on_target(&keys, "stat -c '%d %a %g' /srv/team ~").await;
    let lines: Vec<&str> = devices.lines().collect();
    assert_eq!(lines.len(), 2, "{devices}");
    let (team, home) = (lines[0], lines[1]);
    assert_eq!(&team[team.find(' ').unwrap()..], " 2775 4242", "{devices}");
    assert_ne!(
        team.split(' ').next(),
        home.split(' ').next(),
        "/srv/team is on a filesystem of its own: {devices}"
    );

    let local = spelaionssh_testing::folder();
    let path = local.path().join("notes.txt");
    std::fs::write(&path, b"team notes").unwrap();
    files
        .upload(&path, &RemotePath::from(remote.as_str()))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    let metadata = files
        .lstat(&RemotePath::from(remote.as_str()))
        .await
        .unwrap();
    assert_eq!(metadata.size, Some(10));
    assert_eq!(metadata.gid, Some(TEAM), "the setgid folder's group");
    // sshd's umask (022) off 0666, as for any file a client makes there without asking a mode.
    assert_eq!(metadata.permissions, Some(0o644));
    // Through the queue too, replacing it.
    std::fs::write(&path, b"newer notes").unwrap();
    let id = core.transfers().add(
        key.clone(),
        files.clone(),
        Job::Upload {
            local: path,
            remote: RemotePath::from(remote.as_str()),
        },
        WhenExists::Replace,
    );
    assert!(
        matches!(
            finished(core.transfers(), id).await,
            TransferState::Done { files: 1, .. }
        ),
        "{:?}",
        core.transfers().state(id)
    );
    let listed = on_target(&keys, &format!("cat {remote}; ls -A /srv/team")).await;
    assert!(listed.starts_with("newer notes"), "{listed}");
    assert!(
        !listed.contains(".spelaion-upload-"),
        "nothing left: {listed}"
    );
    let _ = on_target(&keys, &format!("rm -f {remote}")).await;
}
