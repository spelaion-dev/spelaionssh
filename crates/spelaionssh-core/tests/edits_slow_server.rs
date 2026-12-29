//! Editing a server's file locally (FILE-5) while the server is slow, stops half way or has the
//! file changed by someone else at the worst moment (SSH-342): what the app itself writes to the
//! local copy is never taken for a save of the person's, and a change on the server is always
//! seen as one. Against an SFTP server of this file's own, with one file, that answers when the
//! test says and writes down every attempt to upload. Nothing here needs testing/docker. With the
//! same server, what starts while an update of the app is installed, of its files (SSH-424), of a
//! session of it and of a tool that goes through it (SSH-429).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Pty};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status,
    StatusCode,
};
use spelaionssh_config::{ConnectionId, ConnectionKey};
use spelaionssh_core::edits::{EditId, EditState, Edits, Resolution};
use spelaionssh_core::files::{Files, FilesError, RemotePath, StartupShell};
use spelaionssh_core::forwards::ForwardState;
use spelaionssh_core::tools::ToolState;
use spelaionssh_core::transfers::{Job, TransferFailure, TransferId, TransferState, WhenExists};
use spelaionssh_core::under_way::{Change, UpdateInstalling, Work};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive, TerminalSize};
use tokio::sync::watch;

const LIMIT: Duration = Duration::from_secs(30);
/// Several of the edit's looks at the local copy (one every half a second).
const LOOKS: Duration = Duration::from_millis(2500);
const REMOTE: &str = "/srv/app.conf";
/// What the server is slow to tell the attributes of, however it is asked.
const TREE: &str = "/srv/tree";

/// What the server does with the file's bytes after the first ones.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rest {
    Sends,
    Holds,
    Refuses,
}

/// The server's one file, and what the test has it do.
struct Remote {
    /// Its content, and when it changed.
    file: Mutex<(Vec<u8>, u32)>,
    /// What the file becomes as soon as it has been read to its end.
    after_reading: Mutex<Option<(Vec<u8>, u32)>>,
    /// Whether the file's attributes are kept waiting.
    stat_held: watch::Sender<bool>,
    rest: watch::Sender<Rest>,
    /// Attempts to upload: each starts by making a folder for its temporary file.
    uploads: Mutex<usize>,
}

impl Remote {
    fn change(&self, content: &str, changed: u32) {
        *self.file.lock().unwrap() = (content.into(), changed);
    }

    fn uploads(&self) -> usize {
        *self.uploads.lock().unwrap()
    }
}

/// One SFTP session on it.
struct Sftp {
    remote: Arc<Remote>,
    /// The file as it was when it was opened: that is what is read.
    opened: Vec<u8>,
}

impl Sftp {
    fn attributes(&self) -> FileAttributes {
        let file = self.remote.file.lock().unwrap();
        FileAttributes {
            size: Some(file.0.len() as u64),
            uid: Some(1000),
            gid: Some(1000),
            permissions: Some(0o100644),
            atime: Some(file.1),
            mtime: Some(file.1),
            ..FileAttributes::empty()
        }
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
            files: vec![File::dummy(path.as_bytes().to_vec())],
        })
    }

    async fn stat(&mut self, id: u32, _path: SftpString) -> Result<Attrs, Self::Error> {
        let mut held = self.remote.stat_held.subscribe();
        let _ = held.wait_for(|held| !*held).await;
        Ok(Attrs {
            id,
            attrs: self.attributes(),
        })
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        if path.as_bytes() == TREE.as_bytes() {
            let mut held = self.remote.stat_held.subscribe();
            let _ = held.wait_for(|held| !*held).await;
        }
        Ok(Attrs {
            id,
            attrs: self.attributes(),
        })
    }

    async fn fstat(&mut self, id: u32, _handle: SftpHandle) -> Result<Attrs, Self::Error> {
        Ok(Attrs {
            id,
            attrs: self.attributes(),
        })
    }

    async fn open(
        &mut self,
        id: u32,
        _filename: SftpString,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        if pflags.contains(OpenFlags::WRITE) {
            return Err(StatusCode::PermissionDenied);
        }
        self.opened = self.remote.file.lock().unwrap().0.clone();
        Ok(Handle {
            id,
            handle: b"file".to_vec().into(),
        })
    }

    async fn read(
        &mut self,
        id: u32,
        _handle: SftpHandle,
        offset: u64,
        _len: u32,
    ) -> Result<Data, Self::Error> {
        if offset > 0 {
            let mut rest = self.remote.rest.subscribe();
            let rest = rest.wait_for(|rest| *rest != Rest::Holds).await;
            if rest.is_ok_and(|rest| *rest == Rest::Refuses) {
                return Err(StatusCode::Failure);
            }
        }
        // A few bytes at a time, so there is always a rest.
        let start = usize::try_from(offset).unwrap().min(self.opened.len());
        let read = self.opened[start..(start + 4).min(self.opened.len())].to_vec();
        if read.is_empty() {
            if let Some(next) = self.remote.after_reading.lock().unwrap().take() {
                *self.remote.file.lock().unwrap() = next;
            }
            return Err(StatusCode::Eof);
        }
        Ok(Data { id, data: read })
    }

    async fn mkdir(
        &mut self,
        _id: u32,
        _path: SftpString,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        *self.remote.uploads.lock().unwrap() += 1;
        Err(StatusCode::PermissionDenied)
    }

    async fn close(&mut self, id: u32, _handle: SftpHandle) -> Result<Status, Self::Error> {
        Ok(Status {
            id,
            status_code: StatusCode::Ok,
            error_message: "Ok".into(),
            language_tag: "en-US".into(),
        })
    }
}

