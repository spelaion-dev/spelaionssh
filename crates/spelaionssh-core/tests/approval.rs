//! Approval in the app (ADR-034), from the side of an agent's call that would get through
//! unapproved. No SSH server is needed: the server is a TCP port that counts who knocks, so an
//! unapproved call that reached it at all would be seen, and an approved one is seen arriving
//! (and failing, as nothing there speaks SSH).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaionssh_config::{AGENTS_FILE, ConnectionId};
use spelaionssh_core::agents::{AgentError, CommandLimits, FileLimits};
use spelaionssh_core::approval::{
    ApprovalAnswer, ApprovalCall, ApprovalEnded, ApprovalEndpoint, ApprovalLimits, ApprovalNotice,
    ApprovalNotices, ApprovalRequest, NotWaiting, Withdrawal,
};
use spelaionssh_core::secrets::{Keychain, KeychainError};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts, Secret};
use spelaionssh_store::{AuditAction, AuditOutcome, AuditRecord, FILE_NAME, Store};
use tokio::sync::oneshot;

const PASSWORD: &str = "hunter2-never-asked-for";

struct MemoryKeychain(Mutex<HashMap<String, String>>);

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(self.0.lock().unwrap().get(entry).cloned().map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        self.0
            .lock()
            .unwrap()
            .insert(entry.into(), secret.expose().into());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.0.lock().unwrap().remove(entry);
        Ok(())
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A server `asks` whose calls the person approves in the app, and `free` beside it that asks
/// nothing, both at a port that counts who knocks.
struct Fixture {
    personal: tempfile::TempDir,
    core: Core,
    store: Store,
    knocks: Arc<AtomicUsize>,
}

impl Fixture {
    async fn new() -> Self {
        let personal = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let knocks = Arc::new(AtomicUsize::new(0));
        let counted = knocks.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                drop(socket);
            }
        });
        let server = format!(
            "schema_version = 1\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"u\"\n\
             password = {{ secret = \"keychain\" }}\n"
        );
        write(personal.path(), "servers/asks.toml", &server);
        write(personal.path(), "servers/free.toml", &server);
        write(
            personal.path(),
            AGENTS_FILE,
            "schema_version = 1\n\n\
             [[access]]\nserver = \"asks\"\nrun_commands = true\nread_files = true\n\
             write_files = true\napprove_in_app = true\n\n\
             [[access]]\nserver = \"free\"\nrun_commands = true\n",
        );
        let keychain = Arc::new(MemoryKeychain(Mutex::new(HashMap::from([
            ("ssh~/asks/password".to_owned(), PASSWORD.to_owned()),
            ("ssh~/free/password".to_owned(), PASSWORD.to_owned()),
        ]))));
        let core = Core::with_keychain(
            Config::load(personal.path(), &[]),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: personal.path().join("known_hosts"),
            },
            keychain,
        );
        core.set_approval_limits(ApprovalLimits {
            answer_within: Duration::from_secs(10),
            connect_within: Duration::from_secs(5),
        });
        let store = Store::open(personal.path().join("ssh").join(FILE_NAME))
            .await
            .unwrap();
        Self {
            personal,
            core,
            store,
            knocks,
        }
    }

    fn knocks(&self) -> usize {
        self.knocks.load(Ordering::SeqCst)
    }

    /// Whether the server was reached, after a moment for a knock to land.
    async fn reached(&self) -> bool {
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.knocks() > 0
    }

    // The core's own error, as an adapter gets it: its size is the core's.
    #[allow(clippy::result_large_err)]
    async fn run(&self, server: &str, withdrawal: Withdrawal) -> Result<(), AgentError> {
        self.core
            .agent_run_command(
                &self.store,
                "test-agent 1.0",
                key(server),
                "touch /tmp/approved",
                CommandLimits::default(),
                withdrawal,
            )
            .await
            .map(drop)
    }

    async fn audit(&self) -> Vec<AuditRecord> {
        let mut records = self.store.audit(50).await.unwrap();
        records.reverse();
        records
    }
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

/// The next question, past the ends of earlier ones.
async fn asked(notices: &mut ApprovalNotices) -> ApprovalRequest {
    loop {
        match tokio::time::timeout(Duration::from_secs(10), notices.recv())
            .await
            .expect("a question within 10 s")
            .expect("the endpoint is open")
        {
            ApprovalNotice::Asked(request) => return request,
            ApprovalNotice::Ended { .. } => {}
        }
    }
}

