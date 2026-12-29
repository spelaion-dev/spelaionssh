//! What an approval lets through (ADR-034, ADR-039's point 3): the call as it was when the
//! person was asked. While the card waits, these tests take the server's agent access away,
//! change the server or stop trusting its folder, in the files alone, as another process does,
//! and then approve: nothing may run. An SSH server of this file's own writes down everything it
//! is asked, so a call that reached it at all would be seen; a second one, with the same key, is
//! where a changed server leads.
//!
//! Every call that runs, writes or types is made each time: on the server, in a container of it
//! and in a pod of a cluster entry its `kubectl` reaches. The server's own ask by
//! `approve_in_app`; the containers' and the pods' by `approve_every_write` (ADR-039).
//!
//! An agent's shell outlives a call, so what changes with no card waiting counts too: the last
//! section changes the server under an open shell.

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Pty};
use spelaionssh_config::{
    AGENTS_FILE, APPROVAL_WAIT_SECONDS, ClusterKey, ConnectionId, KubernetesSettings,
    close_team_folder, open_team_folder, open_team_folders,
};
use spelaionssh_core::agent_shells::WaitFor;
use spelaionssh_core::agents::{AgentError, CommandLimits, FileLimits};
use spelaionssh_core::approval::{
    ApprovalAnswer, ApprovalEndpoint, ApprovalLimits, ApprovalNotice, ApprovalNotices,
    ApprovalTarget, Withdrawal,
};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts};
use spelaionssh_store::{AuditAction, AuditOutcome, AuditRecord, FILE_NAME, Store};

use passwords::Saved;

const CLIENT: &str = "test-agent 1.0";
/// In every request: it may be in the entry's request, never in why it was refused.
const MARKER: &str = "marker-of-the-request";
/// What the agent reads and the audit keeps of a call approved for something that has changed.
const REFUSAL: &str = "the person approved this call, and it was not run: while they were being \
                       asked, what agents may use there, its settings or the trust of its team \
                       folder changed. Nothing ran; call again to ask anew";

// --- A server that writes down what it is asked -----------------------------------------------

#[derive(Clone, Default)]
struct Heard(Arc<Mutex<Vec<String>>>);

impl Heard {
    fn note(&self, what: String) {
        self.0.lock().unwrap().push(what);
    }

    fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

struct Ssh {
    heard: Heard,
    /// The channels with a shell: what comes on another is a jump's, passed on and not noted.
    shells: Vec<ChannelId>,
}

impl russh::server::Handler for Ssh {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        _key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.heard.note(format!("login of {user}"));
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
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
        self.shells.push(channel);
        session.channel_success(channel)?;
        session.data(channel, b"$ ".to_vec())
    }

    /// It is a jump server too.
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
        let mut onward =
            tokio::net::TcpStream::connect((host, u16::try_from(port).unwrap())).await?;
        reply.accept().await;
        tokio::spawn(async move {
            let _ = tokio::io::copy_bidirectional(&mut channel.into_stream(), &mut onward).await;
        });
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if !self.shells.contains(&channel) {
            return Ok(());
        }
        self.heard
            .note(format!("typed {}", String::from_utf8_lossy(data)));
        session.data(channel, data.to_vec())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.heard
            .note(format!("ran {}", String::from_utf8_lossy(command)));
        session.channel_success(channel)?;
        session.exit_status_request(channel, 0)?;
        session.eof(channel)?;
        session.close(channel)
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.heard.note(format!("subsystem {name}"));
        session.channel_failure(channel)
    }
}

async fn serve(host_key: &PrivateKey) -> (u16, Heard) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        auth_rejection_time: Duration::from_millis(10),
        auth_rejection_time_initial: Some(Duration::ZERO),
        ..Default::default()
    });
    let heard = Heard::default();
    let noted = heard.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (config, heard) = (config.clone(), noted.clone());
            tokio::spawn(async move {
                let server = Ssh {
                    heard,
                    shells: Vec::new(),
                };
                if let Ok(session) = russh::server::run_stream(config, socket, server).await {
                    let _ = session.await;
                }
            });
        }
    });
    (port, heard)
}

// --- The person's files -----------------------------------------------------------------------

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The call an agent makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Run,
    Write,
    Type,
    RunInContainer,
    WriteInContainer,
    RunInPod,
    WriteInPod,
}

impl Call {
    const ALL: [Call; 7] = [
        Call::Run,
        Call::Write,
        Call::Type,
        Call::RunInContainer,
        Call::WriteInContainer,
        Call::RunInPod,
        Call::WriteInPod,
    ];

    /// The capability it needs, as `agents.toml` writes it.
    fn capability(self) -> &'static str {
        match self {
            Call::Run | Call::RunInContainer | Call::RunInPod => "run_commands",
            Call::Write | Call::WriteInContainer | Call::WriteInPod => "write_files",
            Call::Type => "interactive_shells",
        }
    }

    fn action(self) -> AuditAction {
        match self {
            Call::Run | Call::RunInContainer | Call::RunInPod => AuditAction::RunCommand,
            Call::Write | Call::WriteInContainer | Call::WriteInPod => AuditAction::WriteFile,
            Call::Type => AuditAction::SendInput,
        }
    }

    /// The tool's name, as the approval's own entry says it.
    fn tool(self) -> &'static str {
        match self {
            Call::Run => "run_command",
            Call::Write => "write_file",
            Call::Type => "send_input",
            Call::RunInContainer => "run_in_container",
            Call::WriteInContainer => "write_container_file",
            Call::RunInPod => "run_in_pod",
            Call::WriteInPod => "write_pod_file",
        }
    }

    /// What the server hears first of a call that runs.
    fn heard(self) -> String {
        match self {
            Call::Run => format!("ran touch {MARKER}"),
            Call::Write => "subsystem sftp".to_owned(),
            Call::Type => format!("typed touch {MARKER}"),
            Call::RunInContainer | Call::WriteInContainer => "ran docker".to_owned(),
            Call::RunInPod | Call::WriteInPod => "ran kubectl".to_owned(),
        }
    }
}

/// Whose server the call is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    Persons,
    Teams,
}

/// How long a card waits in a call whose files do not change meanwhile.
const ANSWERED_AT_ONCE: Duration = Duration::from_secs(20);

