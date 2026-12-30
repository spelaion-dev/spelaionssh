//! The program of the person's network profile (`[before]`, ADR-046), run before its route opens.
//! It must end well before anything connects; one that fails or runs out of time stops the opening
//! and says why, with all it started; it runs once for each route that opens, and never on its
//! own. And the ways around it: an agent, in every way it has to reach a server, never makes it
//! run, also with the route up, and is not told what it is; what it writes is shown and is in no
//! log.
//!
//! Against an SSH server of this file's own, so these tests run everywhere. The stand-in program is
//! this test binary itself, run with an exact filter that runs only [`stand_in_profile`].

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Pty};
use spelaion_transport::{
    AnotherConnection, HostInfo, Interaction, PasswordAnswer, Secret, SecretRequest,
    ToolBeforeConnecting,
};
use spelaionssh_config::{
    AGENTS_FILE, BEFORE_CONNECT_FILE, ClusterKey, ConnectionId, FolderRoot, KubernetesSettings,
    LogFormat, SessionLogSettings, team_folder_root,
};
use spelaionssh_core::agents::{AgentError, AuditLog, CommandLimits, FileLimits};
use spelaionssh_core::approval::Withdrawal;
use spelaionssh_core::files::FilesError;
use spelaionssh_core::forwards::{Forward, ForwardId, ForwardState};
use spelaionssh_core::secrets::{
    Keychain, KeychainError, ProgramFailure, ProgramHow, Programs, SystemKeychain,
};
use spelaionssh_core::tools::{ProgramMissing, ToolId, ToolState};
use spelaionssh_core::{
    BeforeConnectProblem, CheckError, CheckOutcome, CheckPart, Config, ConnectStage,
    ConnectionCheck, ConnectionKey, Core, CoreEvent, FailureKind, KnownHosts, NonInteractive,
    OutputBatch, SessionId, SessionState, Subscription, TerminalSize, ViewGone, ViewSink,
};
use spelaionssh_store::{AuditEntry, AuditOutcome};
use tokio::sync::{Notify, watch};

use passwords::Saved;

const LIMIT: Duration = Duration::from_secs(30);
const SIZE: TerminalSize = TerminalSize {
    cols: 100,
    rows: 24,
};
/// What the program that ends well says; in no log. With no digits, that a time could have.
const SAID: &str = "vpn is up, token ossifrage";

// --- The stand-in program ---------------------------------------------------------------------

/// Run only through a profile's arguments (`stand_in_profile <mode> <out>`), never on its own.
/// All but the last two add a line to `out` once they have run. `fail` ends with status 4; `waits`
/// says in `out`.started that it began, and ends well once `out`.go is there; `slow` starts a
/// `lingers` and sleeps past any limit; `apart` does too, with one that asked to be apart from it;
/// `leaves` starts a `lingers` and ends well, and `leaves_later` a `later`. `talks` writes far more
/// than is kept, on both of its outputs, and ends well; `tells` says in `out`.told where it started
/// and, on Unix, whether it leads a session of its own. A `later` starts a `lingers` apart from it
/// once `out`.go is there; a `lingers` adds to `out`.alive until `out`.stop is there, or half a
/// minute has gone.
#[test]
#[ignore = "the stand-in program of these tests, run by them"]
fn stand_in_profile() {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|arg| arg == "stand_in_profile") else {
        return;
    };
    let (Some(mode), Some(out)) = (args.get(at + 1), args.get(at + 2)) else {
        return;
    };
    let ran = || add(Path::new(out), "ran\n");
    match mode.as_str() {
        "ok" => {
            std::thread::sleep(Duration::from_millis(300));
            println!("{SAID}");
            std::io::stdout().flush().unwrap();
            ran();
        }
        "fail" => {
            ran();
            eprintln!("no route to the vpn");
            std::io::stderr().flush().unwrap();
            std::process::exit(4);
        }
        "waits" => {
            add(&beside(out, "started"), "started\n");
            wait_for(&beside(out, "go"));
            ran();
        }
        "slow" | "apart" => {
            linger(out, mode == "apart");
            ran();
            println!("waiting for the vpn");
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(60));
        }
        "leaves" => {
            linger(out, false);
            ran();
        }
        "leaves_later" => {
            start("later", out, false);
            ran();
        }
        "talks" => {
            let line = [b'x'; 1024];
            for _ in 0..512 {
                std::io::stdout().write_all(&line).unwrap();
                std::io::stderr().write_all(&line).unwrap();
            }
            ran();
        }
        "tells" => {
            let folder = std::env::current_dir().unwrap();
            add(&beside(out, "told"), &format!("{}\n", folder.display()));
            #[cfg(unix)]
            {
                use rustix::process::{getpid, getsid};
                let leads = getsid(None) == Ok(getpid());
                add(
                    &beside(out, "told"),
                    &format!("leads its session: {leads}\n"),
                );
            }
            ran();
        }
        "later" => {
            wait_for(&beside(out, "go"));
            linger(out, true);
        }
        "lingers" => {
            for _ in 0..600 {
                if beside(out, "stop").exists() {
                    break;
                }
                add(&beside(out, "alive"), ".");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        _ => std::process::exit(9),
    }
    std::process::exit(0);
}

fn arguments<'a>(mode: &'a str, out: &'a str) -> [&'a str; 7] {
    [
        "stand_in_profile",
        mode,
        out,
        "--exact",
        "--include-ignored",
        "--quiet",
        "--nocapture",
    ]
}

/// Starts a `lingers`, and waits until it runs.
fn linger(out: &str, apart: bool) {
    start("lingers", out, apart);
    wait_for(&beside(out, "alive"));
}

/// Starts a stand-in that has this program's outputs, as a client started by a script does. One
/// `apart` asks the system not to be stopped with this one, as a service's start does.
// Whether it outlives this one, which never waits for it, is what the tests look at.
#[allow(clippy::zombie_processes)]
fn start(mode: &str, out: &str, apart: bool) {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command.args(arguments(mode, out));
    if apart {
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(windows)]
        {
            const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
            std::os::windows::process::CommandExt::creation_flags(
                &mut command,
                CREATE_BREAKAWAY_FROM_JOB,
            );
        }
    }
    command.spawn().unwrap();
}

fn wait_for(file: &Path) {
    for _ in 0..1500 {
        if file.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("in time: {}", file.display());
}

fn add(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

fn beside(out: impl AsRef<Path>, extension: &str) -> PathBuf {
    out.as_ref().with_extension(extension)
}

/// How many times a program that says so ran.
fn runs(out: &Path) -> usize {
    std::fs::read_to_string(out).map_or(0, |text| text.lines().count())
}

/// How far what it started has got.
fn alive(out: &Path) -> u64 {
    std::fs::metadata(beside(out, "alive")).map_or(0, |found| found.len())
}

async fn until(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(LIMIT, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("in time: {what}"));
}

/// Whether what the program started, which had run, still does.
async fn goes_on(out: &Path) -> bool {
    let before = alive(out);
    assert!(before > 0, "it had started another program");
    tokio::time::sleep(Duration::from_millis(600)).await;
    alive(out) > before
}

/// Waits until what the program started does more than it has: it still runs.
async fn still_runs(out: &Path) {
    let before = alive(out);
    until("what it started goes on", || alive(out) > before).await;
}

// --- The server -------------------------------------------------------------------------------

#[derive(Default)]
struct Seen {
    /// How many times something connected to it, logged in or not.
    connections: AtomicUsize,
    /// Set to close every connection it has.
    cut: watch::Sender<usize>,
    /// How many sessions each of its connections takes; 0 for as many as asked.
    takes: AtomicUsize,
    /// The passwords it was sent.
    passwords: Mutex<Vec<String>>,
}

impl Seen {
    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

/// It accepts any key or password, opens shells that say nothing and streams to anywhere, and has
/// no SFTP.
struct Ssh {
    seen: Arc<Seen>,
    /// The sessions of this connection.
    sessions: usize,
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

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.seen.passwords.lock().unwrap().push(password.into());
        Ok(Auth::Accept)
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _from: &str,
        _from_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let to = (host.to_owned(), u16::try_from(port).unwrap());
        let mut there = tokio::net::TcpStream::connect(to).await?;
        reply.accept().await;
        tokio::spawn(async move {
            let _ = tokio::io::copy_bidirectional(&mut channel.into_stream(), &mut there).await;
        });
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

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let takes = self.seen.takes.load(Ordering::SeqCst);
        // Dropped without an answer, it is refused, as OpenSSH refuses one over its `MaxSessions`.
        if takes == 0 || self.sessions < takes {
            self.sessions += 1;
            reply.accept().await;
        }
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
        session.channel_success(channel)?;
        session.data(channel, b"welcome\r\n".to_vec())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        _command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        session.exit_status_request(channel, 0)?;
        session.close(channel)
    }
}

// --- The person's folder ----------------------------------------------------------------------

struct Fixture {
    core: Core,
    seen: Arc<Seen>,
    dir: spelaionssh_testing::Folder,
    port: u16,
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

/// The person's profile `name`, of a program alone: the stand-in in `mode`.
fn write_profile(root: &Path, name: &str, mode: &str, time_limit: u32) {
    let out = root.join(format!("{name}.txt")).display().to_string();
    let args: Vec<String> = arguments(mode, &out)
        .iter()
        .map(|arg| format!("'{arg}'"))
        .collect();
    write(
        root,
        &format!("tunnels/{name}.toml"),
        &format!(
            "schema_version = 1\n[before]\nprogram = '{}'\nargs = [{}]\ntimeout = {time_limit}\n",
            std::env::current_exe().unwrap().display(),
            args.join(", ")
        ),
    );
}

/// The person's only tool, `name`: the stand-in in `mode`.
fn write_tool(root: &Path, name: &str, mode: &str, out: &Path, extra: &str) {
    let args: Vec<String> = arguments(mode, &out.display().to_string())
        .iter()
        .map(|arg| format!("'{arg}'"))
        .collect();
    write(
        root,
        "ssh/tools.toml",
        &format!(
            "schema_version = 1\n\n[[tool]]\nname = \"{name}\"\nprogram = '{}'\nargs = [{}]\n{extra}",
            program(),
            args.join(", ")
        ),
    );
}

/// The person's servers `web` and `web2`, both through their profile `vpn`, on one SSH server.
async fn fixture(mode: &str, time_limit: u32) -> Fixture {
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        ..Default::default()
    });
    let seen = Arc::new(Seen::default());
    let server = seen.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            server.connections.fetch_add(1, Ordering::SeqCst);
            let config = config.clone();
            let mut cut = server.cut.subscribe();
            let ssh = Ssh {
                seen: server.clone(),
                sessions: 0,
            };
            tokio::spawn(async move {
                let serving = async {
                    if let Ok(session) = russh::server::run_stream(config, socket, ssh).await {
                        let handle = session.handle();
                        tokio::select! {
                            _ = session => {}
                            _ = cut.changed() => {
                                let _ = handle
                                    .disconnect(
                                        russh::Disconnect::ByApplication,
                                        String::new(),
                                        String::new(),
                                    )
                                    .await;
                            }
                        }
                    }
                };
                serving.await;
            });
        }
    });

    let dir = spelaionssh_testing::folder();
    let root = dir.path();
    let identity = root.join("id_ed25519");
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
    write_profile(root, "vpn", mode, time_limit);
    for id in ["web", "web2"] {
        write_server(root, id, port, "tunnel = \"vpn\"\n[session]\nlog = true\n");
    }
    let public = host_key.public_key().to_openssh().unwrap();
    let public: Vec<&str> = public.split_whitespace().take(2).collect();
    std::fs::write(
        root.join("known_hosts"),
        format!("[127.0.0.1]:{port} {}\n", public.join(" ")),
    )
    .unwrap();
    Fixture {
        core: core(root),
        seen,
        port,
        dir,
    }
}

