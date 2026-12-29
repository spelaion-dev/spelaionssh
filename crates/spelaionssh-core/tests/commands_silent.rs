//! The commands the app runs for the person on a server that keeps the connection up and does
//! not answer (SSH-341). Each ends at the server's `connect_timeout` when its start gets no
//! answer, with an error that says so; one that changes something says that it may have been
//! done. A command that started is never cut for being slow, unless it only reads something
//! short. Against an SSH server of this file's own, without SFTP, which answers each command as
//! the test says: these tests run everywhere.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId};
use spelaionssh_config::ConnectionId;
use spelaionssh_core::containers::{
    ContainerAction, ContainerEngine, ContainerError, HostContainers,
};
use spelaionssh_core::files::{Files, FilesError, RemotePath};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts, NonInteractive, Unreached};

/// How long a wait that must end may take: far longer than the server's `connect_timeout`.
const LIMIT: Duration = Duration::from_secs(30);
/// The server's `connect_timeout`: the login counts against it too.
const SHORT: Duration = Duration::from_secs(3);
/// How long a slow command takes: longer than [`SHORT`].
const SLOW: Duration = Duration::from_millis(4500);

/// What the server does with a command.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reply {
    /// Does not even say that it started.
    Nothing,
    /// Says that it started, and nothing else.
    Starts,
    /// Ends well with this output.
    Says(&'static str),
    /// The same, in [`SLOW`].
    SaysLate(&'static str),
}

/// What the server does with the commands that hold a text; the last one that fits wins. The
/// rest end well and say nothing.
type Replies = Arc<Mutex<Vec<(&'static str, Reply)>>>;

struct Ssh {
    replies: Replies,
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
        _name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_failure(channel)
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(command).into_owned();
        let reply = self
            .replies
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(text, _)| command.contains(text))
            .map_or(Reply::Says(""), |(_, reply)| *reply);
        let (said, late) = match reply {
            Reply::Nothing => return Ok(()),
            Reply::Starts => return session.channel_success(channel),
            Reply::Says(said) => (said, Duration::ZERO),
            Reply::SaysLate(said) => (said, SLOW),
        };
        session.channel_success(channel)?;
        let handle = session.handle();
        tokio::spawn(async move {
            tokio::time::sleep(late).await;
            let _ = handle.data(channel, said.as_bytes().to_vec()).await;
            let _ = handle.exit_status_request(channel, 0).await;
            let _ = handle.close(channel).await;
        });
        Ok(())
    }
}

struct Server {
    core: Core,
    replies: Replies,
    _dir: spelaionssh_testing::Folder,
}

fn web() -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new("web"))
}

/// The person's server `web`, whose login shell reads commands as a POSIX shell does.
async fn server() -> Server {
    let replies: Replies = Arc::new(Mutex::new(vec![("printf %s", Reply::Says(r"a\'b!c"))]));
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        ..Default::default()
    });
    let served = replies.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let handler = Ssh {
                replies: served.clone(),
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
             auth = [\"key\"]\nidentity_file = '{}'\nconnect_timeout = {}\n",
            identity.display(),
            SHORT.as_secs()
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
    Server {
        core,
        replies,
        _dir: dir,
    }
}

/// `work`, which must end: at its limit, or once the server answered.
async fn ends<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(LIMIT, work)
        .await
        .expect("it does not wait for good")
}

fn unanswered(unreached: &Unreached) -> bool {
    unreached.to_string().contains("no response in 3 s")
}

impl Server {
    /// What the server does from now on with the commands that hold `text`.
    fn when(&self, text: &'static str, reply: Reply) {
        self.replies.lock().unwrap().push((text, reply));
    }

    async fn open_files(&self) -> Result<Files, FilesError> {
        ends(self.core.open_files(&web(), Arc::new(NonInteractive))).await
    }

    async fn containers(&self) -> Result<HostContainers, ContainerError> {
        ends(self.core.host_containers(&web(), Arc::new(NonInteractive))).await
    }

    async fn restart(&self) -> Result<(), ContainerError> {
        ends(self.core.container_action(
            &web(),
            ContainerEngine::Docker,
            "app",
            ContainerAction::Restart,
            Arc::new(NonInteractive),
        ))
        .await
    }

    async fn install_key(&self) -> Result<bool, FilesError> {
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[5; 32]));
        let line = key.public_key().to_openssh().unwrap();
        ends(
            self.core
                .install_public_key(&web(), &line, Arc::new(NonInteractive)),
        )
        .await
    }
}

fn is_unavailable<T>(result: Result<T, FilesError>, what: &str) {
    match result {
        Err(FilesError::Unavailable(unreached)) if unanswered(&unreached) => {}
        Err(error) => panic!("{what}: {error:?}"),
        Ok(_) => panic!("{what}: nobody answered"),
    }
}

fn may_have_run<T>(result: Result<T, FilesError>, on: &str) {
    match result {
        Err(FilesError::MayHaveRun { path }) if path == on => {}
        Err(error) => panic!("{on}: {error:?}"),
        Ok(_) => panic!("{on}: nobody answered"),
    }
}

