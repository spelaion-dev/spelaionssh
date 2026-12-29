//! A command on a server that keeps the connection up and never answers (SSH-333): the time
//! limit and Stop end it all the same, whichever request the server leaves unanswered. What
//! ends that way is a command that timed out or was stopped, never one that did not start: once
//! it was asked for, it may have run. An SSH server of this file's own does it, so
//! these tests run everywhere.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Pty};
use spelaionssh_config::{AGENTS_FILE, ConnectionId};
use spelaionssh_core::agents::{CommandExit, CommandLimits};
use spelaionssh_core::approval::Withdrawal;
use spelaionssh_core::runner::{
    Asking, Confirmation, RunId, RunOptions, RunState, RunSummary, ServerState,
};
use spelaionssh_core::{
    AnotherConnection, Config, ConnectionKey, Core, HostInfo, Interaction, KnownHosts, Secret,
    SecretRequest,
};
use spelaionssh_store::{AuditOutcome, FILE_NAME, Store};
use tokio::sync::mpsc;

/// How long a wait that must end may take: far longer than [`SHORT`], far shorter than [`LONG`].
const LIMIT: Duration = Duration::from_secs(15);
/// The time limit of a command that must end at it.
const SHORT: Duration = Duration::from_secs(1);
/// The time limit of a command that only Stop may end.
const LONG: Duration = Duration::from_secs(600);

/// The request the server never answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Silent {
    Terminal,
    Command,
}

struct Ssh {
    silent: Silent,
    /// Told when the request that gets no answer has come.
    reached: mpsc::UnboundedSender<Silent>,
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
        match self.silent {
            Silent::Terminal => {
                let _ = self.reached.send(Silent::Terminal);
                Ok(())
            }
            Silent::Command => session.channel_success(channel),
        }
    }

    async fn exec_request(
        &mut self,
        _channel: ChannelId,
        _command: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let _ = self.reached.send(Silent::Command);
        Ok(())
    }
}

/// The server knows its key and the login is by key: nobody is asked anything.
struct Nobody;

#[async_trait]
impl Interaction for Nobody {
    async fn confirm_unknown_host(&self, _host: &HostInfo) -> bool {
        false
    }

    async fn ask_secret(&self, _request: &SecretRequest) -> Option<Secret> {
        None
    }

    async fn confirm_another_connection(&self, _request: &AnotherConnection) -> bool {
        false
    }
}

struct Fixture {
    core: Core,
    dir: spelaionssh_testing::Folder,
    reached: mpsc::UnboundedReceiver<Silent>,
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn web() -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new("web"))
}

/// The person's server `web`, where agents may run commands, on a server silent at `silent`.
async fn fixture(silent: Silent) -> Fixture {
    let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[7; 32]));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        ..Default::default()
    });
    let (told, reached) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let handler = Ssh {
                silent,
                reached: told.clone(),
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
    write(
        root,
        "servers/web.toml",
        &format!(
            "schema_version = 1\nname = \"Web\"\nhost = \"127.0.0.1\"\nport = {port}\n\
             user = \"u\"\nauth = [\"key\"]\nidentity_file = '{}'\n",
            identity.display()
        ),
    );
    write(
        root,
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"web\"\nrun_commands = true\n",
    );
    let public = host_key.public_key().to_openssh().unwrap();
    let public: Vec<&str> = public.split_whitespace().take(2).collect();
    let known = root.join("known_hosts");
    std::fs::write(&known, format!("[127.0.0.1]:{port} {}\n", public.join(" "))).unwrap();
    let core = Core::new(
        Config::load(root, &[]),
        KnownHosts {
            team_files: Vec::new(),
            user_file: None,
            app_file: known,
        },
    );
    Fixture { core, dir, reached }
}

impl Fixture {
    fn start(&self, terminal: bool, timeout: Duration) -> RunId {
        let asking: Asking =
            Arc::new(|_: &ConnectionKey| -> Arc<dyn Interaction> { Arc::new(Nobody) });
        let options = RunOptions {
            terminal,
            limits: CommandLimits {
                timeout,
                ..RunOptions::default().limits
            },
            ..RunOptions::default()
        };
        self.core
            .start_run(&[web()], "echo hi", options, Confirmation::Servers, asking)
            .expect("started")
    }

    /// The server got the request it leaves unanswered.
    async fn reached(&mut self, silent: Silent) {
        let got = tokio::time::timeout(LIMIT, self.reached.recv())
            .await
            .expect("the request reaches the server");
        assert_eq!(got, Some(silent));
    }

    async fn ended(&self, id: RunId) -> RunSummary {
        let mut changes = self.core.runs().subscribe();
        let deadline = tokio::time::Instant::now() + LIMIT;
        loop {
            let summary = self.core.runs().get(id).expect("the run is kept");
            if summary.state == RunState::Ended {
                return summary;
            }
            if tokio::time::timeout_at(deadline, changes.recv())
                .await
                .is_err()
            {
                panic!("the run never ended: {summary:#?}");
            }
        }
    }

    async fn ends_at_its_limit(mut self, silent: Silent, terminal: bool) {
        let id = self.start(terminal, SHORT);
        self.reached(silent).await;
        let summary = self.ended(id).await;
        let ServerState::Finished(finished) = &summary.rows[0].state else {
            panic!("it may have run, so it is a command that timed out: {summary:#?}");
        };
        assert!(finished.timed_out, "{summary:#?}");
        assert_eq!(finished.exit, CommandExit::Unknown);
    }

    async fn ends_at_stop(mut self, silent: Silent, terminal: bool) {
        let id = self.start(terminal, LONG);
        self.reached(silent).await;
        self.core.runs().stop(id);
        let summary = self.ended(id).await;
        assert!(
            matches!(summary.rows[0].state, ServerState::Stopped { .. }),
            "{summary:#?}"
        );
    }
}

#[tokio::test]
async fn a_run_ends_at_its_limit_when_the_server_never_answers_the_command() {
    let silent = Silent::Command;
    fixture(silent).await.ends_at_its_limit(silent, false).await;
}

#[tokio::test]
async fn a_run_ends_at_its_limit_when_the_server_never_answers_for_its_terminal() {
    let silent = Silent::Terminal;
    fixture(silent).await.ends_at_its_limit(silent, true).await;
}

#[tokio::test]
async fn stop_ends_a_run_whose_server_never_answers_the_command() {
    let silent = Silent::Command;
    fixture(silent).await.ends_at_stop(silent, false).await;
}

#[tokio::test]
async fn stop_ends_a_run_whose_server_never_answers_for_its_terminal() {
    let silent = Silent::Terminal;
    fixture(silent).await.ends_at_stop(silent, true).await;
}

#[tokio::test]
async fn an_agent_s_command_ends_at_its_limit_and_is_audited_when_the_server_never_answers() {
    let mut fixture = fixture(Silent::Command).await;
    let store = Store::open(fixture.dir.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    let limits = CommandLimits {
        timeout: SHORT,
        ..CommandLimits::default()
    };
    let call = fixture.core.agent_run_command(
        &store,
        "test-agent 1.0",
        web(),
        "echo hi",
        limits,
        Withdrawal::never(),
    );
    let output = tokio::time::timeout(LIMIT, call)
        .await
        .expect("the call ends")
        .expect("a command that timed out is a result");
    fixture.reached(Silent::Command).await;
    assert!(output.timed_out);
    assert_eq!(output.exit, CommandExit::Unknown);
    let entries = store.audit(10).await.unwrap();
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].entry.outcome, AuditOutcome::Done, "{entries:?}");
    assert!(
        entries[0].entry.message.contains("timed out"),
        "{entries:?}"
    );
}