/// A server's file: the test's own SSH server, logged in to with the key of `personal`.
fn server(personal: &Path, port: u16, extra: &str) -> String {
    format!(
        "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\n\
         auth = [\"key\"]\nidentity_file = '{}'\n{extra}",
        personal.join("id_ed25519").display()
    )
}

fn write_server(root: &Path, id: &str, port: u16, extra: &str) {
    write(
        root,
        &format!("servers/{id}.toml"),
        &server(root, port, extra),
    );
}

/// One the explorer opens a single connection to, whose login is the vault's password.
fn write_vaulted(root: &Path, port: u16, extra: &str) {
    let server = server(root, port, &format!("{FROM_THE_VAULT}{extra}{ONLY_SFTP}"));
    write(
        root,
        "servers/vaulted.toml",
        &server.replace("auth = [\"key\"]", "auth = [\"password\"]"),
    );
}

/// A hop that a profile's file ends with, logged in to as `u` with `password`.
fn hop(port: u16, password: &str) -> String {
    format!(
        "[[hops]]\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\nauth = [\"password\"]\n\
         {password}"
    )
}

/// A Telnet device through the profile `vpn`.
fn write_device(root: &Path, port: u16, extra: &str) {
    write(
        root,
        "servers/device.toml",
        &format!(
            "schema_version = 1\nprotocol = \"telnet\"\nhost = \"127.0.0.1\"\nport = {port}\n\
             tunnel = \"vpn\"\n{extra}"
        ),
    );
}

/// Makes `file` log in as another user than `u`: it is another server's then.
fn change_user(file: &Path) {
    let text = std::fs::read_to_string(file).unwrap();
    let changed = text.replace("user = \"u\"", "user = \"another\"");
    assert_ne!(changed, text);
    std::fs::write(file, changed).unwrap();
}

/// The explorer tries nothing else with a server that has no SFTP.
const ONLY_SFTP: &str = "[files]\nprotocol = \"sftp\"\n";

fn core(root: &Path) -> Core {
    core_with(root, &[], Arc::new(SystemKeychain), Arc::new(NoPrograms))
}

fn core_with(
    root: &Path,
    folders: &[FolderRoot],
    keychain: Arc<dyn Keychain>,
    programs: Arc<dyn Programs>,
) -> Core {
    let logs = SessionLogSettings {
        every_session: false,
        directory: root.join("logs").display().to_string(),
        file_name: "{name}.log".into(),
        format: LogFormat::Text,
    };
    Core::with_secrets(
        Config::load(root, folders).with_session_log(logs),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: root.join("known_hosts"),
        },
        keychain,
        programs,
    )
}

struct NoPrograms;

impl Programs for NoPrograms {
    fn run(&self, program: &str, _: &[&str]) -> Result<Secret, ProgramFailure> {
        panic!("{program} was run");
    }
    fn run_shell(&self, command: &str) -> Result<Secret, ProgramFailure> {
        panic!("{command} was run");
    }
}

/// What the person opens a route with.
#[derive(Debug, Clone, Copy)]
enum Way {
    Session,
    Forward,
    Explorer,
    Test,
}

impl Way {
    const ALL: [Self; 4] = [Self::Session, Self::Forward, Self::Explorer, Self::Test];
}

fn a_forward() -> Forward {
    Forward::Local {
        port: 0,
        to_host: "127.0.0.1".into(),
        to_port: 7777,
    }
}

impl Fixture {
    fn out(&self) -> PathBuf {
        self.dir.path().join("vpn.txt")
    }

    fn runs(&self) -> usize {
        runs(&self.out())
    }

    /// Closes every connection of the server, and waits until a session is lost for it.
    async fn cut(&self) {
        self.seen.cut.send_modify(|cuts| *cuts += 1);
        until("the session is lost", || {
            self.core
                .sessions()
                .iter()
                .any(|summary| matches!(summary.state, SessionState::Disconnected { .. }))
        })
        .await;
    }

    /// Opens `id`, and follows it until it is connected or failed.
    async fn open(&self, id: &str) -> Went {
        self.open_asking(id, Arc::new(NonInteractive)).await
    }

    async fn open_asking(&self, id: &str, ui: Arc<dyn Interaction>) -> Went {
        let mut events = self.core.subscribe();
        let session = self
            .core
            .open(&key(id), SIZE, ui)
            .await
            .expect("it resolves");
        self.follow(session, &mut events, true).await
    }