#[tokio::test]
async fn the_questions_asked_to_open_the_files_end_at_the_limit() {
    for (question, reply) in [
        ("printf %s", Reply::Nothing),
        ("printf %s", Reply::Starts),
        ("command -v scp", Reply::Nothing),
        ("command -v scp", Reply::Starts),
    ] {
        let server = self::server().await;
        server.when(question, reply);
        is_unavailable(server.open_files().await, question);
    }
}

#[tokio::test]
async fn a_change_of_the_files_the_server_does_not_answer_may_have_been_done() {
    let server = server().await;
    let files = server.open_files().await.expect("the files, by commands");
    let (one, other) = (RemotePath::from("/srv/one"), RemotePath::from("/srv/other"));
    let source = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(source.path(), "content").unwrap();
    server.when("/srv/", Reply::Nothing);
    // The upload's private folder, made before anything of the file is sent.
    server.when("mkdir", Reply::Nothing);
    let (renamed, removed, chmod, uploaded) = tokio::join!(
        ends(files.rename(&one, &other, true)),
        ends(files.remove_file(&one)),
        ends(files.set_permissions(&one, 0o600)),
        ends(files.upload(source.path(), &other)),
    );
    may_have_run(renamed, "/srv/one");
    may_have_run(removed, "/srv/one");
    may_have_run(chmod, "/srv/one");
    may_have_run(uploaded, "/srv/other");
}

/// The file's own bytes: `scp` got its private folder and does not answer.
#[tokio::test]
async fn a_copy_to_the_server_that_does_not_answer_may_have_been_done() {
    let server = server().await;
    let files = server.open_files().await.expect("the files, by commands");
    let source = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(source.path(), "content").unwrap();
    server.when("mkdir", Reply::Says("700:1:2\n"));
    server.when("scp -t", Reply::Nothing);
    let to = RemotePath::from("/srv/app.conf");
    may_have_run(
        ends(files.upload(source.path(), &to)).await,
        "/srv/app.conf",
    );
}

#[tokio::test]
async fn what_only_reads_the_files_says_that_the_server_did_not_answer() {
    let server = server().await;
    let files = server.open_files().await.expect("the files, by commands");
    server.when("/srv", Reply::Nothing);
    let path = RemotePath::from("/srv");
    let (stat, listed) = tokio::join!(ends(files.stat(&path)), ends(files.list_all(&path)));
    is_unavailable(stat, "stat");
    is_unavailable(listed, "list");
}

/// It started: how long it takes is not for the app to say.
#[tokio::test]
async fn a_slow_change_or_a_slow_listing_is_not_cut() {
    let server = server().await;
    let files = server.open_files().await.expect("the files, by commands");
    server.when("/srv", Reply::SaysLate(""));
    let (one, other) = (RemotePath::from("/srv/one"), RemotePath::from("/srv/other"));
    let folder = RemotePath::from("/srv");
    let (renamed, listed, restarted) = tokio::join!(
        ends(files.rename(&one, &other, true)),
        ends(files.list_all(&folder)),
        async {
            server.when("docker restart", Reply::SaysLate("app\n"));
            server.restart().await
        }
    );
    renamed.expect("renamed");
    listed.expect("listed");
    restarted.expect("restarted");
}

#[tokio::test]
async fn the_search_for_the_sftp_program_and_sudo_end_at_the_limit() {
    for (command, reply) in [
        ("test -x", Reply::Nothing),
        ("test -x", Reply::Starts),
        ("sudo", Reply::Nothing),
    ] {
        let server = self::server().await;
        server.when(command, reply);
        let opened = ends(
            server
                .core
                .open_files_as(&web(), "root", Arc::new(NonInteractive)),
        )
        .await;
        is_unavailable(opened, command);
    }
}

#[tokio::test]
async fn the_list_of_containers_ends_at_the_limit() {
    for reply in [Reply::Nothing, Reply::Starts] {
        let server = self::server().await;
        server.when("docker", reply);
        let listed = server.containers().await;
        assert!(
            matches!(&listed, Err(ContainerError::Unavailable(unreached)) if unanswered(unreached)),
            "{listed:?}"
        );
    }
}

#[tokio::test]
async fn an_action_on_a_container_the_server_does_not_answer_may_have_been_done() {
    let server = server().await;
    server.when("docker restart", Reply::Nothing);
    let restarted = server.restart().await;
    assert!(
        matches!(&restarted, Err(ContainerError::MayHaveRun { name }) if name == "app"),
        "{restarted:?}"
    );
}

#[tokio::test]
async fn installing_a_key_ends_at_the_limit_and_says_whether_it_may_have_been_done() {
    for reply in [Reply::Nothing, Reply::Starts] {
        let server = self::server().await;
        server.when("printf %s", reply);
        is_unavailable(server.install_key().await, "the question about the shell");
    }
    let server = server().await;
    server.when("authorized_keys", Reply::Nothing);
    may_have_run(server.install_key().await, "~/.ssh/authorized_keys");
    server.when("authorized_keys", Reply::SaysLate("added\n"));
    assert!(server.install_key().await.expect("slow, and installed"));
}