fn not_approved(result: Result<(), AgentError>) -> String {
    match result {
        Err(error @ AgentError::NotApproved { .. }) => error.to_string(),
        other => panic!("expected a call not approved, got {other:?}"),
    }
}

fn outcomes(records: &[AuditRecord]) -> Vec<(AuditAction, AuditOutcome)> {
    records
        .iter()
        .map(|record| (record.entry.action, record.entry.outcome))
        .collect()
}

#[tokio::test]
async fn with_no_app_a_call_on_a_server_that_asks_never_reaches_it() {
    let fx = Fixture::new().await;
    let said = not_approved(fx.run("asks", Withdrawal::never()).await);
    assert!(
        said.contains("open SpelaionSSH to approve agents' commands"),
        "{said}"
    );
    let written = fx
        .core
        .agent_write_file(
            &fx.store,
            "test-agent 1.0",
            key("asks"),
            "/tmp/x",
            b"data".to_vec(),
            FileLimits::default(),
            Withdrawal::never(),
        )
        .await;
    not_approved(written.map(drop));
    assert!(!fx.reached().await, "an unapproved call reached the server");
    // The request and its answer, then the call's own refusal, for each.
    let records = fx.audit().await;
    assert_eq!(
        outcomes(&records),
        [
            (AuditAction::ApproveInApp, AuditOutcome::Refused),
            (AuditAction::RunCommand, AuditOutcome::Refused),
            (AuditAction::ApproveInApp, AuditOutcome::Refused),
            (AuditAction::WriteFile, AuditOutcome::Refused),
        ]
    );
    assert_eq!(records[0].entry.request, "run_command: touch /tmp/approved");
    assert_eq!(
        records[0].entry.message,
        "not approved: no SpelaionSSH was running to ask"
    );
    assert_eq!(records[2].entry.request, "write_file: /tmp/x (4 bytes)");

    // Reading is not asked, and a server that does not ask runs at once: both reach it.
    let _ = fx
        .core
        .agent_read_file(
            &fx.store,
            "test-agent 1.0",
            key("asks"),
            "/etc/hostname",
            FileLimits::default(),
        )
        .await;
    assert!(fx.reached().await, "reading is not asked");
    let before = fx.knocks();
    let _ = fx.run("free", Withdrawal::never()).await;
    assert!(
        fx.knocks() > before,
        "a server without approve_in_app is not asked"
    );
}

#[tokio::test]
async fn only_the_persons_approval_lets_a_call_reach_the_server() {
    let fx = Fixture::new().await;
    let (endpoint, mut notices) = ApprovalEndpoint::open(fx.personal.path()).unwrap();
    let fx = Arc::new(fx);

    // Refused: nothing reaches the server.
    let call = tokio::spawn({
        let fx = fx.clone();
        async move { fx.run("asks", Withdrawal::never()).await }
    });
    let question = asked(&mut notices).await;
    assert_eq!(question.connection, key("asks"));
    assert_eq!(question.server_name, "asks");
    assert_eq!(question.client, "test-agent 1.0");
    assert_eq!(
        question.call,
        ApprovalCall::RunCommand {
            command: "touch /tmp/approved".to_owned()
        }
    );
    // The question holds no secret: the password is read only once the call connects.
    assert!(!format!("{question:?}").contains(PASSWORD));
    endpoint
        .answer(&question.id, ApprovalAnswer::Refuse)
        .unwrap();
    let said = not_approved(call.await.unwrap());
    assert!(said.contains("the person refused it"), "{said}");
    assert!(!fx.reached().await, "a refused call reached the server");

    // Approved: it goes on to connect (and fails there, as nothing speaks SSH).
    let call = tokio::spawn({
        let fx = fx.clone();
        async move { fx.run("asks", Withdrawal::never()).await }
    });
    let question = asked(&mut notices).await;
    let thought = Duration::from_millis(200);
    tokio::time::sleep(thought).await;
    endpoint
        .answer(&question.id, ApprovalAnswer::Approve)
        .unwrap();
    let result = call.await.unwrap();
    assert!(
        matches!(result, Err(AgentError::Failed { .. })),
        "{result:?}"
    );
    assert!(fx.reached().await, "an approved call goes on to its server");

    let records = fx.audit().await;
    // Both entries say how long it took, the person's time to answer included.
    for record in &records[2..] {
        assert!(record.entry.duration >= Some(thought), "{record:?}");
    }
    assert!(
        records.iter().all(|record| record.entry.session.is_some()
            && record.entry.session == records[0].entry.session)
    );
    assert_eq!(
        outcomes(&records),
        [
            (AuditAction::ApproveInApp, AuditOutcome::Refused),
            (AuditAction::RunCommand, AuditOutcome::Refused),
            (AuditAction::ApproveInApp, AuditOutcome::Done),
            (AuditAction::RunCommand, AuditOutcome::Failed),
        ]
    );
    assert_eq!(
        records[0].entry.message,
        "refused by the person in SpelaionSSH"
    );
    assert_eq!(
        records[2].entry.message,
        "approved by the person in SpelaionSSH"
    );
    assert!(
        records
            .iter()
            .all(|record| !format!("{:?}", record.entry).contains(PASSWORD))
    );
}

