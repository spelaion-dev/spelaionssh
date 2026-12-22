//! What an approval lets through (ADR-034, ADR-039's point 3): the call as it was when the
//! person was asked. While the card waits, these tests take the server's agent access away,
//! change the server or stop trusting its folder, in the files alone, as another process does,
//! and then approve: nothing may run. An SSH server of this file's own writes down everything it
//! is asked, so a call that reached it at all would be seen; a second one, with the same key, is
//! where a changed server leads.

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
    AGENTS_FILE, ConnectionId, close_team_folder, open_team_folder, open_team_folders,
};
use spelaionssh_core::agent_shells::WaitFor;
use spelaionssh_core::agents::{AgentError, CommandLimits, FileLimits};
use spelaionssh_core::approval::{
    ApprovalAnswer, ApprovalEndpoint, ApprovalLimits, ApprovalNotice, ApprovalNotices, Withdrawal,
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
        session.channel_success(channel)?;
        session.data(channel, b"$ ".to_vec())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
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
                if let Ok(session) = russh::server::run_stream(config, socket, Ssh { heard }).await
                {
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
}

impl Call {
    const ALL: [Call; 3] = [Call::Run, Call::Write, Call::Type];

    /// The capability it needs, as `agents.toml` writes it.
    fn capability(self) -> &'static str {
        match self {
            Call::Run => "run_commands",
            Call::Write => "write_files",
            Call::Type => "interactive_shells",
        }
    }

    fn action(self) -> AuditAction {
        match self {
            Call::Run => AuditAction::RunCommand,
            Call::Write => AuditAction::WriteFile,
            Call::Type => AuditAction::SendInput,
        }
    }
}

/// Whose server the call is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    Persons,
    Teams,
}

struct Fixture {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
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
        let personal = tempfile::tempdir().unwrap();
        let team = tempfile::tempdir().unwrap();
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
        core.set_approval_limits(ApprovalLimits {
            answer_within: Duration::from_secs(20),
            connect_within: Duration::from_secs(5),
        });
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

    /// Writes what agents may do on the server: `lines` of its entry.
    fn grant(&self, lines: &str) {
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
            &format!("schema_version = 1\n\n[[access]]\n{folder}server = \"web\"\n{lines}"),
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
            Call::Run | Call::Write => String::new(),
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
        let (core, store, key) = (self.core.clone(), self.store.clone(), self.key());
        let shell = shell.to_owned();
        let mut made = tokio::spawn(async move {
            match call {
                Call::Run => core
                    .agent_run_command(
                        &*store,
                        CLIENT,
                        key,
                        &format!("touch {MARKER}"),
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
                        &format!("/tmp/{MARKER}"),
                        b"content".to_vec(),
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
                        &format!("touch {MARKER}\n"),
                        &[],
                        Withdrawal::never(),
                    )
                    .await
                    .map(drop),
            }
        });
        let question = tokio::select! {
            question = self.asked() => question,
            ended = &mut made => panic!("{call:?} ended before the person was asked: {ended:?}"),
        };
        meanwhile(self);
        self.endpoint.answer(&question, answer).unwrap();
        made.await.unwrap()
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

const EVERYTHING: &str = "run_commands = true\nread_files = true\nwrite_files = true\n\
                          interactive_shells = true\napprove_in_app = true\n";

/// A change made to the files while the call's card waits.
type Change = fn(&Fixture, Call);

/// Makes every call with each of `changes` done to the files while its card waits, approves it,
/// and says each that was not refused as it must be. They run at once, each with a fixture and
/// a runtime of its own: a fixture flushes its files to the disk on the thread it runs on, and
/// on a shared runtime the slow flushes of some would hold every worker while the question of
/// another waits for one, past the time the core gives the app to prove its key.
fn refused_after(whose: Whose, changes: &[(&'static str, Change)]) {
    let wrong: Vec<String> = std::thread::scope(|scope| {
        let mut cases = Vec::new();
        for call in Call::ALL {
            for (what, change) in changes.iter().copied() {
                let case = scope.spawn(move || {
                    tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                        .unwrap()
                        .block_on(refused_after_one(whose, call, what, change))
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
async fn refused_after_one(whose: Whose, call: Call, what: &str, change: Change) -> Vec<String> {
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
        Err(AgentError::ChangedSinceAsked) => {}
        other => wrong.push(format!("{call:?}, {what}: {other:?}")),
    }
    if fx.asked_again().await {
        wrong.push(format!("{call:?}, {what}: the person was asked twice"));
    }
    let [approval, refusal] = fx.last_two().await;
    if approval.entry.action != AuditAction::ApproveInApp
        || approval.entry.outcome != AuditOutcome::Done
        || refusal.entry.action != call.action()
        || refusal.entry.outcome != AuditOutcome::Refused
        || refusal.entry.message != REFUSAL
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
            let expected = match call {
                Call::Run => format!("ran touch {MARKER}"),
                Call::Write => "subsystem sftp".to_owned(),
                Call::Type => format!("typed touch {MARKER}"),
            };
            assert!(
                heard.iter().any(|what| what.starts_with(&expected)),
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