/// The SSH side: anyone with a key gets in, and SFTP. A terminal opens and says nothing.
struct Ssh {
    remote: Arc<Remote>,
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

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _columns: u32,
        _rows: u32,
        _width: u32,
        _height: u32,
        _modes: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)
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
                russh_sftp::server::run(
                    opened.into_stream(),
                    Sftp {
                        remote: self.remote.clone(),
                        opened: Vec::new(),
                    },
                )
                .await;
            }
            _ => session.channel_failure(channel)?,
        }
        Ok(())
    }
}

/// An edit of the server's file.
struct Edited {
    edits: Edits,
    id: EditId,
    local: PathBuf,
    remote: Arc<Remote>,
    _served: Served,
}

/// The server with its file, `one two three`, and a core that has its files open.
struct Served {
    remote: Arc<Remote>,
    core: Core,
    key: ConnectionKey,
    files: Arc<Files>,
    dir: spelaionssh_testing::Folder,
}

/// Opens the file for editing; `after_reading` is what someone makes of it as soon as it has been
/// read.
async fn edit(after_reading: Option<(&str, u32)>) -> Edited {
    let served = serve(after_reading).await;
    let edits = Edits::new(served.dir.path().join("edits"));
    let (id, local) = edits
        .open(
            1,
            served.key.clone(),
            served.files.clone(),
            RemotePath::from(REMOTE),
        )
        .await
        .expect("opened for editing");
    Edited {
        edits,
        id,
        local,
        remote: served.remote.clone(),
        _served: served,
    }
}