#[tokio::test]
async fn a_second_call_on_the_server_while_one_waits_is_refused_and_not_asked() {
    let fx = Arc::new(Fixture::new().await);
    let (endpoint, mut notices) = ApprovalEndpoint::open(fx.personal.path()).unwrap();
    let first = tokio::spawn({
        let fx = fx.clone();
        async move { fx.run("asks", Withdrawal::never()).await }
    });
    let question = asked(&mut notices).await;
    let said = not_approved(fx.run("asks", Withdrawal::never()).await);
    assert!(
        said.contains("another call on this server is waiting"),
        "{said}"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(300), notices.recv())
            .await
            .is_err(),
        "the second call was asked"
    );
    endpoint
        .answer(&question.id, ApprovalAnswer::Refuse)
        .unwrap();
    not_approved(first.await.unwrap());
    assert!(!fx.reached().await);
}

#[tokio::test]
async fn a_call_withdrawn_before_the_answer_runs_nothing_even_approved_afterwards() {
    let fx = Arc::new(Fixture::new().await);
    let (endpoint, mut notices) = ApprovalEndpoint::open(fx.personal.path()).unwrap();
    let (withdraw, withdrawn) = oneshot::channel::<()>();
    let call = tokio::spawn({
        let fx = fx.clone();
        async move {
            fx.run(
                "asks",
                Withdrawal::when(async move {
                    let _ = withdrawn.await;
                }),
            )
            .await
        }
    });
    let question = asked(&mut notices).await;
    withdraw.send(()).unwrap();
    let said = not_approved(call.await.unwrap());
    assert!(said.contains("withdrawn"), "{said}");
    let ended = tokio::time::timeout(Duration::from_secs(5), notices.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        ended,
        ApprovalNotice::Ended {
            id: question.id.clone(),
            why: ApprovalEnded::Withdrawn
        }
    );
    assert_eq!(
        endpoint.answer(&question.id, ApprovalAnswer::Approve),
        Err(NotWaiting)
    );
    assert!(!fx.reached().await, "a withdrawn call reached the server");
    let records = fx.audit().await;
    assert_eq!(
        records[0].entry.message,
        "withdrawn by the agent's client before the person answered"
    );
}

#[tokio::test]
async fn no_answer_within_the_time_runs_nothing() {
    let fx = Fixture::new().await;
    fx.core.set_approval_limits(ApprovalLimits {
        answer_within: Duration::from_millis(500),
        connect_within: Duration::from_secs(5),
    });
    let (_endpoint, mut notices) = ApprovalEndpoint::open(fx.personal.path()).unwrap();
    let fx = Arc::new(fx);
    let call = tokio::spawn({
        let fx = fx.clone();
        async move { fx.run("asks", Withdrawal::never()).await }
    });
    asked(&mut notices).await;
    let said = not_approved(call.await.unwrap());
    assert!(said.contains("did not answer within"), "{said}");
    assert!(!fx.reached().await);
}

#[tokio::test]
async fn approval_alone_gives_agents_nothing() {
    let personal = tempfile::tempdir().unwrap();
    write(
        personal.path(),
        "servers/only.toml",
        "schema_version = 1\nhost = \"127.0.0.1\"\nuser = \"u\"\n",
    );
    write(
        personal.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"only\"\napprove_in_app = true\n",
    );
    let core = Core::new(
        Config::load(personal.path(), &[]),
        KnownHosts::for_user(personal.path()),
    );
    let store = Store::open(personal.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    assert!(
        core.agent_connections(&store, "test-agent 1.0")
            .await
            .unwrap()
            .is_empty()
    );
    let refused = core
        .agent_run_command(
            &store,
            "test-agent 1.0",
            key("only"),
            "id",
            CommandLimits::default(),
            Withdrawal::never(),
        )
        .await;
    assert!(
        matches!(refused, Err(AgentError::NotVisible { .. })),
        "{refused:?}"
    );
}