    async fn follow(
        &self,
        session: SessionId,
        events: &mut Subscription<CoreEvent>,
        with_first: bool,
    ) -> Went {
        let first = self
            .core
            .sessions()
            .into_iter()
            .find(|summary| summary.session == session)
            .expect("listed")
            .state;
        let shown = Arc::new(Mutex::new(Vec::new()));
        self.core
            .attach(session, Arc::new(Screen(shown.clone())))
            .expect("the session exists");
        let mut went = Went {
            session,
            states: if with_first { vec![first] } else { Vec::new() },
            log: String::new(),
            runs_when_it_moved_on: None,
            shown,
        };
        tokio::time::timeout(LIMIT, async {
            loop {
                match events.recv().await.expect("the core lives") {
                    CoreEvent::SessionLog { session: id, line } if id == session => {
                        went.log.push_str(&line.text);
                        went.log.push('\n');
                    }
                    CoreEvent::SessionChanged { session: id, state } if id == session => {
                        let running = matches!(
                            &state,
                            SessionState::Connecting {
                                stage: ConnectStage::ProfileProgram { .. }
                            }
                        );
                        if !running && went.runs_when_it_moved_on.is_none() {
                            went.runs_when_it_moved_on = Some(self.runs());
                        }
                        went.states.push(state.clone());
                        if matches!(state, SessionState::Connected | SessionState::Failed { .. }) {
                            return;
                        }
                    }
                    _ => {}
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("in time; went {:?}", went.states));
        went
    }

    /// Opens a route to `id` in `way`, and nothing stops it.
    async fn opens(&self, id: &str, way: Way) {
        match way {
            Way::Session => self.open(id).await.connected(),
            Way::Forward => {
                let (_, state) = self.forward(id).await;
                assert!(matches!(state, ForwardState::Listening { .. }), "{state:?}");
            }
            // The server has no SFTP, nor anything to browse with instead: it was reached.
            Way::Explorer => {
                let opened = self
                    .core
                    .open_files(&key(id), Arc::new(NonInteractive))
                    .await;
                if let Err(FilesError::Unavailable(unreached)) = opened {
                    panic!("{unreached}");
                }
            }
            Way::Test => {
                let check = self
                    .core
                    .check_connection(&key(id), Arc::new(NonInteractive))
                    .await
                    .unwrap();
                assert!(check.passed(), "{check:?}");
            }
        }
        assert!(self.seen.connections() > 0, "{way:?}");
    }

    async fn forward(&self, id: &str) -> (ForwardId, ForwardState) {
        let id = self
            .core
            .open_forward(&key(id), a_forward(), Arc::new(NonInteractive))
            .await
            .expect("started");
        until("the forward is settled", || {
            matches!(
                self.core.forwards().state(id),
                Some(ForwardState::Listening { .. } | ForwardState::Failed { .. })
            )
        })
        .await;
        (id, self.core.forwards().state(id).unwrap())
    }

    async fn tool_ended(&self, id: ToolId) -> ToolState {
        until("the tool ended", || {
            matches!(
                self.core.tools().state(id),
                Some(ToolState::Ended { .. } | ToolState::Failed { .. })
            )
        })
        .await;
        self.core.tools().state(id).unwrap()
    }
}

struct Screen(Arc<Mutex<Vec<u8>>>);

impl ViewSink for Screen {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        self.0.lock().unwrap().extend(batch.bytes);
        Ok(())
    }
    fn state(&self, _: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
    fn screen(&self, _: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
}

/// How a session went.
struct Went {
    session: SessionId,
    states: Vec<SessionState>,
    /// What its connection log says.
    log: String,
    /// How many times the program had ended when the session moved on.
    runs_when_it_moved_on: Option<usize>,
    shown: Arc<Mutex<Vec<u8>>>,
}

impl Went {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.shown.lock().unwrap()).into_owned()
    }

    async fn shows(&self, text: &str) {
        until(&format!("the terminal shows {text:?}"), || {
            self.text().contains(text)
        })
        .await;
    }

    fn connected(&self) {
        assert_eq!(
            self.states.last(),
            Some(&SessionState::Connected),
            "{:?}",
            self.states
        );
    }

    /// Why its profile's program stopped it, and the sentence it was stopped with.
    fn stopped(&self) -> (BeforeConnectProblem, String) {
        let Some(SessionState::Failed { failure }) = self.states.last() else {
            panic!("not failed: {:?}", self.states);
        };
        assert_eq!(failure.stage, running(), "where it stopped");
        let problem = the_programs(&failure.kind);
        (problem, failure.message.to_string())
    }
}

fn program() -> String {
    std::env::current_exe().unwrap().display().to_string()
}

fn running() -> ConnectStage {
    ConnectStage::ProfileProgram {
        profile: "vpn".into(),
        program: program(),
    }
}

/// Why the program of `vpn` stopped something, from its kind.
fn the_programs(kind: &FailureKind) -> BeforeConnectProblem {
    let FailureKind::ProfileProgram {
        profile,
        program: named,
        problem,
    } = kind
    else {
        panic!("another failure: {kind:?}");
    };
    assert_eq!((profile.as_str(), named), ("vpn", &program()));
    problem.clone()
}

// --- What it does -----------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_session_opens_only_once_its_profiles_program_ended_well() {
    let fixture = fixture("ok", 30).await;
    let went = fixture.open("web").await;
    went.connected();
    assert!(
        went.states
            .contains(&SessionState::Connecting { stage: running() }),
        "it says that it runs: {:?}",
        went.states
    );
    assert_eq!(
        went.runs_when_it_moved_on,
        Some(1),
        "nothing went on before it ended: {:?}",
        went.states
    );
    assert_eq!((fixture.runs(), fixture.seen.connections()), (1, 1));
    went.shows(SAID).await;
    went.shows("welcome").await;

    // Shown, and in no log: neither the connection's nor the session's file.
    fixture.core.close(went.session);
    let file = fixture.dir.path().join("logs").join("web.log");
    until("the session's log", || {
        std::fs::read_to_string(&file).is_ok_and(|text| text.contains("welcome"))
    })
    .await;
    let logged = std::fs::read_to_string(&file).unwrap();
    assert!(!logged.contains("ossifrage"), "{logged}");
    assert!(
        !went.log.is_empty() && !went.log.contains("ossifrage"),
        "{}",
        went.log
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_one_stops_the_session_and_says_why() {
    let fixture = fixture("fail", 30).await;
    let went = fixture.open("web").await;
    let (problem, message) = went.stopped();
    assert_eq!(problem, BeforeConnectProblem::Exited { code: 4 });
    assert!(
        message.contains("exit status 4") && message.contains("`vpn`"),
        "{message}"
    );
    went.shows("no route to the vpn").await;
    assert!(!went.log.contains("no route to the vpn"), "{}", went.log);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(fixture.seen.connections(), 0, "nothing connected");
    assert_eq!(fixture.runs(), 1, "and nothing ran it again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_one_is_stopped_at_its_limit_with_all_it_started() {
    let fixture = fixture("slow", 3).await;
    let asked = Instant::now();
    let went = fixture.open("web").await;
    let took = asked.elapsed();
    let (problem, message) = went.stopped();
    assert_eq!(problem, BeforeConnectProblem::TimedOut { seconds: 3 });
    assert!(message.contains("3 s"), "{message}");
    assert!(
        (Duration::from_secs(3)..Duration::from_secs(12)).contains(&took),
        "at its limit, not {took:?} later"
    );
    went.shows("waiting for the vpn").await;
    assert!(!goes_on(&fixture.out()).await, "which was stopped with it");
    assert_eq!(fixture.seen.connections(), 0);
}

/// One that the program set apart from itself on purpose, as `setsid` or a Windows program that
/// leaves its job does, is started and goes on; and nobody is told that all of it was stopped. The
/// same for the server's own tool that runs before connecting.
#[tokio::test(flavor = "multi_thread")]
async fn what_it_set_apart_goes_on_and_is_not_said_to_be_stopped() {
    let fixture = fixture("apart", 3).await;
    let went = fixture.open("web").await;
    let (problem, message) = went.stopped();
    assert_eq!(problem, BeforeConnectProblem::TimedOut { seconds: 3 });
    assert!(message.contains("may still be running"), "{message}");
    still_runs(&fixture.out()).await;
    std::fs::write(beside(fixture.out(), "stop"), "").unwrap();

    let root = fixture.dir.path();
    let out = root.join("tool.txt");
    write_tool(root, "client", "apart", &out, "time_limit = 3\n");
    write_server(
        root,
        "tooled",
        fixture.port,
        "before_connect = \"client\"\n",
    );
    let fixture = Fixture {
        core: core(root),
        ..fixture
    };
    let went = fixture.open("tooled").await;
    let Some(SessionState::Failed { failure }) = went.states.last() else {
        panic!("not failed: {:?}", went.states);
    };
    assert_eq!(
        failure.kind,
        FailureKind::BeforeConnect {
            tool: "client".into(),
            problem: BeforeConnectProblem::TimedOut { seconds: 3 },
        }
    );
    assert!(
        failure.message.contains("may still be running"),
        "{}",
        failure.message
    );
    still_runs(&out).await;
    std::fs::write(beside(&out, "stop"), "").unwrap();
    assert_eq!(fixture.seen.connections(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_session_stops_it_with_all_it_started() {
    let fixture = fixture("slow", 600).await;
    let session = fixture
        .core
        .open(&key("web"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("it resolves");
    until("it started another program", || alive(&fixture.out()) > 0).await;
    fixture.core.close(session);
    until("the session is gone", || fixture.core.sessions().is_empty()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!goes_on(&fixture.out()).await, "nothing of it is left");
    assert_eq!(fixture.seen.connections(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_one_that_ended_left_running_stays() {
    let fixture = fixture("leaves", 30).await;
    let went = fixture.open("web").await;
    went.connected();
    still_runs(&fixture.out()).await;
    fixture.core.close(went.session);
    std::fs::write(beside(fixture.out(), "stop"), "").unwrap();
}

/// What it left is as free as if nothing had held it: it starts others apart from itself later.
#[tokio::test(flavor = "multi_thread")]
async fn what_it_left_running_may_set_another_apart_later() {
    let fixture = fixture("leaves_later", 30).await;
    fixture.open("web").await.connected();
    std::fs::write(beside(fixture.out(), "go"), "").unwrap();
    until("the other one runs", || alive(&fixture.out()) > 0).await;
    std::fs::write(beside(fixture.out(), "stop"), "").unwrap();
}

/// One that writes far more than is kept is read to its end: it would wait for ever for somebody to
/// read it, and run out of time.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_writes_more_than_is_kept_ends_well() {
    let fixture = fixture("talks", 30).await;
    let went = fixture.open("web").await;
    went.connected();
    went.shows("[only the first 64 KiB of its output are shown]")
        .await;
    assert_eq!(fixture.runs(), 1);
}

/// It starts in the person's home folder, never where the app was started. On Unix it has no
/// terminal either, not even the one the app was started from: a `sudo` that would ask there for a
/// password ends at once.
#[tokio::test(flavor = "multi_thread")]
async fn it_starts_in_the_persons_folder_and_with_no_terminal() {
    let fixture = fixture("tells", 30).await;
    fixture.open("web").await.connected();
    let told = std::fs::read_to_string(beside(fixture.out(), "told")).unwrap();
    let mut told = told.lines();
    let folder = Path::new(told.next().unwrap()).canonicalize().unwrap();
    let home = std::env::home_dir().unwrap().canonicalize().unwrap();
    assert_eq!(folder, home);
    assert_ne!(
        folder,
        std::env::current_dir().unwrap().canonicalize().unwrap()
    );
    if cfg!(unix) {
        assert_eq!(told.next(), Some("leads its session: true"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_is_not_on_this_machine_stops_the_session() {
    let fixture = fixture("ok", 30).await;
    write(
        fixture.dir.path(),
        "tunnels/vpn.toml",
        "schema_version = 1\n[before]\nprogram = \"no-such-vpn\"\n",
    );
    let core = core(fixture.dir.path());
    let check = core
        .check_profile("vpn", Arc::new(NonInteractive))
        .await
        .unwrap();
    let [step] = check.steps.as_slice() else {
        panic!("{check:?}");
    };
    let CheckOutcome::Failed { kind, .. } = &step.outcome else {
        panic!("{check:?}");
    };
    assert_eq!(
        *kind,
        FailureKind::ProfileProgram {
            profile: "vpn".into(),
            program: "no-such-vpn".into(),
            problem: BeforeConnectProblem::ProgramMissing {
                missing: ProgramMissing::NotOnPath {
                    program: "no-such-vpn".into()
                }
            },
        }
    );
}

// --- Once for each route ----------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_route_already_open_does_not_run_it_again() {
    let fixture = fixture("ok", 30).await;
    let (forward, state) = fixture.forward("web").await;
    assert!(matches!(state, ForwardState::Listening { .. }), "{state:?}");
    assert_eq!((fixture.runs(), fixture.seen.connections()), (1, 1));

    let went = fixture.open("web").await;
    went.connected();
    assert!(
        !went
            .states
            .contains(&SessionState::Connecting { stage: running() }),
        "{:?}",
        went.states
    );
    let another = fixture.open("web").await;
    another.connected();
    assert_eq!((fixture.runs(), fixture.seen.connections()), (1, 1));

    // Everything on it gone, the route is closed: the next one runs it again.
    fixture.core.close(went.session);
    fixture.core.close(another.session);
    fixture.core.forwards().stop(forward);
    tokio::time::sleep(Duration::from_secs(1)).await;
    fixture.open("web").await.connected();
    assert_eq!((fixture.runs(), fixture.seen.connections()), (2, 2));
}

/// Says yes to a second connection.
struct Another(AtomicUsize);

#[async_trait]
impl Interaction for Another {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("its key is known: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        panic!("it logs in with a key: {request:?}");
    }

    async fn confirm_another_connection(&self, _request: &AnotherConnection) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        true
    }
}

/// A server whose connection is full gets a second one once the person says so. The route is up,
/// so the program does not run for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_connection_of_an_open_route_does_not_run_it() {
    let fixture = fixture("ok", 30).await;
    fixture.seen.takes.store(1, Ordering::SeqCst);
    fixture.open("web").await.connected();
    let person = Arc::new(Another(AtomicUsize::new(0)));
    fixture.open_asking("web", person.clone()).await.connected();
    assert_eq!(person.0.load(Ordering::SeqCst), 1, "it was asked");
    assert_eq!((fixture.runs(), fixture.seen.connections()), (1, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_connection_never_runs_it_on_its_own() {
    let fixture = fixture("ok", 30).await;
    let went = fixture.open("web").await;
    went.connected();
    let mut events = fixture.core.subscribe();
    fixture.cut().await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!((fixture.runs(), fixture.seen.connections()), (1, 1));

    // The person connects again: a new route.
    fixture
        .core
        .reconnect(went.session, Arc::new(NonInteractive))
        .expect("it resolves");
    let again = fixture.follow(went.session, &mut events, false).await;
    again.connected();
    assert_eq!((fixture.runs(), fixture.seen.connections()), (2, 2));
}

/// Thirty servers behind a VPN opened together start it once, and all of them go on with its
/// result.
#[tokio::test(flavor = "multi_thread")]
async fn thirty_servers_opened_together_run_it_once() {
    const SERVERS: usize = 30;
    let fixture = fixture("waits", 30).await;
    let root = fixture.dir.path();
    for number in 0..SERVERS {
        write_server(
            root,
            &format!("many{number}"),
            fixture.port,
            "tunnel = \"vpn\"\n",
        );
    }
    let core = core(root);
    for number in 0..SERVERS {
        let core = core.clone();
        tokio::spawn(async move {
            let server = key(&format!("many{number}"));
            core.open_forward(&server, a_forward(), Arc::new(NonInteractive))
                .await
        });
    }
    until("all of them wait for it", || {
        core.forwards().list().len() == SERVERS && beside(fixture.out(), "started").exists()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    std::fs::write(beside(fixture.out(), "go"), "").unwrap();
    until("all of them listen", || {
        core.forwards()
            .list()
            .iter()
            .all(|forward| matches!(forward.state, ForwardState::Listening { .. }))
    })
    .await;
    assert_eq!(fixture.seen.connections(), SERVERS);
    assert_eq!(runs(&beside(fixture.out(), "started")), 1);
}

/// With the VPN down nobody waits for its limit twice: who asks while it runs, for another server
/// or for the same one, fails with it. Who asks once it has ended runs it again.
#[tokio::test(flavor = "multi_thread")]
async fn who_asks_while_it_runs_waits_for_no_other_run() {
    let fixture = fixture("slow", 3).await;
    let later = |id: &'static str| async {
        until("it runs", || alive(&fixture.out()) > 0).await;
        fixture.open(id).await
    };
    let (first, another, same) = tokio::join!(fixture.open("web"), later("web2"), later("web"));
    for went in [first, another, same] {
        assert_eq!(
            went.stopped().0,
            BeforeConnectProblem::TimedOut { seconds: 3 }
        );
        went.shows("waiting for the vpn").await;
    }
    assert_eq!(fixture.runs(), 1);

    fixture.open("web").await.stopped();
    assert_eq!((fixture.runs(), fixture.seen.connections()), (2, 0));
}

/// Who runs it for the others may give up: the next one that waits runs it.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_gives_up_leaves_its_turn_to_who_waits() {
    let fixture = fixture("waits", 30).await;
    let started = beside(fixture.out(), "started");
    let first = fixture
        .core
        .open(&key("web"), SIZE, Arc::new(NonInteractive))
        .await
        .expect("it resolves");
    until("it runs", || started.exists()).await;
    let give_up = async {
        // Time for the other to wait for the first one's run.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(runs(&started), 1);
        fixture.core.close(first);
        until("who waited runs it", || runs(&started) == 2).await;
        std::fs::write(beside(fixture.out(), "go"), "").unwrap();
    };
    let ((_, state), ()) = tokio::join!(fixture.forward("web2"), give_up);
    assert!(matches!(state, ForwardState::Listening { .. }), "{state:?}");
    assert_eq!(fixture.runs(), 1, "the first one's was stopped");
}

/// The server's own tool ends before the profile's program runs, since it may be what the program
/// needs: a run that ended meanwhile, for another server, does not serve it.
#[tokio::test(flavor = "multi_thread")]
async fn the_program_runs_after_the_servers_own_tool() {
    for way in Way::ALL {
        let fixture = fixture("ok", 30).await;
        let root = fixture.dir.path();
        let tool = root.join("tool.txt");
        write_tool(root, "client", "waits", &tool, "");
        write_server(
            root,
            "tooled",
            fixture.port,
            &format!("tunnel = \"vpn\"\nbefore_connect = \"client\"\n{ONLY_SFTP}"),
        );
        let fixture = Fixture {
            core: core(root),
            ..fixture
        };
        let meanwhile = async {
            until("the tool runs", || beside(&tool, "started").exists()).await;
            fixture.open("web").await.connected();
            assert_eq!(fixture.runs(), 1, "{way:?}: only for the other one");
            std::fs::write(beside(&tool, "go"), "").unwrap();
        };
        tokio::join!(fixture.opens("tooled", way), meanwhile);
        assert_eq!((runs(&tool), fixture.runs()), (1, 2), "{way:?}");
    }
}

// --- The passwords of its route ---------------------------------------------------------------

/// A vault that gives passwords only once what brings its network up has run, each `needs`. It says
/// so on its error output until then.
struct Vault {
    needs: Vec<PathBuf>,
    asked: AtomicUsize,
}

impl Vault {
    fn behind(needs: &[PathBuf]) -> Arc<Self> {
        Arc::new(Self {
            needs: needs.to_vec(),
            asked: AtomicUsize::new(0),
        })
    }
}

impl Programs for Vault {
    fn run(&self, program: &str, _: &[&str]) -> Result<Secret, ProgramFailure> {
        panic!("{program} was run");
    }
    fn run_shell(&self, command: &str) -> Result<Secret, ProgramFailure> {
        assert_eq!(command, "vault web");
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.needs.iter().all(|file| file.exists()) {
            return Ok(Secret::new("open sesame"));
        }
        Err(ProgramFailure {
            error_output: Some("no route to the vault".into()),
            ..ProgramFailure::new(ProgramHow::NoSecret)
        })
    }
}

const FROM_THE_VAULT: &str = "password = { secret = \"cmd:vault web\" }\n";

/// A password that a command gives (`cmd:`, `op://`) may need the VPN too: it is read once what
/// runs before connecting has ended well, in every way to open a route.
#[tokio::test(flavor = "multi_thread")]
async fn a_password_is_read_after_what_runs_before_connecting() {
    for way in Way::ALL {
        for (program, tool) in [(true, false), (false, true), (true, true)] {
            let fixture = fixture("ok", 30).await;
            let root = fixture.dir.path();
            let tools = root.join("tool.txt");
            write_tool(root, "client", "ok", &tools, "");
            let (mut server, mut needs) = (String::new(), Vec::new());
            if program {
                server += "tunnel = \"vpn\"\n";
                needs.push(fixture.out());
            }
            if tool {
                server += "before_connect = \"client\"\n";
                needs.push(tools);
            }
            write_vaulted(root, fixture.port, &server);
            let vault = Vault::behind(&needs);
            let fixture = Fixture {
                core: core_with(root, &[], Arc::new(SystemKeychain), vault.clone()),
                ..fixture
            };
            fixture.opens("vaulted", way).await;
            assert_eq!(
                vault.asked.load(Ordering::SeqCst),
                1,
                "{way:?}, {program}, {tool}"
            );
        }
    }
}

/// The same for the password of a hop of the profile, in what opens a route of its own: a Telnet
/// device's session, an external tool and the profile's test.
#[tokio::test(flavor = "multi_thread")]
async fn a_hops_password_is_read_after_the_profiles_program() {
    for way in ["telnet", "tool", "profile"] {
        let fixture = fixture("ok", 30).await;
        let root = fixture.dir.path();
        let viewer = root.join("viewer.txt");
        write_tool(root, "viewer", "ok", &viewer, "");
        add(
            &root.join("tunnels").join("vpn.toml"),
            &hop(fixture.port, FROM_THE_VAULT),
        );
        let tools = "[[tools]]\nname = \"viewer\"\nport = 5900\n";
        write_device(root, fixture.port, tools);
        let vault = Vault::behind(&[fixture.out()]);
        let fixture = Fixture {
            core: core_with(root, &[], Arc::new(SystemKeychain), vault.clone()),
            ..fixture
        };
        match way {
            "telnet" => fixture.open("device").await.connected(),
            "tool" => {
                let id = fixture
                    .core
                    .start_tool(&key("device"), "viewer", Arc::new(NonInteractive))
                    .await
                    .expect("started");
                let state = fixture.tool_ended(id).await;
                assert_eq!(state, ToolState::Ended { code: Some(0) });
                assert_eq!(runs(&viewer), 1);
            }
            _ => {
                let check = fixture
                    .core
                    .check_profile("vpn", Arc::new(NonInteractive))
                    .await
                    .unwrap();
                assert!(check.passed(), "{check:?}");
                assert_eq!(check.steps.len(), 2);
            }
        }
        assert_eq!(vault.asked.load(Ordering::SeqCst), 1, "{way}");
        assert_eq!(fixture.runs(), 1, "{way}");
    }
}

/// One that is still not read says so as it does for a server that runs nothing first, and nothing
/// connects. What its command wrote is for the person, and in no `Debug`.
#[tokio::test(flavor = "multi_thread")]
async fn a_password_not_read_after_it_stops_the_opening() {
    let fixture = fixture("ok", 30).await;
    let root = fixture.dir.path();
    write_vaulted(root, fixture.port, "tunnel = \"vpn\"\n");
    let vault = Vault::behind(&[root.join("never")]);
    let fixture = Fixture {
        core: core_with(root, &[], Arc::new(SystemKeychain), vault),
        ..fixture
    };
    const WHY: &str = "no route to the vault";
    let hidden = |shown: String| assert!(!shown.contains(WHY), "{shown}");

    let went = fixture.open("vaulted").await;
    let Some(SessionState::Failed { failure }) = went.states.last() else {
        panic!("not failed: {:?}", went.states);
    };
    assert!(
        matches!(failure.kind, FailureKind::Secrets { .. }),
        "{failure:?}"
    );
    assert_ne!(failure.stage, running(), "the program had ended");
    assert!(failure.message.contains(WHY), "{}", failure.message);
    hidden(format!("{:?}", went.states));
    assert_eq!(fixture.runs(), 1);

    let Err(FilesError::Unavailable(unreached)) = fixture
        .core
        .open_files(&key("vaulted"), Arc::new(NonInteractive))
        .await
    else {
        panic!("the explorer does not open");
    };
    assert!(
        matches!(unreached.kind(), FailureKind::Secrets { .. }),
        "{unreached:?}"
    );
    assert!(unreached.to_string().contains(WHY), "{unreached}");
    hidden(format!("{unreached:?}"));

    let (_, state) = fixture.forward("vaulted").await;
    let ForwardState::Failed { message } = &state else {
        panic!("{state:?}");
    };
    assert!(message.contains(WHY), "{message}");
    hidden(format!("{state:?}"));

    let error = fixture
        .core
        .check_connection(&key("vaulted"), Arc::new(NonInteractive))
        .await
        .expect_err("not tested");
    assert!(matches!(error, CheckError::Secrets(_)), "{error:?}");
    assert_eq!((fixture.runs(), fixture.seen.connections()), (4, 0));
}

/// The test of a profile alone says which password was not read, and not what its command wrote.
#[tokio::test(flavor = "multi_thread")]
async fn a_profiles_test_does_not_say_what_a_password_command_wrote() {
    let fixture = fixture("ok", 30).await;
    let root = fixture.dir.path();
    add(
        &root.join("tunnels").join("vpn.toml"),
        &hop(fixture.port, FROM_THE_VAULT),
    );
    let vault = Vault::behind(&[root.join("never")]);
    let core = core_with(root, &[], Arc::new(SystemKeychain), vault.clone());
    let error = core
        .check_profile("vpn", Arc::new(NonInteractive))
        .await
        .expect_err("not tested");
    let CheckError::Secrets(why) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(vault.asked.load(Ordering::SeqCst), 1);
    let said = format!("{error} {error:?} {}", &*why.for_person());
    assert!(!said.contains("no route to the vault"), "{said}");
}

/// The explorer as another user connects more than once until it opens: the password is asked for
/// once all the same, since what gives it may ask the person each time.
#[tokio::test(flavor = "multi_thread")]
async fn a_password_is_read_once_for_all_the_connections_of_an_opening() {
    let fixture = fixture("ok", 30).await;
    let root = fixture.dir.path();
    write_vaulted(root, fixture.port, "tunnel = \"vpn\"\n");
    let vault = Vault::behind(&[fixture.out()]);
    let core = core_with(root, &[], Arc::new(SystemKeychain), vault.clone());
    let opened = core
        .open_files_as(&key("vaulted"), "other", Arc::new(NonInteractive))
        .await;
    // The server's `sudo` ends at once.
    assert!(matches!(opened, Err(FilesError::Failed { .. })));
    assert!(
        fixture.seen.connections() > 1,
        "it connected more than once"
    );
    assert_eq!(vault.asked.load(Ordering::SeqCst), 1);
}

/// Everything that reads the password of a hop of the profile `vpn` once its program has ended.
#[derive(Debug, Clone, Copy)]
enum Opens {
    Session,
    Forward,
    Explorer,
    Test,
    TestOfTheProfile,
    Telnet,
}

impl Fixture {
    /// Does it, until it opened or failed.
    async fn tries(&self, opens: Opens) {
        let (web, nobody) = (key("web"), Arc::new(NonInteractive));
        match opens {
            Opens::Session => drop(self.open("web").await),
            Opens::Telnet => drop(self.open("device").await),
            Opens::Forward => drop(self.forward("web").await),
            Opens::Explorer => drop(self.core.open_files(&web, nobody).await),
            Opens::Test => drop(self.core.check_connection(&web, nobody).await.unwrap()),
            Opens::TestOfTheProfile => drop(self.core.check_profile("vpn", nobody).await.unwrap()),
        }
    }
}

/// The program may take minutes. A hop that the person makes another meanwhile, whose password they
/// save too, is not the one that is connected to: it is never sent the new one's password.
#[tokio::test(flavor = "multi_thread")]
async fn a_hop_never_gets_the_password_of_the_one_that_took_its_place_meanwhile() {
    for opens in [
        Opens::Session,
        Opens::Forward,
        Opens::Explorer,
        Opens::Test,
        Opens::TestOfTheProfile,
        Opens::Telnet,
    ] {
        for changed in [false, true] {
            let fixture = fixture("waits", 30).await;
            let root = fixture.dir.path();
            let profile = root.join("tunnels").join("vpn.toml");
            let saved = "password = { secret = \"keychain:hop\" }\n";
            add(&profile, &hop(fixture.port, saved));
            write_device(root, fixture.port, "");
            let keychain = Arc::new(Memory::default());
            let holds = |password: &str| {
                *keychain.0.lock().unwrap() = vec![("hop".to_owned(), password.to_owned())];
            };
            holds("the first one's");
            let fixture = Fixture {
                core: core_with(root, &[], keychain.clone(), Arc::new(NoPrograms)),
                ..fixture
            };
            let meanwhile = async {
                let started = beside(fixture.out(), "started");
                until("the program runs", || started.exists()).await;
                if changed {
                    change_user(&profile);
                    holds("the other's");
                }
                std::fs::write(beside(fixture.out(), "go"), "").unwrap();
            };
            tokio::join!(fixture.tries(opens), meanwhile);
            let sent = fixture.seen.passwords.lock().unwrap().clone();
            if changed {
                assert!(sent.is_empty(), "{opens:?}: {sent:?}");
            } else {
                assert!(!sent.is_empty(), "{opens:?}");
                assert!(sent.iter().all(|sent| sent == "the first one's"));
            }
        }
    }
}

/// A keychain in memory, with nothing in it.
#[derive(Default)]
struct Memory(Mutex<Vec<(String, String)>>);

impl Keychain for Memory {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        let entries = self.0.lock().unwrap();
        let found = entries.iter().find(|(name, _)| name == entry);
        Ok(found.map(|(_, value)| Secret::new(value.clone())))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        let kept = (entry.to_owned(), secret.expose().to_owned());
        self.0.lock().unwrap().push(kept);
        Ok(())
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        panic!("nothing is deleted");
    }
}

/// Types a password, and asks for it to be remembered; the server's file, if there is one here,
/// says another user by then.
struct Types {
    meanwhile: Option<PathBuf>,
}

#[async_trait]
impl Interaction for Types {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("its key is known: {host:?}");
    }

    async fn ask_secret(&self, _: &SecretRequest) -> Option<Secret> {
        Some(Secret::new("typed"))
    }

    async fn ask_password(&self, request: &SecretRequest) -> Option<PasswordAnswer> {
        assert!(
            matches!(
                request,
                SecretRequest::Password {
                    can_remember: true,
                    ..
                }
            ),
            "{request:?}"
        );
        if let Some(file) = &self.meanwhile {
            change_user(file);
        }
        Some(PasswordAnswer {
            password: Secret::new("typed"),
            remember: true,
        })
    }
}

/// A password typed for a server whose program runs first is offered to be remembered, and is, as
/// for any other: only while the file still has that server.
#[tokio::test(flavor = "multi_thread")]
async fn a_password_typed_after_it_is_remembered() {
    for changes in [false, true] {
        a_password_is_typed(changes).await;
    }
}

async fn a_password_is_typed(changes: bool) {
    let fixture = fixture("ok", 30).await;
    let root = fixture.dir.path();
    let server = server(
        root,
        fixture.port,
        "password = { secret = \"keychain:mine\" }\ntunnel = \"vpn\"\n",
    );
    write(
        root,
        "servers/typed.toml",
        &server.replace("auth = [\"key\"]", "auth = [\"password\"]"),
    );
    let meanwhile = changes.then(|| root.join("servers").join("typed.toml"));
    let keychain = Arc::new(Memory::default());
    let fixture = Fixture {
        core: core_with(root, &[], keychain.clone(), Arc::new(NoPrograms)),
        ..fixture
    };
    let went = fixture
        .open_asking("typed", Arc::new(Types { meanwhile }))
        .await;
    went.connected();
    if changes {
        assert!(keychain.0.lock().unwrap().is_empty());
        return;
    }
    assert_eq!(
        *keychain.0.lock().unwrap(),
        [("mine".to_owned(), "typed".to_owned())]
    );

    // Nobody is asked the next time.
    fixture.core.close(went.session);
    fixture.open("typed").await.connected();
}

// --- Every other way to open a route ----------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn the_explorer_and_a_forward_stop_with_its_reason_and_its_output() {
    let fixture = fixture("fail", 30).await;
    let Err(FilesError::Unavailable(unreached)) = fixture
        .core
        .open_files(&key("web"), Arc::new(NonInteractive))
        .await
    else {
        panic!("the explorer does not open");
    };
    assert_eq!(
        the_programs(unreached.kind()),
        BeforeConnectProblem::Exited { code: 4 }
    );
    assert!(
        unreached
            .said()
            .is_some_and(|said| said.contains("no route to the vpn")),
        "{unreached:?}"
    );
    in_no_debug(&unreached);
    let (_, state) = fixture.forward("web").await;
    let ForwardState::Failed { message } = &state else {
        panic!("{state:?}");
    };
    assert!(message.contains("no route to the vpn"), "{message}");
    in_no_debug(&state);
    assert_eq!((fixture.runs(), fixture.seen.connections()), (2, 0));
}

/// What it wrote is shown to the person, and is not in what a log or a panic may print.
fn in_no_debug(what: &impl std::fmt::Debug) {
    let shown = format!("{what:?}");
    assert!(!shown.contains("no route to the vpn"), "{shown}");
}

/// A Telnet device's route has no actor: its session runs it.
#[tokio::test(flavor = "multi_thread")]
async fn a_telnet_device_waits_for_it_too() {
    for (mode, connections) in [("ok", 1), ("fail", 0)] {
        let fixture = fixture(mode, 30).await;
        write_device(fixture.dir.path(), fixture.port, "");
        let fixture = Fixture {
            core: core(fixture.dir.path()),
            ..fixture
        };
        let went = fixture.open("device").await;
        assert!(
            went.states
                .contains(&SessionState::Connecting { stage: running() }),
            "{:?}",
            went.states
        );
        match mode {
            "ok" => {
                went.connected();
                went.shows(SAID).await;
            }
            _ => {
                assert_eq!(went.stopped().0, BeforeConnectProblem::Exited { code: 4 });
                went.shows("no route to the vpn").await;
            }
        }
        until("what connected is counted", || {
            fixture.seen.connections() == connections
        })
        .await;
        assert_eq!(fixture.runs(), 1);
    }
}

fn outcomes(check: &ConnectionCheck) -> Vec<&'static str> {
    check
        .steps
        .iter()
        .map(|step| match (&step.part, &step.outcome) {
            (CheckPart::Tool { name }, outcome) => {
                assert_eq!(name, "client");
                match outcome {
                    CheckOutcome::Reached => "tool ran",
                    CheckOutcome::Failed { .. } => "tool failed",
                    CheckOutcome::NotTried => "tool not tried",
                }
            }
            (
                CheckPart::Program {
                    profile,
                    program: named,
                },
                outcome,
            ) => {
                assert_eq!((profile.as_str(), named), ("vpn", &program()));
                match outcome {
                    CheckOutcome::Reached => "program ran",
                    CheckOutcome::Failed { .. } => "program failed",
                    CheckOutcome::NotTried => "program not tried",
                }
            }
            (CheckPart::Server { .. }, CheckOutcome::Reached) => "server reached",
            (CheckPart::Server { .. }, CheckOutcome::NotTried) => "server not tried",
            other => panic!("{other:?}"),
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_test_runs_it_first_and_a_profile_of_it_alone_can_be_tested() {
    let works = fixture("ok", 30).await;
    let check = works
        .core
        .check_connection(&key("web"), Arc::new(NonInteractive))
        .await
        .unwrap();
    assert_eq!(outcomes(&check), ["program ran", "server reached"]);
    let check = works
        .core
        .check_profile("vpn", Arc::new(NonInteractive))
        .await
        .unwrap();
    assert_eq!(outcomes(&check), ["program ran"]);
    assert_eq!((works.runs(), works.seen.connections()), (2, 1));

    let fails = fixture("fail", 30).await;
    let check = fails
        .core
        .check_connection(&key("web"), Arc::new(NonInteractive))
        .await
        .unwrap();
    assert_eq!(outcomes(&check), ["program failed", "server not tried"]);
    assert!(
        check.steps[0]
            .said
            .as_deref()
            .is_some_and(|said| said.contains("no route to the vpn")),
        "{check:?}"
    );
    in_no_debug(&check);
    assert_eq!(fails.seen.connections(), 0);
}

/// The server's own tool that runs before connecting is the first step of its test, before the
/// program of its profile, also while a session holds the route up: the test opens its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_test_runs_the_servers_own_tool_first() {
    let fixture = fixture("ok", 30).await;
    let root = fixture.dir.path();
    let out = root.join("tool.txt");
    write_tool(root, "client", "ok", &out, "");
    write_server(
        root,
        "tooled",
        fixture.port,
        "tunnel = \"vpn\"\nbefore_connect = \"client\"\n",
    );
    let fixture = Fixture {
        core: core(root),
        ..fixture
    };
    let test = || async {
        let check = fixture
            .core
            .check_connection(&key("tooled"), Arc::new(NonInteractive))
            .await
            .unwrap();
        assert_eq!(
            outcomes(&check),
            ["tool ran", "program ran", "server reached"]
        );
    };
    test().await;
    assert_eq!((runs(&out), fixture.runs()), (1, 1));
    fixture.open("tooled").await.connected();
    test().await;
    assert_eq!((runs(&out), fixture.runs()), (3, 3));
    assert_eq!(fixture.seen.connections(), 3);
}

/// Nothing of the route is tried once the tool stops the test: neither the program of the profile
/// nor a connection. The step says why, and what the tool wrote.
#[tokio::test(flavor = "multi_thread")]
async fn a_test_whose_tool_fails_tries_nothing_of_the_route() {
    let fixture = fixture("ok", 30).await;
    let root = fixture.dir.path();
    let out = root.join("tool.txt");
    write_tool(root, "client", "fail", &out, "");
    for (id, tool) in [("tooled", "client"), ("nobodys", "other")] {
        write_server(
            root,
            id,
            fixture.port,
            &format!("tunnel = \"vpn\"\nbefore_connect = \"{tool}\"\n"),
        );
    }
    let core = core(root);
    let check = core
        .check_connection(&key("tooled"), Arc::new(NonInteractive))
        .await
        .unwrap();
    assert_eq!(
        outcomes(&check),
        ["tool failed", "program not tried", "server not tried"]
    );
    assert!(!check.passed());
    let CheckOutcome::Failed { kind, message } = &check.steps[0].outcome else {
        panic!("{check:?}");
    };
    assert_eq!(
        *kind,
        FailureKind::BeforeConnect {
            tool: "client".into(),
            problem: BeforeConnectProblem::Exited { code: 4 },
        }
    );
    assert!(message.contains("`client`"), "{message}");
    assert!(
        check.steps[0]
            .said
            .as_deref()
            .is_some_and(|said| said.contains("no route to the vpn")),
        "its own words"
    );
    assert_eq!(runs(&out), 1);

    // One the person has not defined stops it too, and starts nothing.
    let check = core
        .check_connection(&key("nobodys"), Arc::new(NonInteractive))
        .await
        .unwrap();
    let [tool, rest @ ..] = check.steps.as_slice() else {
        panic!("{check:?}");
    };
    assert!(
        matches!(
            &tool.outcome,
            CheckOutcome::Failed {
                kind: FailureKind::BeforeConnect {
                    problem: BeforeConnectProblem::NotDefined,
                    ..
                },
                ..
            }
        ),
        "{check:?}"
    );
    assert!(
        rest.iter()
            .all(|step| step.outcome == CheckOutcome::NotTried),
        "{check:?}"
    );

    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!((fixture.runs(), fixture.seen.connections()), (0, 0));
}

/// Cancelling the test stops its tool with all it started.
#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_test_stops_the_tool_it_runs() {
    let fixture = fixture("ok", 30).await;
    let root = fixture.dir.path();
    let out = root.join("tool.txt");
    write_tool(root, "client", "slow", &out, "time_limit = 600\n");
    write_server(
        root,
        "tooled",
        fixture.port,
        "before_connect = \"client\"\n",
    );
    let core = core(root);
    let test = tokio::spawn(async move {
        core.check_connection(&key("tooled"), Arc::new(NonInteractive))
            .await
    });
    until("it started another program", || alive(&out) > 0).await;
    test.abort();
    assert!(test.await.unwrap_err().is_cancelled());
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!goes_on(&out).await, "nothing of it is left");
    assert_eq!(fixture.seen.connections(), 0);
}

/// Whether the person lets a team folder run their tool, and what they were asked.
struct Lets {
    yes: bool,
    asked: Mutex<Vec<ToolBeforeConnecting>>,
}

impl Lets {
    fn tool(yes: bool) -> Arc<Self> {
        Arc::new(Self {
            yes,
            asked: Mutex::default(),
        })
    }
}

#[async_trait]
impl Interaction for Lets {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("its key is known: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        panic!("it logs in with a key: {request:?}");
    }

    async fn confirm_tool_before_connecting(&self, request: &ToolBeforeConnecting) -> bool {
        self.asked.lock().unwrap().push(request.clone());
        self.yes
    }
}

/// Testing a team folder's server asks before it runs the person's tool, as opening it does: a no
/// stops the test with nothing run and is not kept, and a yes is, for the tests and the sessions
/// after it.
#[tokio::test(flavor = "multi_thread")]
async fn testing_a_team_folders_server_asks_before_it_runs_the_tool() {
    let fixture = fixture("ok", 30).await;
    let personal = fixture.dir.path();
    let out = personal.join("tool.txt");
    write_tool(personal, "client", "ok", &out, "");
    let team = spelaionssh_testing::folder();
    write(
        team.path(),
        ".spelaion/servers/web.toml",
        &server(personal, fixture.port, "before_connect = \"client\"\n"),
    );
    let folder = team_folder_root(team.path()).unwrap();
    Config::load(personal, std::slice::from_ref(&folder))
        .trust_folder(&folder, &mut Saved::default())
        .unwrap();
    let core = core_with(
        personal,
        std::slice::from_ref(&folder),
        Arc::new(SystemKeychain),
        Arc::new(NoPrograms),
    );
    let web = ConnectionKey::in_folder(folder.clone(), ConnectionId::new("web"));
    let answers = personal.join(BEFORE_CONNECT_FILE);

    // Nobody to ask is a no too.
    for (ui, asked) in [
        (Arc::new(NonInteractive) as Arc<dyn Interaction>, None),
        (Lets::tool(false), Some(1)),
    ] {
        let check = core.check_connection(&web, ui).await.unwrap();
        assert_eq!(
            outcomes(&check),
            ["tool failed", "server not tried"],
            "{asked:?}"
        );
        assert!(
            matches!(
                &check.steps[0].outcome,
                CheckOutcome::Failed {
                    kind: FailureKind::Cancelled,
                    ..
                }
            ),
            "{check:?}"
        );
        assert_eq!(runs(&out), 0, "it did not run");
        assert!(!answers.exists(), "a no is not kept");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(fixture.seen.connections(), 0, "nothing was tried");

    let yes = Lets::tool(true);
    let check = core.check_connection(&web, yes.clone()).await.unwrap();
    assert_eq!(outcomes(&check), ["tool ran", "server reached"]);
    let asked = yes.asked.lock().unwrap().clone();
    let [asked] = asked.as_slice() else {
        panic!("asked once: {asked:?}");
    };
    assert_eq!(
        (asked.tool.as_str(), &asked.program, asked.folder.as_path()),
        ("client", &program(), folder.as_path())
    );
    assert!(answers.is_file(), "a yes is kept");

    let again = Lets::tool(false);
    let check = core.check_connection(&web, again.clone()).await.unwrap();
    assert_eq!(outcomes(&check), ["tool ran", "server reached"]);
    assert!(again.asked.lock().unwrap().is_empty(), "not asked again");
    assert_eq!((runs(&out), fixture.seen.connections()), (2, 2));
}

/// An external tool of the person's on such a server: the profile is a program alone, so the tool
/// reaches the server straight, and still waits for it.
#[tokio::test(flavor = "multi_thread")]
async fn an_external_tool_waits_for_it() {
    for (mode, ends) in [("ok", true), ("fail", false)] {
        let fixture = fixture(mode, 30).await;
        let root = fixture.dir.path();
        // The tool is the stand-in too: `ok` adds a line to a file of its own.
        let seen = root.join("tool.txt");
        write_tool(root, "viewer", "ok", &seen, "");
        write_server(
            root,
            "tooled",
            fixture.port,
            "tunnel = \"vpn\"\n[[tools]]\nname = \"viewer\"\nport = 5900\n",
        );
        let fixture = Fixture {
            core: core(root),
            seen: fixture.seen.clone(),
            port: fixture.port,
            dir: fixture.dir,
        };
        let id = fixture
            .core
            .start_tool(&key("tooled"), "viewer", Arc::new(NonInteractive))
            .await
            .expect("started");
        let state = fixture.tool_ended(id).await;
        assert_eq!(fixture.runs(), 1);
        assert_eq!(runs(&seen), usize::from(ends), "{state:?}");
        in_no_debug(&state);
        match (ends, state) {
            (true, ToolState::Ended { code: Some(0) }) => {}
            (false, ToolState::Failed { message }) => {
                assert!(message.contains("no route to the vpn"), "{message}");
            }
            (_, state) => panic!("{state:?}"),
        }
    }
}

// --- The ways around it -----------------------------------------------------------------------

/// Asked for a second connection, it says no once it is let go.
#[derive(Default)]
struct Holds {
    asked: AtomicBool,
    lets_go: Notify,
}

#[async_trait]
impl Interaction for Holds {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        panic!("its key is known: {host:?}");
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        panic!("it logs in with a key: {request:?}");
    }

    async fn confirm_another_connection(&self, _: &AnotherConnection) -> bool {
        self.asked.store(true, Ordering::SeqCst);
        self.lets_go.notified().await;
        false
    }
}

/// A forward that starts with its session goes on the session's connection. When that is gone it
/// does not open another by running the program.
#[tokio::test(flavor = "multi_thread")]
async fn a_forward_that_starts_with_its_session_never_runs_it() {
    for cut in [false, true] {
        let fixture = fixture("waits", 30).await;
        fixture.seen.takes.store(1, Ordering::SeqCst);
        let root = fixture.dir.path();
        write_server(
            root,
            "web",
            fixture.port,
            "tunnel = \"vpn\"\n\
             [[forwards]]\ntype = \"local\"\nport = 0\nto_host = \"127.0.0.1\"\nto_port = 7777\n\
             with_session = true\n",
        );
        let fixture = Fixture {
            core: core(root),
            ..fixture
        };
        // A second session of the server waits for its turn behind the first, and then, asked
        // about another connection, holds the forward back.
        let holds = Arc::new(Holds::default());
        let second = async {
            until("the program runs", || {
                beside(fixture.out(), "started").exists()
            })
            .await;
            let opened = fixture.core.open(&key("web"), SIZE, holds.clone()).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            std::fs::write(beside(fixture.out(), "go"), "").unwrap();
            opened.expect("it resolves");
        };
        let (first, ()) = tokio::join!(fixture.open("web"), second);
        first.connected();
        let forwards = fixture.core.forwards();
        until("the forward waits", || {
            holds.asked.load(Ordering::SeqCst) && forwards.list().len() == 1
        })
        .await;
        if cut {
            fixture.cut().await;
        }
        holds.lets_go.notify_one();
        until(
            "the forward is settled",
            || matches!(forwards.list().as_slice(), [only] if only.state != ForwardState::Opening),
        )
        .await;
        match (cut, forwards.list().remove(0).state) {
            (false, ForwardState::Listening { .. }) => {}
            (true, ForwardState::Failed { message }) => {
                assert!(message.contains("only something you start"), "{message}");
            }
            (_, state) => panic!("cut {cut}: {state:?}"),
        }
        assert_eq!(
            (fixture.runs(), fixture.seen.connections()),
            (1, 1),
            "cut {cut}"
        );
    }
}

#[derive(Default)]
struct Audit(Mutex<Vec<AuditEntry>>);

#[async_trait]
impl AuditLog for Audit {
    async fn append(&self, entry: AuditEntry) -> Result<(), String> {
        self.0.lock().unwrap().push(entry);
        Ok(())
    }
}

/// Everything an agent can ask of the server `web`, of its containers and of the pods of a cluster
/// reached through it. What each was answered.
async fn everything_an_agent_asks(core: &Core, audit: &Audit) -> Vec<(&'static str, AgentError)> {
    const CLIENT: &str = "test-agent 1.0";
    let web = || key("web");
    let cluster = || ClusterKey::personal("shop");
    let pods = KubernetesSettings::default();
    let limits = CommandLimits::default;
    let files = FileLimits::default;
    let never = Withdrawal::never;
    fn no<T>(answer: Result<T, AgentError>) -> AgentError {
        match answer {
            Ok(_) => panic!("an agent was let through"),
            Err(refused) => refused,
        }
    }
    vec![
        (
            "run a command",
            no(core
                .agent_run_command(audit, CLIENT, web(), "uptime", limits(), never())
                .await),
        ),
        (
            "list a folder",
            no(core
                .agent_list_directory(audit, CLIENT, web(), "/", files())
                .await),
        ),
        (
            "read a file",
            no(core
                .agent_read_file(audit, CLIENT, web(), "/etc/hosts", files())
                .await),
        ),
        (
            "write a file",
            no(core
                .agent_write_file(
                    audit,
                    CLIENT,
                    web(),
                    "/tmp/x",
                    b"x".to_vec(),
                    files(),
                    never(),
                )
                .await),
        ),
        (
            "open a shell",
            no(core.agent_open_shell(audit, CLIENT, web()).await),
        ),
        (
            "list containers",
            no(core.agent_containers(audit, CLIENT, web()).await),
        ),
        (
            "run in a container",
            no(core
                .agent_run_in_container(
                    audit,
                    CLIENT,
                    web(),
                    None,
                    "app",
                    "uptime",
                    limits(),
                    never(),
                )
                .await),
        ),
        (
            "list pods",
            no(core.agent_pods(audit, CLIENT, cluster(), &pods).await),
        ),
        (
            "run in a pod",
            no(core
                .agent_run_in_pod(
                    audit,
                    CLIENT,
                    cluster(),
                    &pods,
                    "app-1",
                    None,
                    "uptime",
                    limits(),
                    never(),
                )
                .await),
        ),
    ]
}

/// The agent has every permission there is on the server, and never makes the program run: not
/// with the route closed, nor with the person's session on it. It is told that the network profile
/// runs a program, and neither which nor what it wrote.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_never_makes_it_run_nor_reads_what_it_is() {
    let fixture = fixture("ok", 30).await;
    let root = fixture.dir.path();
    write(
        root,
        "clusters/shop.toml",
        "schema_version = 1\ncontext = \"shop\"\nnamespace = \"n\"\nserver = \"web\"\n",
    );
    write(
        root,
        AGENTS_FILE,
        "schema_version = 1\n\n\
         [[access]]\nserver = \"web\"\nrun_commands = true\nread_files = true\n\
         write_files = true\ninteractive_shells = true\n\n\
         [[access]]\nserver = \"web\"\ncontainers = true\nrun_commands = true\n\n\
         [[access]]\ncluster = \"shop\"\nrun_commands = true\n",
    );
    let fixture = Fixture {
        core: core(root),
        seen: fixture.seen.clone(),
        port: fixture.port,
        dir: fixture.dir,
    };
    let audit = Audit::default();
    let refused = |answers: Vec<(&str, AgentError)>, when: &str| {
        for (asked, answer) in answers {
            assert!(
                matches!(&answer, AgentError::ProfileRunsProgram { id } if id == "web"),
                "{asked}, {when}: {answer:?}"
            );
            let said = answer.to_string();
            assert!(said.contains("agents cannot use it"), "{said}");
            says_nothing_of_it(&said);
        }
    };

    refused(
        everything_an_agent_asks(&fixture.core, &audit).await,
        "closed",
    );
    assert_eq!((fixture.runs(), fixture.seen.connections()), (0, 0));

    let went = fixture.open("web").await;
    went.connected();
    refused(
        everything_an_agent_asks(&fixture.core, &audit).await,
        "open",
    );
    assert_eq!((fixture.runs(), fixture.seen.connections()), (1, 1));

    let entries = audit.0.lock().unwrap();
    assert_eq!(entries.len(), 18, "every call is in the audit");
    for entry in entries.iter() {
        assert_eq!(entry.outcome, AuditOutcome::Refused, "{entry:?}");
        says_nothing_of_it(&format!("{entry:?}"));
    }
}

fn says_nothing_of_it(text: &str) {
    let name = std::env::current_exe().unwrap();
    let name = name.file_stem().unwrap().to_str().unwrap();
    assert!(
        !text.contains(name) && !text.contains("stand_in") && !text.contains("ossifrage"),
        "{text}"
    );
}

/// A server whose profile's program may not run, or cannot, is not resolved. The person reads why,
/// with the program; an agent, only that the profile runs one.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_is_not_told_the_program_a_server_was_refused_for() {
    let elsewhere = if cfg!(windows) {
        "/opt/stand_in/vpn"
    } else {
        "C:/stand_in/vpn.exe"
    };
    let vpn = |program: &str| format!("schema_version = 1\n[before]\nprogram = '{program}'\n");
    let (theirs, mine) = (Some("stand_in_theirs"), "stand_in_mine");
    // The program of the team folder's profile, if it has one; the person's; whose server it is;
    // and what the person reads of it.
    for (in_team, personal, of_team, named) in [
        (None, Some(mine), true, mine),
        (theirs, None, true, "stand_in_theirs"),
        (theirs, None, false, "stand_in_theirs"),
        (None, Some("${user.v}"), false, "before.program"),
        (None, Some(elsewhere), false, elsewhere),
    ] {
        let case = format!("{in_team:?}, {personal:?}, of a team's server: {of_team}");
        let fixture = fixture("ok", 30).await;
        let root = fixture.dir.path();
        let team = spelaionssh_testing::folder();
        write(
            team.path(),
            ".spelaion/servers/web.toml",
            &format!(
                "schema_version = 1\nhost = \"127.0.0.1\"\nport = {}\nuser = \"u\"\n\
                 tunnel = \"vpn\"\n",
                fixture.port
            ),
        );
        if let Some(program) = in_team {
            write(team.path(), ".spelaion/tunnels/vpn.toml", &vpn(program));
        }
        match personal {
            Some(program) => write(root, "tunnels/vpn.toml", &vpn(program)),
            None => std::fs::remove_file(root.join("tunnels").join("vpn.toml")).unwrap(),
        }
        write(root, "user.toml", "[vars]\nv = \"stand_in/vpn\"\n");
        let folder = spelaionssh_config::team_folder_root(team.path()).unwrap();
        Config::load(root, std::slice::from_ref(&folder))
            .trust_folder(&folder, &mut Saved::default())
            .unwrap();
        let of = if of_team {
            format!("folder = '{folder}'\n")
        } else {
            String::new()
        };
        write(
            root,
            AGENTS_FILE,
            &format!(
                "schema_version = 1\n\n[[access]]\n{of}server = \"web\"\nrun_commands = true\n"
            ),
        );
        let core = Core::new(
            Config::load(root, std::slice::from_ref(&folder)),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: root.join("known_hosts"),
            },
        );
        let server = if of_team {
            ConnectionKey::in_folder(folder, ConnectionId::new("web"))
        } else {
            key("web")
        };
        let error = core
            .open(&server, SIZE, Arc::new(NonInteractive))
            .await
            .expect_err("refused")
            .to_string();
        assert!(error.contains(named), "{case}: {error}");

        let audit = Audit::default();
        let refused = core
            .agent_run_command(
                &audit,
                "test-agent 1.0",
                server,
                "uptime",
                CommandLimits::default(),
                Withdrawal::never(),
            )
            .await
            .expect_err("refused");
        assert!(
            matches!(refused, AgentError::ProfileRunsProgram { .. }),
            "{case}: {refused:?}"
        );
        says_nothing_of_it(&refused.to_string());
        says_nothing_of_it(&format!("{:?}", audit.0.lock().unwrap()));
        assert_eq!((fixture.runs(), fixture.seen.connections()), (0, 0));
    }
}