/// How long it waits in one that changes them ([`Fixture::call_while`]): the longest the person's
/// own file may say. They are written and flushed while the card waits, and trusting a folder waits
/// for every other case that is trusting its own, since a process does it one at a time: a slow
/// disk takes all that from the card, which must still be there to be approved, or the check
/// after an approval is never tried.
fn while_files_change() -> Duration {
    Duration::from_secs((*APPROVAL_WAIT_SECONDS.end()).into())
}

fn answered_within(answer_within: Duration) -> ApprovalLimits {
    ApprovalLimits {
        answer_within,
        connect_within: Duration::from_secs(5),
    }
}

struct Fixture {
    personal: spelaionssh_testing::Folder,
    team: spelaionssh_testing::Folder,
    identity: PathBuf,
    core: Arc<Core>,
    store: Arc<Store>,
    endpoint: ApprovalEndpoint,
    notices: ApprovalNotices,
    whose: Whose,
    /// The port of the server the person is asked about, and what it heard.
    port: u16,
    heard: Heard,
    /// The other server's.
    other_port: u16,
    other: Heard,
}

fn server_file(port: u16, user: &str, identity: &Path, more: &str) -> String {
    format!(
        "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"{user}\"\n\
         auth = [\"key\"]\nidentity_file = '{}'\n{more}",
        identity.display()
    )
}

impl Fixture {
    /// A server of the person's, or of a trusted team folder, with every capability on and each
    /// call approved in the app.
    async fn new(whose: Whose) -> Self {
        let personal = spelaionssh_testing::folder();
        let team = spelaionssh_testing::folder();
        let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
        let (port, heard) = serve(&host_key).await;
        let (other_port, other) = serve(&host_key).await;
        let identity = personal.path().join("id_ed25519");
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
        let public = public.join(" ");
        let known = personal.path().join("known_hosts");
        std::fs::write(
            &known,
            format!("[127.0.0.1]:{port} {public}\n[127.0.0.1]:{other_port} {public}\n"),
        )
        .unwrap();
        let server = server_file(port, "asked", &identity, "");
        write(personal.path(), "servers/web.toml", &server);
        write(team.path(), ".spelaion/servers/web.toml", &server);
        write(personal.path(), "clusters/shop.toml", CLUSTER);
        write(team.path(), ".spelaion/clusters/shop.toml", CLUSTER);
        open_team_folder(personal.path(), team.path()).unwrap();
        let roots = open_team_folders(personal.path()).unwrap();
        Config::load(personal.path(), &roots)
            .trust_folder(&roots[0], &mut Saved::default())
            .unwrap();
        let store = Store::open(personal.path().join("ssh").join(FILE_NAME))
            .await
            .unwrap();
        let (endpoint, notices) = ApprovalEndpoint::open(personal.path()).unwrap();
        let core = Core::new(
            Config::load(personal.path(), &[]),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: known,
            },
        );
        core.set_approval_limits(answered_within(ANSWERED_AT_ONCE));
        let fixture = Self {
            personal,
            team,
            identity,
            core: Arc::new(core),
            store: Arc::new(store),
            endpoint,
            notices,
            whose,
            port,
            heard,
            other_port,
            other,
        };
        fixture.grant(EVERYTHING);
        fixture.reload();
        fixture
    }

    fn key(&self) -> ConnectionKey {
        let id = ConnectionId::new("web");
        match self.whose {
            Whose::Persons => ConnectionKey::personal(id),
            Whose::Teams => ConnectionKey::in_folder(
                open_team_folders(self.personal.path()).unwrap()[0].clone(),
                id,
            ),
        }
    }

    fn cluster(&self) -> ClusterKey {
        ClusterKey {
            folder: self.key().folder,
            id: "shop".to_owned(),
        }
    }

    /// Writes what agents may do on the server, in its containers and in the cluster entry's
    /// pods: `lines`, less what only a server has. Where they say each call on the server is
    /// approved, every agent's write is, which is how the others ask.
    fn grant(&self, lines: &str) {
        self.grant_under("", lines);
    }

    /// The same, with `every` at the top of the file, for every agent.
    fn grant_under(&self, every: &str, lines: &str) {
        let asked = if lines.contains("approve_in_app = true") {
            "approve_every_write = true\n"
        } else {
            ""
        };
        let inside: String = lines
            .lines()
            .filter(|line| !line.starts_with("interactive_shells") && !line.starts_with("approve"))
            .map(|line| format!("{line}\n"))
            .collect();
        let folder = match self.whose {
            Whose::Persons => String::new(),
            Whose::Teams => format!(
                "folder = '{}'\n",
                open_team_folders(self.personal.path()).unwrap()[0]
            ),
        };
        write(
            self.personal.path(),
            AGENTS_FILE,
            &format!(
                "schema_version = 1\n{asked}{every}\n[[access]]\n{folder}server = \"web\"\n{lines}\n\
                 [[access]]\n{folder}server = \"web\"\ncontainers = true\n{inside}\n\
                 [[access]]\n{folder}cluster = \"shop\"\n{inside}"
            ),
        );
    }

    /// Writes the server's own file.
    fn server(&self, text: &str) {
        match self.whose {
            Whose::Persons => write(self.personal.path(), "servers/web.toml", text),
            Whose::Teams => write(self.team.path(), ".spelaion/servers/web.toml", text),
        }
    }

    /// What the MCP server does at the start of each call, and only there.
    fn reload(&self) {
        let roots = open_team_folders(self.personal.path()).unwrap();
        self.core.reload(Config::load(self.personal.path(), &roots));
    }

    async fn asked(&mut self) -> spelaionssh_core::approval::ApprovalId {
        loop {
            match tokio::time::timeout(Duration::from_secs(20), self.notices.recv())
                .await
                .expect("a question within 20 s")
                .expect("the endpoint is open")
            {
                ApprovalNotice::Asked(request) => return request.id,
                ApprovalNotice::Ended { .. } => {}
            }
        }
    }

    /// Whether another question came.
    async fn asked_again(&mut self) -> bool {
        while let Ok(Some(notice)) =
            tokio::time::timeout(Duration::from_millis(100), self.notices.recv()).await
        {
            if matches!(notice, ApprovalNotice::Asked(_)) {
                return true;
            }
        }
        false
    }

    /// The agent's shell, open before anything changes, when the call types into one.
    async fn shell(&self, call: Call) -> String {
        match call {
            Call::Run
            | Call::Write
            | Call::RunInContainer
            | Call::WriteInContainer
            | Call::RunInPod
            | Call::WriteInPod => String::new(),
            Call::Type => {
                let shell = self
                    .core
                    .agent_open_shell(&*self.store, CLIENT, self.key())
                    .await
                    .unwrap()
                    .shell
                    .to_string();
                let read = self
                    .core
                    .agent_read_screen(
                        &*self.store,
                        CLIENT,
                        &shell,
                        WaitFor::Text("$".to_owned()),
                        Duration::from_secs(20),
                    )
                    .await
                    .unwrap();
                assert!(read.lines[0].starts_with('$'), "{:?}", read.lines);
                shell
            }
        }
    }

    /// Makes `call`, in the background.
    fn make(&self, call: Call, shell: &str) -> tokio::task::JoinHandle<Result<(), AgentError>> {
        let (core, store) = (self.core.clone(), self.store.clone());
        let (key, cluster) = (self.key(), self.cluster());
        let shell = shell.to_owned();
        tokio::spawn(async move {
            let (command, path) = (format!("touch {MARKER}"), format!("/tmp/{MARKER}"));
            let content = b"content".to_vec();
            let settings = KubernetesSettings::default();
            match call {
                Call::Run => core
                    .agent_run_command(
                        &*store,
                        CLIENT,
                        key,
                        &command,
                        CommandLimits::default(),
                        Withdrawal::never(),
                    )
                    .await
                    .map(drop),
                Call::Write => core
                    .agent_write_file(
                        &*store,
                        CLIENT,
                        key,
                        &path,
                        content,
                        FileLimits::default(),
                        Withdrawal::never(),
                    )
                    .await
                    .map(drop),
                Call::Type => core
                    .agent_send_input(
                        &*store,
                        CLIENT,
                        &shell,
                        &format!("{command}\n"),
                        &[],
                        Withdrawal::never(),
                    )
                    .await
                    .map(drop),
                Call::RunInContainer => core
                    .agent_run_in_container(
                        &*store,
                        CLIENT,
                        key,
                        None,
                        "app",
                        &command,
                        CommandLimits::default(),
                        Withdrawal::never(),
                    )
                    .await
                    .map(drop),
                Call::WriteInContainer => core
                    .agent_write_container_file(
                        &*store,
                        CLIENT,
                        key,
                        None,
                        "app",
                        &path,
                        content,
                        FileLimits::default(),
                        Withdrawal::never(),
                    )
                    .await
                    .map(drop),
                Call::RunInPod => core
                    .agent_run_in_pod(
                        &*store,
                        CLIENT,
                        cluster,
                        &settings,
                        "app-1",
                        Some("app"),
                        &command,
                        CommandLimits::default(),
                        Withdrawal::never(),
                    )
                    .await
                    .map(drop),
                Call::WriteInPod => core
                    .agent_write_pod_file(
                        &*store,
                        CLIENT,
                        cluster,
                        &settings,
                        "app-1",
                        None,
                        &path,
                        content,
                        FileLimits::default(),
                        Withdrawal::never(),
                    )
                    .await
                    .map(drop),
            }
        })
    }

    /// Makes `call`, does `meanwhile` to the files while its card waits, and answers.
    // The core's own error, as an adapter gets it: its size is the core's.
    #[allow(clippy::result_large_err)]
    async fn call_while(
        &mut self,
        call: Call,
        shell: &str,
        answer: ApprovalAnswer,
        meanwhile: impl FnOnce(&Fixture),
    ) -> Result<(), AgentError> {
        self.heard.clear();
        self.other.clear();
        self.core
            .set_approval_limits(answered_within(while_files_change()));
        let mut made = self.make(call, shell);
        let question = tokio::select! {
            question = self.asked() => question,
            ended = &mut made => panic!("{call:?} ended before the person was asked: {ended:?}"),
        };
        meanwhile(self);
        self.endpoint.answer(&question, answer).unwrap();
        let result = made.await.unwrap();
        self.core
            .set_approval_limits(answered_within(ANSWERED_AT_ONCE));
        result
    }

    /// Everything either server heard since the call was made, after a moment for it to land.
    async fn heard(&self) -> Vec<String> {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut heard = self.heard.all();
        heard.extend(
            self.other
                .all()
                .into_iter()
                .map(|what| format!("on the other server: {what}")),
        );
        heard
    }

    /// The audit's last two entries, the earlier first.
    async fn last_two(&self) -> [AuditRecord; 2] {
        let mut records = self.store.audit(2).await.unwrap();
        records.reverse();
        records.try_into().unwrap()
    }
}