async fn serve(after_reading: Option<(&str, u32)>) -> Served {
    let remote = Arc::new(Remote {
        file: Mutex::new(("one two three".into(), 1_000)),
        after_reading: Mutex::new(after_reading.map(|(text, changed)| (text.into(), changed))),
        stat_held: watch::Sender::new(false),
        rest: watch::Sender::new(Rest::Sends),
        uploads: Mutex::new(0),
    });
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        ..Default::default()
    });
    let served = remote.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let handler = Ssh {
                remote: served.clone(),
                channels: HashMap::new(),
            };
            let config = config.clone();
            tokio::spawn(async move {
                if let Ok(session) = russh::server::run_stream(config, socket, handler).await {
                    let _ = session.await;
                }
            });
        }
    });

    let dir = spelaionssh_testing::folder();
    let identity = dir.path().join("id_ed25519");
    let client_key = PrivateKey::from(Ed25519Keypair::from_seed(&[9; 32]));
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
    std::fs::create_dir_all(dir.path().join("servers")).unwrap();
    std::fs::write(
        dir.path().join("servers/web.toml"),
        format!(
            "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n\n\
             [[forwards]]\ntype = \"dynamic\"\nport = 0\nwith_session = true\n",
            identity.display()
        ),
    )
    .unwrap();
    // A server behind it, opened in a tool of the person's.
    std::fs::write(
        dir.path().join("servers/behind.toml"),
        "schema_version = 1\nhost = \"behind\"\nuser = \"u\"\ntunnel = \"route\"\n\n\
         [[tools]]\nname = \"probe\"\nport = 80\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("tunnels")).unwrap();
    std::fs::write(
        dir.path().join("tunnels/route.toml"),
        format!(
            "schema_version = 1\n\n[[hops]]\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n",
            identity.display()
        ),
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("ssh")).unwrap();
    std::fs::write(
        dir.path().join("ssh/tools.toml"),
        format!(
            "schema_version = 1\n\n[[tool]]\nname = \"probe\"\nprogram = '{}'\n\
             args = [\"--list\"]\n",
            std::env::current_exe().unwrap().display()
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
    let key = ConnectionKey::personal(ConnectionId::new("web"));
    let files = core
        .open_files(&key, Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    Served {
        remote,
        core,
        key,
        files: Arc::new(files),
        dir,
    }
}

/// A save, as an editor makes it. Later than what is there, even on a coarse clock.
async fn save(path: &Path, text: &str) {
    tokio::time::sleep(Duration::from_millis(1100)).await;
    std::fs::write(path, text).unwrap();
}

impl Edited {
    async fn until(&self, done: impl Fn(&EditState) -> bool) {
        tokio::time::timeout(LIMIT, async {
            while !self.edits.state(self.id).is_some_and(|state| done(&state)) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("in time: {:?}", self.edits.state(self.id)));
    }

    async fn conflict(&self) {
        self.until(|state| matches!(state, EditState::Conflict { .. }))
            .await;
        assert_eq!(self.remote.uploads(), 0);
    }

    /// Someone changes the server's file, and the person saves theirs.
    async fn in_conflict() -> Self {
        let edited = edit(None).await;
        edited.remote.change("theirs, longer", 2_000);
        save(&edited.local, "mine").await;
        edited.conflict().await;
        edited
    }

    /// Takes the server's copy; `meanwhile` runs beside it.
    async fn take_servers(&self, meanwhile: impl Future<Output = ()>) {
        tokio::time::timeout(LIMIT, async {
            tokio::join!(
                self.edits.resolve(self.id, Resolution::TakeServers),
                meanwhile
            )
        })
        .await
        .expect("resolved in time");
    }

    /// Nothing is uploaded, now or by the edit's next looks, and it is watching again.
    async fn nothing_is_uploaded(&self) {
        tokio::time::sleep(LOOKS).await;
        assert_eq!(self.remote.uploads(), 0);
        assert_eq!(
            self.edits.state(self.id),
            Some(EditState::Watching { uploads: 0 })
        );
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.local).unwrap()
    }
}

#[tokio::test]
async fn a_copy_taken_from_a_server_slow_to_tell_its_attributes_is_not_a_save() {
    let edited = Edited::in_conflict().await;
    edited.remote.stat_held.send_replace(true);
    edited
        .take_servers(async {
            // Longer than one look, shorter than two.
            tokio::time::sleep(Duration::from_millis(800)).await;
            edited.remote.stat_held.send_replace(false);
        })
        .await;
    assert_eq!(edited.text(), "theirs, longer");
    edited.nothing_is_uploaded().await;
}

/// The server's file is again as the edit first saw it, so nothing else would stop the upload.
#[tokio::test]
async fn a_copy_that_is_still_arriving_is_not_a_save() {
    let edited = Edited::in_conflict().await;
    edited.remote.change("one two three", 1_000);
    edited.remote.rest.send_replace(Rest::Holds);
    edited
        .take_servers(async {
            tokio::time::sleep(LOOKS).await;
            edited.remote.rest.send_replace(Rest::Sends);
        })
        .await;
    assert_eq!(edited.text(), "one two three");
    edited.nothing_is_uploaded().await;
}

#[tokio::test]
async fn a_copy_that_stopped_half_way_leaves_the_person_s_and_is_not_a_save() {
    let edited = Edited::in_conflict().await;
    edited.remote.change("one two three", 1_000);
    edited.remote.rest.send_replace(Rest::Refuses);
    edited.take_servers(async {}).await;
    assert_eq!(edited.text(), "mine");
    tokio::time::sleep(LOOKS).await;
    assert_eq!(edited.remote.uploads(), 0);
    assert!(
        matches!(
            edited.edits.state(edited.id),
            Some(EditState::Failed { uploads: 0, .. })
        ),
        "{:?}",
        edited.edits.state(edited.id)
    );
}

/// The person has the text from before the change: their save would overwrite it.
#[tokio::test]
async fn a_change_made_just_after_the_file_was_read_is_a_conflict() {
    let edited = edit(Some(("theirs, longer", 2_000))).await;
    assert_eq!(edited.text(), "one two three");
    save(&edited.local, "mine").await;
    edited.conflict().await;

    // The same when the copy is taken after a conflict.
    *edited.remote.after_reading.lock().unwrap() = Some(("theirs, once more".into(), 3_000));
    edited.take_servers(async {}).await;
    assert_eq!(edited.text(), "theirs, longer");
    edited.nothing_is_uploaded().await;
    save(&edited.local, "mine again").await;
    edited.conflict().await;
}

impl Served {
    /// Downloads the file as `name`.
    fn download(&self, name: &str) -> TransferId {
        self.core.transfers().add(
            self.key.clone(),
            self.files.clone(),
            Job::Download {
                remote: RemotePath::from(REMOTE),
                local: self.dir.path().join(name),
            },
            WhenExists::Replace,
        )
    }

    async fn until(&self, id: TransferId, done: impl Fn(&TransferState) -> bool) {
        let state = || self.core.transfers().state(id);
        tokio::time::timeout(LIMIT, async {
            while !state().is_some_and(|state| done(&state)) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("in time: {:?}", state()));
    }
}

#[tokio::test]
async fn no_transfer_nor_edit_starts_while_an_update_is_installed() {
    let served = serve(None).await;
    let core = &served.core;
    let refused = |id| {
        core.transfers().state(id)
            == Some(TransferState::Failed {
                failure: TransferFailure::UpdateInstalling,
            })
    };
    let open = || {
        core.edits().open(
            1,
            served.key.clone(),
            served.files.clone(),
            RemotePath::from(REMOTE),
        )
    };
    let (edit, _) = open().await.expect("opened for editing");
    served.remote.rest.send_replace(Rest::Holds);
    // Two run at once, so the third is paused before it starts.
    let running = [served.download("a"), served.download("b")];
    let paused = served.download("c");
    core.transfers().pause(paused);

    let held = core.hold_new_work();
    let mut transfers = Vec::new();
    for work in held.under_way() {
        match work {
            Work::Transfer(id, _) => transfers.push(*id),
            other => assert_eq!(*other, Work::Edit(edit)),
        }
    }
    transfers.sort();
    assert_eq!(transfers, [running[0], running[1], paused]);
    assert_eq!(held.under_way().len(), 4);
    let late = served.download("d");
    assert!(refused(late), "{:?}", core.transfers().state(late));
    core.resume_transfer(late, Arc::new(NonInteractive))
        .await
        .unwrap();
    assert!(refused(late), "{:?}", core.transfers().state(late));
    served.remote.rest.send_replace(Rest::Sends);
    assert!(matches!(
        open().await,
        Err(FilesError::UpdateInstalling(UpdateInstalling))
    ));
    // What the person was told of goes on, a paused one too.
    core.transfers().resume(paused);
    for id in [running[0], running[1], paused] {
        served
            .until(id, |state| matches!(state, TransferState::Done { .. }))
            .await;
    }
    assert!(!served.dir.path().join("d").exists());

    // It was not installed: the refused one is tried again, and a file opens.
    drop(held);
    served.remote.rest.send_replace(Rest::Holds);
    let of_late = || {
        core.under_way()
            .into_iter()
            .find(|work| matches!(work, Work::Transfer(id, _) if *id == late))
    };
    core.resume_transfer(late, Arc::new(NonInteractive))
        .await
        .unwrap();
    let first = of_late().expect("under way");
    // Tried again after a failure, it is another thing under way.
    served.remote.rest.send_replace(Rest::Refuses);
    served
        .until(late, |state| matches!(state, TransferState::Failed { .. }))
        .await;
    served.remote.rest.send_replace(Rest::Holds);
    core.resume_transfer(late, Arc::new(NonInteractive))
        .await
        .unwrap();
    assert!(of_late().is_some_and(|again| again != first));
    served.remote.rest.send_replace(Rest::Sends);
    served
        .until(late, |state| matches!(state, TransferState::Done { .. }))
        .await;
    open().await.expect("opened for editing");
    core.edits().close_all();
    assert!(core.under_way().is_empty());
}

/// Waits until `done`.
async fn becomes(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(LIMIT, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what} in time"));
}

#[tokio::test]
async fn a_folder_and_a_startup_file_are_told_and_not_changed_while_an_update_is_installed() {
    let served = serve(None).await;
    let core = &served.core;
    let delete = || {
        let files = served.files.clone();
        async move { files.remove_tree(&RemotePath::from(TREE)).await }
    };
    let add = || {
        let files = served.files.clone();
        async move { files.add_to_startup_file(StartupShell::Bash).await }
    };
    served.remote.stat_held.send_replace(true);
    let (deleting, adding) = (tokio::spawn(delete()), tokio::spawn(add()));
    becomes("both changes", || core.under_way().len() == 2).await;

    let held = core.hold_new_work();
    let told = |change| {
        let is = |work: &&Work| matches!(work, Work::Change(of, _) if *of == change);
        held.under_way().iter().filter(is).count()
    };
    assert_eq!(told(Change::Deletion), 1);
    assert_eq!(told(Change::StartupFile), 1);
    assert!(matches!(
        delete().await,
        Err(FilesError::UpdateInstalling(_))
    ));
    assert!(matches!(add().await, Err(FilesError::UpdateInstalling(_))));

    // The server refuses both: over, they are not under way any more.
    served.remote.stat_held.send_replace(false);
    assert!(deleting.await.unwrap().is_err());
    assert!(adding.await.unwrap().is_err());
    assert!(core.under_way().is_empty());
}

/// The person was told of a session that was still connecting: its forwards start all the same,
/// and say whose they are, so that nobody asks again (SSH-429).
#[tokio::test]
async fn what_a_session_brings_starts_while_an_update_is_installed_and_says_so() {
    let served = serve(None).await;
    let core = &served.core;
    let size = TerminalSize { cols: 80, rows: 24 };
    let session = core
        .open(&served.key, size, Arc::new(NonInteractive))
        .await
        .unwrap();
    let held = core.hold_new_work();
    let [Work::Session(life)] = *held.under_way() else {
        panic!("connecting still: {:?}", held.under_way());
    };
    let listening = || {
        let forwards = core.forwards().list();
        matches!(&forwards[..], [forward] if matches!(forward.state, ForwardState::Listening { .. }))
    };
    becomes("its forward", listening).await;
    let forward = core.forwards().list()[0].id;
    let now = core.under_way();
    assert_eq!(
        now,
        [Work::Session(life), Work::Forward(forward, Some(life))]
    );
    assert_eq!(now[1].came_with(), Some(life));
    core.close(session);
}

#[tokio::test]
async fn no_tool_forwards_while_an_update_is_installed() {
    let served = serve(None).await;
    let core = &served.core;
    let behind = ConnectionKey::personal(ConnectionId::new("behind"));
    let ended = || async {
        let id = core
            .start_tool(&behind, "probe", Arc::new(NonInteractive))
            .await
            .unwrap_or_else(|error| panic!("{error}"));
        let over =
            |state: &ToolState| matches!(state, ToolState::Ended { .. } | ToolState::Failed { .. });
        becomes("the end of the tool", || {
            core.tools().state(id).is_some_and(|state| over(&state))
        })
        .await;
        core.tools().state(id).unwrap()
    };
    let held = core.hold_new_work();
    let state = ended().await;
    assert!(
        matches!(&state, ToolState::Failed { message } if message.contains("update")),
        "{state:?}"
    );
    assert!(core.forwards().list().is_empty());
    drop(held);
    assert_eq!(ended().await, ToolState::Ended { code: Some(0) });
    assert_eq!(core.forwards().list().len(), 1);
}
