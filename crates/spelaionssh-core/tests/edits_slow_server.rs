//! Editing a server's file locally (FILE-5) while the server is slow, stops half way or has the
//! file changed by someone else at the worst moment (SSH-342): what the app itself writes to the
//! local copy is never taken for a save of the person's, and a change on the server is always
//! seen as one. Against an SFTP server of this file's own, with one file, that answers when the
//! test says and writes down every attempt to upload. Nothing here needs testing/docker.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
use spelaionssh_core::edits::{EditId, EditState, Edits, Resolution};
use spelaionssh_core::files::RemotePath;
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive};
use tokio::sync::watch;

const LIMIT: Duration = Duration::from_secs(30);
/// Several of the edit's looks at the local copy (one every half a second).
const LOOKS: Duration = Duration::from_millis(2500);
const REMOTE: &str = "/srv/app.conf";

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

    async fn lstat(&mut self, id: u32, _path: SftpString) -> Result<Attrs, Self::Error> {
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

/// The SSH side: anyone with a key gets in, and SFTP.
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
    _core: Core,
    _dir: spelaionssh_testing::Folder,
}

/// Opens the file, `one two three`, for editing; `after_reading` is what someone makes of it as
/// soon as it has been read.
async fn edit(after_reading: Option<(&str, u32)>) -> Edited {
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
    let key = ConnectionKey::personal(ConnectionId::new("web"));
    let files = core
        .open_files(&key, Arc::new(NonInteractive))
        .await
        .unwrap_or_else(|error| panic!("{error}"));
    let edits = Edits::new(dir.path().join("edits"));
    let (id, local) = edits
        .open(1, key, Arc::new(files), RemotePath::from(REMOTE))
        .await
        .expect("opened for editing");
    Edited {
        edits,
        id,
        local,
        remote,
        _core: core,
        _dir: dir,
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
