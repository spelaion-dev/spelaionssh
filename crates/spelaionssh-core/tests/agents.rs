//! Agent access and the audit (SSH-60, ADR-011): every rule tried from the side of whoever
//! would get around it. No server is needed: what is checked is what the core decides before
//! and after the call runs, with a stand-in for the call itself.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::{AGENTS_FILE, ConnectionId, team_folder_root};
use spelaionssh_core::agents::{AgentCall, AgentError, AuditLog, Audited, Capability};
use spelaionssh_core::secrets::{Keychain, KeychainError};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts, Secret};
use spelaionssh_store::{AuditAction, AuditEntry, AuditOutcome, FILE_NAME, Store};
use tokio::sync::Notify;

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

const PASSWORD: &str = "hunter2-the-keychain-value";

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

/// A personal sandbox agents may read files on, a database they may not see, and an
/// untrusted team folder whose server the person's file names.
struct Fixture {
    personal: spelaionssh_testing::Folder,
    _team: spelaionssh_testing::Folder,
    team_root: spelaionssh_config::FolderRoot,
    core: Core,
}

impl Fixture {
    fn new() -> Self {
        let personal = spelaionssh_testing::folder();
        let team = spelaionssh_testing::folder();
        let server = "schema_version = 1\nhost = \"h\"\nuser = \"u\"\npassword = { secret = \"keychain\" }\n";
        write(personal.path(), "servers/lab/sandbox.toml", server);
        write(personal.path(), "servers/prod/db.toml", server);
        write(team.path(), ".spelaion/servers/web.toml", server);
        let team_root = team_folder_root(team.path()).unwrap();
        write(
            personal.path(),
            AGENTS_FILE,
            &format!(
                "schema_version = 1\n\n[[access]]\nserver = \"lab/sandbox\"\nread_files = true\n\n\
                 [[access]]\nfolder = '{}'\nserver = \"web\"\nrun_commands = true\n",
                team_root
            ),
        );
        // A forged access file shipped inside the repository: never read.
        write(
            team.path(),
            ".spelaion/agents.toml",
            "schema_version = 1\n\n[[access]]\nserver = \"prod/db\"\nrun_commands = true\nread_files = true\nwrite_files = true\n",
        );
        let keychain = Arc::new(MemoryKeychain(Mutex::new(HashMap::from([(
            "ssh~/lab/sandbox/password".to_owned(),
            PASSWORD.to_owned(),
        )]))));
        let core = Core::with_keychain(
            Config::load(personal.path(), std::slice::from_ref(&team_root)),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: personal.path().join("known_hosts"),
            },
            keychain,
        );
        Self {
            personal,
            _team: team,
            team_root,
            core,
        }
    }

    async fn store(&self) -> Store {
        Store::open(self.personal.path().join("ssh").join(FILE_NAME))
            .await
            .unwrap()
    }
}