/// A cluster entry whose pods the server's own `kubectl` reaches.
const CLUSTER: &str = "schema_version = 1\ncontext = \"c\"\nnamespace = \"n\"\nserver = \"web\"\n";

const EVERYTHING: &str = "run_commands = true\nread_files = true\nwrite_files = true\n\
                          interactive_shells = true\napprove_in_app = true\n";

/// A change made to the files while the call's card waits.
type Change = fn(&Fixture, Call);

/// Makes every call with each of `changes` done to the files while its card waits, approves it,
/// and says each that was not refused as it must be.
fn refused_after(whose: Whose, changes: &[(&'static str, Change)]) {
    refused_each(whose, &Call::ALL, changes, REFUSAL);
}

/// The same for `calls`, each refused with `why`. They run at once, each with a fixture and
/// a runtime of its own: a fixture flushes its files to the disk on the thread it runs on, and
/// on a shared runtime the slow flushes of some would hold every worker while the question of
/// another waits for one, past the time the core gives the app to prove its key.
fn refused_each(
    whose: Whose,
    calls: &[Call],
    changes: &[(&'static str, Change)],
    why: &'static str,
) {
    let wrong: Vec<String> = std::thread::scope(|scope| {
        let mut cases = Vec::new();
        for call in calls.iter().copied() {
            for (what, change) in changes.iter().copied() {
                let case = scope.spawn(move || {
                    tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                        .unwrap()
                        .block_on(refused_after_one(whose, call, what, change, why))
                });
                cases.push((call, what, case));
            }
        }
        cases
            .into_iter()
            .flat_map(|(call, what, case)| {
                case.join()
                    .unwrap_or_else(|_| vec![format!("{call:?}, {what}: it panicked, see above")])
            })
            .collect()
    });
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// What was wrong with one: it must be heard by neither server, ask one question, end in the
/// fixed refusal, and leave in the audit the approval and then that refusal.
async fn refused_after_one(
    whose: Whose,
    call: Call,
    what: &str,
    change: Change,
    why: &str,
) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut fx = Fixture::new(whose).await;
    let shell = fx.shell(call).await;
    let result = fx
        .call_while(call, &shell, ApprovalAnswer::Approve, |fx| change(fx, call))
        .await;
    let heard = fx.heard().await;
    if !heard.is_empty() {
        wrong.push(format!("{call:?}, {what}: the server heard {heard:?}"));
    }
    match result {
        Err(error @ (AgentError::ChangedSinceAsked | AgentError::ReadOnly))
            if error.to_string() == why => {}
        other => wrong.push(format!("{call:?}, {what}: {other:?}")),
    }
    if fx.asked_again().await {
        wrong.push(format!("{call:?}, {what}: the person was asked twice"));
    }
    let [approval, refusal] = fx.last_two().await;
    if approval.entry.action != AuditAction::ApproveInApp
        || approval.entry.outcome != AuditOutcome::Done
        || !approval
            .entry
            .request
            .starts_with(&format!("{}: ", call.tool()))
        || (&approval.entry.connection, &approval.entry.cluster)
            != (&refusal.entry.connection, &refusal.entry.cluster)
        || approval.entry.inside != refusal.entry.inside
        || refusal.entry.action != call.action()
        || refusal.entry.outcome != AuditOutcome::Refused
        || refusal.entry.message != why
    {
        wrong.push(format!(
            "{call:?}, {what}: the audit has {approval:?} and {refusal:?}"
        ));
    }
    wrong
}

#[test]
fn a_call_approved_after_its_access_was_taken_away_runs_nothing() {
    assert_eq!(AgentError::ChangedSinceAsked.to_string(), REFUSAL);
    assert!(!REFUSAL.contains(MARKER));
    refused_after(
        Whose::Persons,
        &[
            ("its capability turned off", |fx, call| {
                let off = format!("{} = true", call.capability());
                assert!(EVERYTHING.contains(&off));
                fx.grant(&EVERYTHING.replace(&off, &format!("{} = false", call.capability())));
            }),
            ("every capability turned off", |fx, _| {
                fx.grant("approve_in_app = true\n");
            }),
            ("the file of agent access gone", |fx, _| {
                std::fs::remove_file(fx.personal.path().join(AGENTS_FILE)).unwrap();
            }),
            ("the file of agent access broken", |fx, _| {
                write(fx.personal.path(), AGENTS_FILE, "schema_version = ");
            }),
        ],
    );
}

#[test]
fn a_call_approved_after_its_server_changed_runs_nowhere() {
    refused_after(
        Whose::Persons,
        &[
            ("another port", |fx, _| {
                fx.server(&server_file(fx.other_port, "asked", &fx.identity, ""));
            }),
            ("another host", |fx, _| {
                let here = server_file(fx.port, "asked", &fx.identity, "");
                fx.server(&here.replace("127.0.0.1", "localhost"));
            }),
            ("another user", |fx, _| {
                fx.server(&server_file(fx.port, "root", &fx.identity, ""));
            }),
            ("another way to log in", |fx, _| {
                let here = server_file(fx.port, "asked", &fx.identity, "");
                fx.server(&here.replace("[\"key\"]", "[\"key\", \"agent\"]"));
            }),
            ("a route through another server", |fx, _| {
                write(
                    fx.personal.path(),
                    "tunnels/hop.toml",
                    &server_file(fx.other_port, "asked", &fx.identity, "")
                        .replace("schema_version = 1\n", "schema_version = 1\n\n[[hops]]\n"),
                );
                fx.server(&server_file(
                    fx.port,
                    "asked",
                    &fx.identity,
                    "tunnel = \"hop\"\n",
                ));
            }),
            ("its file broken", |fx, _| fx.server("schema_version = ")),
            ("its file gone", |fx, _| {
                std::fs::remove_file(fx.personal.path().join("servers").join("web.toml")).unwrap();
            }),
        ],
    );
}

#[test]
fn a_call_approved_after_its_folder_lost_its_trust_runs_nothing() {
    refused_after(
        Whose::Teams,
        &[
            ("the folder no longer trusted", |fx, _| {
                std::fs::remove_file(fx.personal.path().join("ssh").join("trusted-folders.toml"))
                    .unwrap();
            }),
            ("the server changed by a pull", |fx, _| {
                fx.server(&server_file(fx.other_port, "asked", &fx.identity, ""));
            }),
            ("the change trusted while the card waits", |fx, _| {
                fx.server(&server_file(fx.other_port, "asked", &fx.identity, ""));
                let roots = open_team_folders(fx.personal.path()).unwrap();
                Config::load(fx.personal.path(), &roots)
                    .trust_folder(&roots[0], &mut Saved::default())
                    .unwrap();
            }),
            ("the folder closed", |fx, _| {
                let roots = open_team_folders(fx.personal.path()).unwrap();
                close_team_folder(fx.personal.path(), &roots[0]).unwrap();
            }),
        ],
    );
}

/// Approval turned off while the card waits neither lets a refused call through nor asks an
/// approved one again; what the call is not about may change; and the servers do hear a call
/// that runs, so the silence the other tests ask for means something.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_runs_once_approved_when_only_what_it_is_not_about_changed() {
    let without_approval = |fx: &Fixture| {
        fx.grant(&EVERYTHING.replace("approve_in_app = true", "approve_in_app = false"));
    };
    for whose in [Whose::Persons, Whose::Teams] {
        for call in Call::ALL {
            let mut fx = Fixture::new(whose).await;
            let shell = fx.shell(call).await;
            let refused = fx
                .call_while(call, &shell, ApprovalAnswer::Refuse, without_approval)
                .await;
            assert!(
                matches!(refused, Err(AgentError::NotApproved { .. })),
                "{call:?}: {refused:?}"
            );
            assert_eq!(fx.heard().await, Vec::<String>::new(), "{call:?}");

            fx.grant(EVERYTHING);
            fx.reload();
            let ran = fx
                .call_while(call, &shell, ApprovalAnswer::Approve, |fx| {
                    without_approval(fx);
                    write(
                        fx.personal.path(),
                        "servers/another.toml",
                        &server_file(fx.other_port, "asked", &fx.identity, ""),
                    );
                })
                .await;
            assert!(
                !matches!(ran, Err(AgentError::ChangedSinceAsked)),
                "{call:?}: {ran:?}"
            );
            let heard = fx.heard().await;
            assert!(
                heard.iter().any(|what| what.starts_with(&call.heard())),
                "{call:?}: {heard:?}"
            );
            assert!(fx.other.all().is_empty());
            assert!(!fx.asked_again().await, "{call:?}: asked twice");
        }
    }
}

/// A shell whose access was taken away, or whose server changed, while its input waited is
/// closed: called again, the person would be asked about the server as it is now, and the input
/// typed into a shell on what it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_that_changed_while_its_input_waited_is_closed() {
    let changes: [(&str, Change); 2] = [
        ("access", |fx, _| {
            fx.grant("run_commands = true\napprove_in_app = true\n");
        }),
        ("server", |fx, _| {
            fx.server(&server_file(fx.other_port, "asked", &fx.identity, ""));
        }),
    ];
    for (what, change) in changes {
        let mut fx = Fixture::new(Whose::Persons).await;
        let shell = fx.shell(Call::Type).await;
        let refused = fx
            .call_while(Call::Type, &shell, ApprovalAnswer::Approve, |fx| {
                change(fx, Call::Type);
            })
            .await;
        assert!(
            matches!(refused, Err(AgentError::ChangedSinceAsked)),
            "{what}: {refused:?}"
        );
        fx.grant(EVERYTHING);
        fx.reload();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let gone = fx
            .core
            .agent_send_input(
                &*fx.store,
                CLIENT,
                &shell,
                "again\n",
                &[],
                Withdrawal::never(),
            )
            .await;
        assert!(
            matches!(gone, Err(AgentError::ShellEnded { .. })),
            "{what}: {gone:?}"
        );
        assert!(
            !fx.asked_again().await,
            "{what}: asked about a closed shell"
        );
        assert_eq!(fx.heard().await, Vec::<String>::new(), "{what}");
    }
}

/// A pod's call is about its cluster entry too: another context, namespace, selector or way to
/// reach it is another place (ADR-039).
#[test]
fn a_call_in_a_pod_approved_after_its_cluster_entry_changed_runs_nowhere() {
    fn entry(fx: &Fixture, text: &str) {
        write(fx.personal.path(), "clusters/shop.toml", text);
    }
    refused_each(
        Whose::Persons,
        &[Call::RunInPod, Call::WriteInPod],
        &[
            ("another context", |fx, _| {
                entry(fx, &CLUSTER.replace("\"c\"", "\"prod\""));
            }),
            ("another namespace", |fx, _| {
                entry(fx, &CLUSTER.replace("\"n\"", "\"other\""));
            }),
            ("other pods", |fx, _| {
                entry(fx, &format!("{CLUSTER}selector = {{ app = \"other\" }}\n"));
            }),
            ("this machine's kubectl", |fx, _| {
                entry(fx, &CLUSTER.replace("server = \"web\"\n", ""));
            }),
            ("its file gone", |fx, _| {
                std::fs::remove_file(fx.personal.path().join("clusters").join("shop.toml"))
                    .unwrap();
            }),
        ],
        REFUSAL,
    );
}

// --- What holds for every agent (ADR-039) -----------------------------------------------------

/// What the agent reads and the audit keeps with every agent read-only.
const READ_ONLY: &str = "the person made every agent read-only in SpelaionSSH: until they turn it \
                         off, nothing that runs a command, writes a file or uses a shell is \
                         allowed, on any server, container or pod. Nothing ran; reading files and \
                         listing work where they are turned on";

/// Read-only turned on while a card waits: approved, the call still runs nothing, and says why.
#[test]
fn a_call_approved_after_every_agent_was_made_read_only_runs_nothing() {
    assert_eq!(AgentError::ReadOnly.to_string(), READ_ONLY);
    refused_each(
        Whose::Persons,
        &Call::ALL,
        &[("read-only", |fx, _| {
            fx.grant_under("read_only = true\n", EVERYTHING);
        })],
        READ_ONLY,
    );
}

/// With every agent read-only, everything that runs, writes or types is refused at once: nobody
/// is asked, whatever else is on, and the server hears nothing. Named or not, visible or not,
/// the answer is the same.
#[tokio::test(flavor = "multi_thread")]
async fn with_every_agent_read_only_nothing_runs_and_nobody_is_asked() {
    for lines in [
        EVERYTHING.to_owned(),
        EVERYTHING.replace("approve_in_app = true", ""),
        String::new(),
    ] {
        for call in Call::ALL {
            let mut fx = Fixture::new(Whose::Persons).await;
            let shell = fx.shell(call).await;
            fx.grant_under("read_only = true\n", &lines);
            fx.reload();
            fx.heard.clear();
            let refused = fx.make(call, &shell).await.unwrap();
            assert_eq!(refused, Err(AgentError::ReadOnly), "{call:?}");
            assert_eq!(fx.heard().await, Vec::<String>::new(), "{call:?}");
            assert!(!fx.asked_again().await, "{call:?}: asked");
            let refusal = fx.store.audit(1).await.unwrap().remove(0);
            assert_eq!(refusal.entry.action, call.action());
            assert_eq!(refusal.entry.outcome, AuditOutcome::Refused);
            assert_eq!(refusal.entry.message, READ_ONLY);
        }
    }
    // One there is no such server, container host, cluster or shell for says no more.
    let fx = Fixture::new(Whose::Persons).await;
    fx.grant_under("read_only = true\n", EVERYTHING);
    fx.reload();
    let ghost = fx
        .core
        .agent_run_command(
            &*fx.store,
            CLIENT,
            ConnectionKey::personal(ConnectionId::new("ghost")),
            "id",
            CommandLimits::default(),
            Withdrawal::never(),
        )
        .await;
    assert_eq!(ghost.unwrap_err(), AgentError::ReadOnly);
    let no_shell = fx.make(Call::Type, "shell-99").await.unwrap();
    assert_eq!(no_shell, Err(AgentError::ReadOnly));
}

/// Reading and listing stay as they were given; a shell open when read-only comes on is closed at
/// its next call, reading its screen included, and close_shell still closes one.
#[tokio::test(flavor = "multi_thread")]
async fn read_only_leaves_reading_and_closes_an_open_shell_at_its_next_call() {
    let mut fx = Fixture::new(Whose::Persons).await;
    let read = fx.shell(Call::Type).await;
    let closed = fx.shell(Call::Type).await;
    fx.grant_under("read_only = true\n", EVERYTHING);
    fx.reload();
    fx.heard.clear();
    let opened = fx.core.agent_open_shell(&*fx.store, CLIENT, fx.key()).await;
    assert_eq!(opened.unwrap_err(), AgentError::ReadOnly);
    // Closing one needs nothing.
    fx.core
        .agent_close_shell(&*fx.store, CLIENT, &closed)
        .await
        .unwrap();
    let screen = |shell: String| {
        let (core, store) = (fx.core.clone(), fx.store.clone());
        async move {
            core.agent_read_screen(
                &*store,
                CLIENT,
                &shell,
                WaitFor::Nothing,
                Duration::from_secs(1),
            )
            .await
        }
    };
    assert_eq!(
        screen(read.clone()).await.unwrap_err(),
        AgentError::ReadOnly
    );
    assert_eq!(fx.heard().await, Vec::<String>::new());

    // Reading files reaches the server, and what is listed is what is left.
    let _ = fx
        .core
        .agent_read_file(
            &*fx.store,
            CLIENT,
            fx.key(),
            "/etc/hostname",
            FileLimits::default(),
        )
        .await;
    assert!(
        fx.heard()
            .await
            .iter()
            .any(|what| what.starts_with("subsystem")),
    );
    let visible = fx.core.agent_visible(&*fx.store, CLIENT).await.unwrap();
    assert!(visible.rules.read_only);
    let left = visible.servers[0].access;
    assert!(left.read_files && !left.run_commands && !left.write_files && !left.interactive_shells);
    assert!(!visible.servers[0].containers.run_commands);
    assert!(!visible.clusters[0].1.write_files);

    // Turned off, the shell is gone and the boxes count again.
    fx.grant(EVERYTHING);
    fx.reload();
    let ended = screen(read).await;
    match ended {
        Err(AgentError::ShellEnded { why, .. }) => {
            assert!(why.contains("read-only"), "{why}");
        }
        other => panic!("{other:?}"),
    }
    let made = fx
        .call_while(Call::Run, "", ApprovalAnswer::Approve, |_| {})
        .await;
    assert!(made.is_ok(), "{made:?}");
}

/// "Every write" alone asks for each call that runs, writes or types, wherever it is, naming the
/// place; and once, though the server asks by itself too. Reading and opening a shell do not ask.
#[tokio::test(flavor = "multi_thread")]
async fn every_write_is_asked_once_wherever_it_is_and_names_the_place() {
    let alone = EVERYTHING.replace("approve_in_app = true\n", "");
    for lines in [alone.as_str(), EVERYTHING] {
        for call in Call::ALL {
            let mut fx = Fixture::new(Whose::Persons).await;
            let every = if lines == EVERYTHING {
                ""
            } else {
                "approve_every_write = true\n"
            };
            fx.grant_under(every, lines);
            fx.reload();
            let shell = fx.shell(call).await;
            fx.heard.clear();
            let made = fx.make(call, &shell);
            let question = loop {
                match fx.notices.recv().await.unwrap() {
                    ApprovalNotice::Asked(request) => break *request,
                    ApprovalNotice::Ended { .. } => {}
                }
            };
            assert_eq!(fx.heard().await, Vec::<String>::new(), "{call:?}");
            let expected = match call {
                Call::Run | Call::Write | Call::Type => ApprovalTarget::Server {
                    connection: fx.key(),
                    name: "web".to_owned(),
                },
                Call::RunInContainer | Call::WriteInContainer => ApprovalTarget::Container {
                    connection: fx.key(),
                    name: "web".to_owned(),
                    engine: None,
                    container: "app".to_owned(),
                },
                Call::RunInPod | Call::WriteInPod => ApprovalTarget::Pod {
                    cluster: fx.cluster(),
                    name: "shop".to_owned(),
                    pod: "app-1".to_owned(),
                    container: (call == Call::RunInPod).then(|| "app".to_owned()),
                },
            };
            assert_eq!(question.target, expected);
            // Another call at the same place waits for this one's answer: it is not asked.
            let beside = match call {
                Call::Run | Call::Write | Call::Type => Call::RunInContainer,
                Call::RunInContainer | Call::WriteInContainer => Call::Run,
                Call::RunInPod | Call::WriteInPod => Call::WriteInPod,
            };
            match fx.make(beside, "").await.unwrap() {
                Err(AgentError::NotApproved { why, .. }) => {
                    assert!(why.contains("another call there is waiting"), "{why}");
                }
                other => panic!("{call:?}: {other:?}"),
            }
            fx.endpoint
                .answer(&question.id, ApprovalAnswer::Approve)
                .unwrap();
            let _ = made.await.unwrap();
            let heard = fx.heard().await;
            assert!(
                heard.iter().any(|what| what.starts_with(&call.heard())),
                "{call:?}: {heard:?}"
            );
            assert!(!fx.asked_again().await, "{call:?}: asked twice");
        }
    }
}

// --- The server changed under an open shell, with no card waiting -----------------------------

/// What the agent reads and the audit keeps of a shell whose server is another one now.
const ANOTHER_SERVER: &str = "shell-1 has ended: its server's address, the way to it or how it \
                              logs in changed since the shell was opened, so it was closed. \
                              Nothing typed into it is sent again anywhere; open_shell opens a \
                              new one";

/// The files before the shell opens, and what is done to them once it is open.
#[derive(Clone, Copy)]
struct UnderAShell {
    what: &'static str,
    before: fn(&Fixture),
    change: fn(&Fixture),
}

/// How the agent calls: whether its input is approved in the app, and whether it reads the
/// screen first, which nobody is asked about.
#[derive(Debug, Clone, Copy)]
struct How {
    approved: bool,
    reads_first: bool,
}

const HOW: [How; 3] = [
    How {
        approved: true,
        reads_first: false,
    },
    How {
        approved: false,
        reads_first: false,
    },
    How {
        approved: true,
        reads_first: true,
    },
];

impl How {
    fn grant(self, fx: &Fixture) {
        fx.grant(&EVERYTHING.replace(
            "approve_in_app = true",
            &format!("approve_in_app = {}", self.approved),
        ));
    }
}

impl Fixture {
    /// The server as the files say it now.
    fn resolved(&self) -> spelaionssh_config::ResolvedConnection {
        let roots = open_team_folders(self.personal.path()).unwrap();
        Config::load(self.personal.path(), &roots)
            .resolve(&self.key())
            .unwrap()
    }

    /// The server's own file, here and with `user`, and `more` at its end.
    fn here(&self, user: &str, more: &str) -> String {
        server_file(self.port, user, &self.identity, more)
    }

    /// The network profile `hop`: through the other server, as `user`.
    fn hop(&self, user: &str) {
        write(
            self.personal.path(),
            "tunnels/hop.toml",
            &server_file(self.other_port, user, &self.identity, "")
                .replace("schema_version = 1\n", "schema_version = 1\n\n[[hops]]\n"),
        );
    }

    /// The team folder's `known_hosts`, with the server's right key, trusted.
    fn team_known_hosts(&self) {
        let known = std::fs::read_to_string(self.personal.path().join("known_hosts")).unwrap();
        write(self.team.path(), ".spelaion/known_hosts", &known);
        open_team_folder(self.personal.path(), self.team.path()).unwrap();
        let roots = open_team_folders(self.personal.path()).unwrap();
        Config::load(self.personal.path(), &roots)
            .trust_folder(&roots[0], &mut Saved::default())
            .unwrap();
    }

    fn close_the_team_folder(&self) {
        let roots = open_team_folders(self.personal.path()).unwrap();
        close_team_folder(self.personal.path(), &roots[0]).unwrap();
    }

    /// Types into `shell`, which must end before anyone is asked: a question fails the test at
    /// once. The call has no time to end in, since its audit entry is written to the disk.
    // As `call_while`.
    #[allow(clippy::result_large_err)]
    async fn type_unasked(&mut self, shell: &str) -> Result<(), AgentError> {
        let mut made = self.make(Call::Type, shell);
        loop {
            tokio::select! {
                ended = &mut made => return ended.unwrap(),
                notice = self.notices.recv() => match notice.expect("the endpoint is open") {
                    ApprovalNotice::Asked(_) => panic!("refused, not asked about"),
                    ApprovalNotice::Ended { .. } => {}
                },
            }
        }
    }

    // As `call_while`.
    #[allow(clippy::result_large_err)]
    async fn read_screen(&self, shell: &str) -> Result<(), AgentError> {
        self.core
            .agent_read_screen(
                &*self.store,
                CLIENT,
                shell,
                WaitFor::Nothing,
                Duration::from_secs(1),
            )
            .await
            .map(drop)
    }
}

/// Runs `one` for each of `cases`, each called in every way of [`HOW`], as [`refused_each`] does.
fn under_a_shell<Fut: Future<Output = ()>>(
    whose: Whose,
    cases: &[UnderAShell],
    one: impl Fn(Fixture, How, UnderAShell) -> Fut + Copy + Send + Sync,
) {
    std::thread::scope(|scope| {
        for case in cases {
            for how in HOW {
                std::thread::Builder::new()
                    .name(format!("{}, {how:?}", case.what))
                    .spawn_scoped(scope, move || {
                        tokio::runtime::Builder::new_multi_thread()
                            .worker_threads(2)
                            .enable_all()
                            .build()
                            .unwrap()
                            .block_on(async {
                                let fx = Fixture::new(whose).await;
                                (case.before)(&fx);
                                how.grant(&fx);
                                fx.reload();
                                one(fx, how, *case).await;
                            });
                    })
                    .unwrap();
            }
        }
    });
}

/// The server changed: the next call on the shell is refused, whichever it is, nobody is asked,
/// nothing reaches either server, and the shell stays closed though the change is undone.
async fn another_server_ends_the_shell(mut fx: Fixture, how: How, case: UnderAShell) {
    let shell = fx.shell(Call::Type).await;
    assert_eq!(shell, "shell-1");
    let opened_on = fx.resolved();
    (case.change)(&fx);
    fx.reload();
    assert_ne!(fx.resolved(), opened_on, "the change changes nothing");
    fx.heard.clear();
    fx.other.clear();

    let made = if how.reads_first {
        fx.read_screen(&shell).await
    } else {
        fx.type_unasked(&shell).await
    };
    let refused = made.expect_err("the server is another one");
    assert!(matches!(refused, AgentError::ShellEnded { .. }));
    assert_eq!(refused.to_string(), ANOTHER_SERVER);
    let entry = fx.store.audit(1).await.unwrap().remove(0).entry;
    assert_eq!(entry.outcome, AuditOutcome::Refused);
    assert_eq!(entry.message, ANOTHER_SERVER);
    assert_eq!(
        entry.action,
        if how.reads_first {
            AuditAction::ReadScreen
        } else {
            AuditAction::SendInput
        }
    );
    assert_eq!(fx.heard().await, Vec::<String>::new());

    // Undone, the shell is still gone.
    fx.server(&fx.here("asked", ""));
    (case.before)(&fx);
    fx.reload();
    assert_eq!(fx.resolved(), opened_on);
    let again = fx.make(Call::Type, &shell).await.unwrap();
    assert_eq!(again.unwrap_err().to_string(), ANOTHER_SERVER);
    assert_eq!(fx.heard().await, Vec::<String>::new());
    assert!(!fx.asked_again().await, "the person was asked");
}

#[test]
fn a_shell_whose_server_became_another_one_is_closed_before_anyone_is_asked() {
    let nothing: fn(&Fixture) = |_| {};
    let cases = [
        UnderAShell {
            what: "another port",
            before: nothing,
            change: |fx| fx.server(&server_file(fx.other_port, "asked", &fx.identity, "")),
        },
        UnderAShell {
            what: "another host",
            before: nothing,
            change: |fx| fx.server(&fx.here("asked", "").replace("127.0.0.1", "localhost")),
        },
        UnderAShell {
            what: "another user",
            before: nothing,
            change: |fx| fx.server(&fx.here("root", "")),
        },
        UnderAShell {
            what: "another way to log in",
            before: nothing,
            change: |fx| {
                fx.server(
                    &fx.here("asked", "")
                        .replace("[\"key\"]", "[\"key\", \"agent\"]"),
                );
            },
        },
        UnderAShell {
            what: "another user from the folder it inherits",
            before: |fx| {
                fx.server(&fx.here("asked", "").replace("user = \"asked\"\n", ""));
                write(
                    fx.personal.path(),
                    "servers/_folder.toml",
                    "schema_version = 1\nuser = \"asked\"\n",
                );
            },
            change: |fx| {
                write(
                    fx.personal.path(),
                    "servers/_folder.toml",
                    "schema_version = 1\nuser = \"root\"\n",
                );
            },
        },
        UnderAShell {
            what: "a route through another server",
            before: |fx| fx.hop("asked"),
            change: |fx| fx.server(&fx.here("asked", "tunnel = \"hop\"\n")),
        },
        UnderAShell {
            what: "another user on a hop of the profile it names",
            before: |fx| {
                fx.hop("asked");
                fx.server(&fx.here("asked", "tunnel = \"hop\"\n"));
            },
            change: |fx| fx.hop("root"),
        },
        UnderAShell {
            what: "ports to knock on first",
            before: nothing,
            change: |fx| fx.server(&fx.here("asked", "knock = [{ port = 7000 }]\n")),
        },
        UnderAShell {
            what: "legacy algorithms turned off",
            before: |fx| fx.server(&fx.here("asked", "legacy_algorithms = true\n")),
            change: |fx| fx.server(&fx.here("asked", "")),
        },
        UnderAShell {
            what: "a container of it",
            before: nothing,
            change: |fx| fx.server(&fx.here("asked", "[container]\nname = \"app\"\n")),
        },
    ];
    under_a_shell(Whose::Persons, &cases, another_server_ends_the_shell);
}

/// A pull that changes a team's server, trusted before the agent's next call: the gate lets the
/// new one through, and the shell is still on the old one.
#[test]
fn a_shell_whose_team_server_was_changed_and_trusted_again_is_closed() {
    let cases = [UnderAShell {
        what: "changed by a pull and trusted",
        before: |_| {},
        change: |fx| {
            fx.server(&server_file(fx.other_port, "asked", &fx.identity, ""));
            let roots = open_team_folders(fx.personal.path()).unwrap();
            Config::load(fx.personal.path(), &roots)
                .trust_folder(&roots[0], &mut Saved::default())
                .unwrap();
        },
    }];
    under_a_shell(Whose::Teams, &cases, |mut fx, how, case| async move {
        // Undone, a team's file is a change to trust again: only the refusal is looked at here.
        let shell = fx.shell(Call::Type).await;
        (case.change)(&fx);
        fx.reload();
        fx.heard.clear();
        fx.other.clear();
        let made = if how.reads_first {
            fx.read_screen(&shell).await
        } else {
            fx.type_unasked(&shell).await
        };
        assert_eq!(made.unwrap_err().to_string(), ANOTHER_SERVER);
        assert_eq!(fx.heard().await, Vec::<String>::new());
    });
}

/// What does not change where the shell is, the way to it or as whom it runs leaves it open: a
/// program may be running in it.
#[test]
fn a_shell_stays_open_when_only_what_it_is_not_about_changed() {
    let nothing: fn(&Fixture) = |_| {};
    let cases = [
        UnderAShell {
            what: "its name",
            before: nothing,
            change: |fx| fx.server(&fx.here("asked", "name = \"Web\"\n")),
        },
        UnderAShell {
            what: "its colors",
            before: nothing,
            change: |fx| fx.server(&fx.here("asked", "[terminal]\nscheme = \"dark\"\n")),
        },
        UnderAShell {
            what: "its sessions",
            before: nothing,
            change: |fx| {
                fx.server(&fx.here("asked", "[session]\nlogin_commands = [\"id\"]\n"));
            },
        },
        UnderAShell {
            what: "its forwards",
            before: nothing,
            change: |fx| {
                fx.server(&fx.here("asked", "[[forwards]]\ntype = \"dynamic\"\nport = 1080\n"));
            },
        },
        UnderAShell {
            what: "its keep-alive",
            before: nothing,
            change: |fx| fx.server(&fx.here("asked", "keepalive_interval = 7\n")),
        },
        UnderAShell {
            what: "a team folder with known_hosts opened",
            before: |fx| fx.close_the_team_folder(),
            change: |fx| fx.team_known_hosts(),
        },
        UnderAShell {
            what: "a team folder with known_hosts closed",
            before: |fx| fx.team_known_hosts(),
            change: |fx| fx.close_the_team_folder(),
        },
    ];
    under_a_shell(Whose::Persons, &cases, |mut fx, how, case| async move {
        let shell = fx.shell(Call::Type).await;
        let opened_on = fx.resolved();
        (case.change)(&fx);
        fx.reload();
        assert_ne!(fx.resolved(), opened_on, "the change changes nothing");
        if how.reads_first {
            fx.read_screen(&shell).await.unwrap();
        }
        let typed = if how.approved {
            fx.call_while(Call::Type, &shell, ApprovalAnswer::Approve, |_| {})
                .await
        } else {
            fx.heard.clear();
            fx.make(Call::Type, &shell).await.unwrap()
        };
        assert_eq!(typed, Ok(()));
        let heard = fx.heard().await;
        assert!(
            heard[0].starts_with(&Call::Type.heard()),
            "typed into the same shell, with no new login: {heard:?}"
        );
    });
}

/// The refusal says to open another one, and that one is on the server as it is now.
#[tokio::test(flavor = "multi_thread")]
async fn a_shell_opened_after_the_refusal_is_on_the_new_server() {
    let mut fx = Fixture::new(Whose::Persons).await;
    let old = fx.shell(Call::Type).await;
    fx.server(&server_file(fx.other_port, "asked", &fx.identity, ""));
    fx.reload();
    assert_eq!(
        fx.read_screen(&old).await.unwrap_err().to_string(),
        ANOTHER_SERVER
    );
    let new = fx.shell(Call::Type).await;
    assert_ne!(new, old);
    fx.call_while(Call::Type, &new, ApprovalAnswer::Approve, |_| {})
        .await
        .unwrap();
    fx.heard().await;
    assert_eq!(fx.heard.all(), Vec::<String>::new());
    assert!(fx.other.all()[0].starts_with(&Call::Type.heard()));
}