fn personal(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn call(connection: ConnectionKey, capability: Capability, request: &str) -> AgentCall {
    let action = match capability {
        Capability::RunCommands => AuditAction::RunCommand,
        Capability::ReadFiles => AuditAction::ReadFile,
        Capability::WriteFiles => AuditAction::WriteFile,
        Capability::InteractiveShells => AuditAction::OpenShell,
    };
    AgentCall {
        client: "test-agent 1.0".into(),
        connection,
        capability,
        action,
        request: request.into(),
    }
}

/// The stand-in for a call's result.
#[derive(Debug, PartialEq)]
struct Bytes(usize);

impl Audited for Bytes {
    fn audit_message(&self) -> String {
        format!("{} bytes", self.0)
    }
}

/// Runs a call with a stand-in that records whether it ran.
async fn run(
    core: &Core,
    audit: &dyn AuditLog,
    call: AgentCall,
) -> (Result<Bytes, AgentError>, bool) {
    let ran = Arc::new(AtomicBool::new(false));
    let flag = ran.clone();
    let result = core
        .agent_call(audit, call, |_connection| async move {
            flag.store(true, Ordering::SeqCst);
            Ok(Bytes(42))
        })
        .await;
    (result, ran.load(Ordering::SeqCst))
}

#[tokio::test]
async fn a_server_without_access_is_invisible_and_said_like_one_that_does_not_exist() {
    let fx = Fixture::new();
    let store = fx.store().await;
    let listed = fx
        .core
        .agent_connections(&store, "test-agent 1.0")
        .await
        .unwrap();
    let keys: Vec<&ConnectionKey> = listed.iter().map(|(key, _)| key).collect();
    assert_eq!(keys.len(), 2);
    assert!(!keys.contains(&&personal("prod/db")));

    let (hidden, ran) = run(
        &fx.core,
        &store,
        call(personal("prod/db"), Capability::ReadFiles, "/etc/passwd"),
    )
    .await;
    assert!(!ran);
    let (missing, _) = run(
        &fx.core,
        &store,
        call(personal("no/such"), Capability::ReadFiles, "/etc/passwd"),
    )
    .await;
    let say = |result: Result<Bytes, AgentError>, id: &str| {
        result.unwrap_err().to_string().replace(id, "<id>")
    };
    assert_eq!(say(hidden, "prod/db"), say(missing, "no/such"));

    // Both refusals, and the listing, are in the audit.
    let audit = store.audit(10).await.unwrap();
    let outcomes: Vec<(AuditAction, AuditOutcome)> = audit
        .iter()
        .map(|r| (r.entry.action, r.entry.outcome))
        .collect();
    assert_eq!(
        outcomes,
        [
            (AuditAction::ReadFile, AuditOutcome::Refused),
            (AuditAction::ReadFile, AuditOutcome::Refused),
            (AuditAction::ListConnections, AuditOutcome::Done),
        ]
    );
}

#[tokio::test]
async fn each_capability_is_checked_alone() {
    let fx = Fixture::new();
    let store = fx.store().await;
    // The sandbox allows reading files only.
    let (read, ran) = run(
        &fx.core,
        &store,
        call(
            personal("lab/sandbox"),
            Capability::ReadFiles,
            "/var/log/syslog",
        ),
    )
    .await;
    assert_eq!((read.unwrap(), ran), (Bytes(42), true));
    for capability in [Capability::RunCommands, Capability::WriteFiles] {
        let (refused, ran) = run(
            &fx.core,
            &store,
            call(personal("lab/sandbox"), capability, "x"),
        )
        .await;
        assert!(
            matches!(refused, Err(AgentError::NotGranted { .. })),
            "{capability:?}"
        );
        assert!(!ran, "{capability:?} ran");
    }
    let audit = store.audit(10).await.unwrap();
    assert_eq!(audit.len(), 3);
    assert_eq!(audit[2].entry.outcome, AuditOutcome::Done);
    assert_eq!(audit[2].entry.request, "/var/log/syslog");
    assert_eq!(audit[2].entry.message, "42 bytes");
    assert!(
        audit[..2]
            .iter()
            .all(|r| r.entry.outcome == AuditOutcome::Refused)
    );
}

#[tokio::test]
async fn a_team_server_the_person_names_is_still_used_only_once_trusted() {
    let fx = Fixture::new();
    let store = fx.store().await;
    let web = ConnectionKey::in_folder(fx.team_root.clone(), ConnectionId::new("web"));
    let (result, ran) = run(
        &fx.core,
        &store,
        call(web, Capability::RunCommands, "uptime"),
    )
    .await;
    assert!(
        matches!(result, Err(AgentError::NotResolved(_))),
        "{result:?}"
    );
    assert!(!ran);
    assert_eq!(
        store.audit(1).await.unwrap()[0].entry.outcome,
        AuditOutcome::Refused
    );
    // And the forged file in the repository turned nothing on: the database stays invisible.
    let (db, _) = run(
        &fx.core,
        &store,
        call(personal("prod/db"), Capability::RunCommands, "id"),
    )
    .await;
    assert!(matches!(db, Err(AgentError::NotVisible { .. })));
}

/// An audit log that cannot write.
struct BrokenLog;

#[async_trait]
impl AuditLog for BrokenLog {
    async fn append(&self, _entry: AuditEntry) -> Result<(), String> {
        Err("the disk is full".into())
    }
}

#[tokio::test]
async fn an_unrecorded_argument_refusal_returns_the_audit_failure() {
    let fx = Fixture::new();
    let result = fx
        .core
        .agent_invalid_arguments(
            &BrokenLog,
            "client",
            AuditAction::WriteFile,
            "write_file",
            "unknown encoding",
        )
        .await;
    assert!(matches!(result, Err(AgentError::NotAudited { .. })));
    let unknown = fx.core.agent_unknown_tool(&BrokenLog, "client").await;
    assert!(matches!(unknown, Err(AgentError::NotAudited { .. })));
}

#[tokio::test]
async fn no_result_is_returned_without_its_audit_entry() {
    let fx = Fixture::new();
    let (result, ran) = run(
        &fx.core,
        &BrokenLog,
        call(personal("lab/sandbox"), Capability::ReadFiles, "/etc/hosts"),
    )
    .await;
    // It ran, and its result was dropped: the agent gets the error, not the content.
    assert!(ran);
    assert!(
        matches!(result, Err(AgentError::NotAudited { .. })),
        "{result:?}"
    );
    // A refusal that cannot be recorded is an error too.
    let (refused, _) = run(
        &fx.core,
        &BrokenLog,
        call(personal("prod/db"), Capability::ReadFiles, "x"),
    )
    .await;
    assert!(matches!(refused, Err(AgentError::NotAudited { .. })));
    assert!(matches!(
        fx.core.agent_connections(&BrokenLog, "test-agent").await,
        Err(AgentError::NotAudited { .. })
    ));
}

/// A log whose writes wait until the test lets them through.
struct HeldLog {
    release: Notify,
    written: Mutex<Vec<AuditEntry>>,
}

#[async_trait]
impl AuditLog for HeldLog {
    async fn append(&self, entry: AuditEntry) -> Result<(), String> {
        self.release.notified().await;
        self.written.lock().unwrap().push(entry);
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_entry_is_written_before_the_result_is_returned() {
    let fx = Arc::new(Fixture::new());
    let log = Arc::new(HeldLog {
        release: Notify::new(),
        written: Mutex::new(Vec::new()),
    });
    let (fx2, log2) = (fx.clone(), log.clone());
    let task = tokio::spawn(async move {
        let result = run(
            &fx2.core,
            &*log2,
            call(personal("lab/sandbox"), Capability::ReadFiles, "/etc/hosts"),
        )
        .await
        .0;
        // When the result arrives, its entry is already there.
        let written = log2.written.lock().unwrap().len();
        (result, written)
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !task.is_finished(),
        "the result came before its entry was written"
    );
    log.release.notify_one();
    let (result, written) = task.await.unwrap();
    assert_eq!(result.unwrap(), Bytes(42));
    assert_eq!(written, 1);
}

#[tokio::test]
async fn no_entry_holds_a_secret() {
    let fx = Fixture::new();
    let store = fx.store().await;
    // A call that runs, one that fails in the adapter's words, and refusals.
    let (_, _) = run(
        &fx.core,
        &store,
        call(personal("lab/sandbox"), Capability::ReadFiles, "/etc/hosts"),
    )
    .await;
    let failed = fx
        .core
        .agent_call(
            &store,
            call(personal("lab/sandbox"), Capability::ReadFiles, "/missing"),
            |_c| async { Err::<Bytes, _>("no such file: /missing".to_owned()) },
        )
        .await;
    assert!(matches!(failed, Err(AgentError::Failed { .. })));
    let _ = run(
        &fx.core,
        &store,
        call(personal("lab/sandbox"), Capability::WriteFiles, "x"),
    )
    .await;
    let _ = run(
        &fx.core,
        &store,
        call(personal("prod/db"), Capability::ReadFiles, "x"),
    )
    .await;
    let audit = store.audit(10).await.unwrap();
    assert_eq!(audit.len(), 4);
    let everything = format!("{audit:?}");
    assert!(!everything.contains(PASSWORD), "{everything}");
    // The keychain held it all along: the resolved connection names its entry, never its value.
    assert!(!format!("{:?}", fx.core.sessions()).contains(PASSWORD));
}
