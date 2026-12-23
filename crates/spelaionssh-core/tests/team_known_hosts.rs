//! A team folder's shared `known_hosts` (SSH-86, ADR-014), against the servers in
//! `testing/docker` (its README has the servers, the variables and the keys). Without its
//! variables a test says it was skipped, and skipped is not tested.
//!
//! Every session here is opened with [`NonInteractive`], which refuses an unknown server's key:
//! a session that connects was verified by a file, never by a "yes". The tests try to get
//! around the barrier: a team's pin that differs blocks even when the person's own file has the
//! right key, a folder not trusted gives nothing, and an entry added after the folder was
//! trusted is not used until it is reviewed.

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use spelaionssh_config::{ConnectionId, FolderRoot};
use spelaionssh_core::{
    Config, ConnectionKey, Core, CoreEvent, FailureKind, KnownHosts, NonInteractive, ResolveError,
    SessionState, Subscription, TerminalSize,
};
use spelaionssh_testing as env;

use passwords::Saved;

const LIMIT: Duration = Duration::from_secs(20);
const SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// A personal folder with the server `mine`, and a team folder with the server `web`: both are
/// the target, logging in with a key. The team folder's `known_hosts` is what each test writes.
struct Folders {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
    target: (String, u16),
    keys: PathBuf,
}

impl Folders {
    fn new() -> Option<Self> {
        let target = env::address(env::SSH_TARGET)?;
        let keys = env::keys()?;
        let (host, port) = target.rsplit_once(':').expect("host:port");
        let folders = Folders {
            personal: tempfile::tempdir().expect("a temporary folder"),
            team: tempfile::tempdir().expect("a temporary folder"),
            target: (host.to_owned(), port.parse().expect("port")),
            keys,
        };
        let server = folders.server();
        write(folders.personal.path(), "servers/mine.toml", &server);
        write(folders.team.path(), ".spelaion/servers/web.toml", &server);
        Some(folders)
    }

    fn server(&self) -> String {
        let (host, port) = &self.target;
        format!(
            "schema_version = 1\nhost = \"{host}\"\nport = {port}\nuser = \"{}\"\n\
             auth = [\"key\"]\nidentity_file = '{}'\n",
            env::SSH_USER,
            self.keys.join("id_ed25519").display()
        )
    }

    fn root(&self) -> FolderRoot {
        FolderRoot::new(self.team.path())
    }

    fn team_known_hosts(&self) -> PathBuf {
        self.team.path().join(".spelaion").join("known_hosts")
    }

    /// Writes the team's `known_hosts`: `server`'s host key under the target's name, after a
    /// comment, so a pin is on line 2.
    fn pin(&self, server: &str) {
        let text = format!(
            "# reviewed by the team\n{} {}\n",
            self.name(),
            host_key(&self.keys, server)
        );
        std::fs::write(self.team_known_hosts(), text).expect("known_hosts written");
    }

    /// The target as a `known_hosts` names it.
    fn name(&self) -> String {
        let (host, port) = &self.target;
        if *port == 22 {
            host.clone()
        } else {
            format!("[{host}]:{port}")
        }
    }

    fn config(&self) -> Config {
        Config::load(self.personal.path(), &[self.root()])
    }

    fn trust(&self) {
        self.config()
            .trust_folder(&self.root(), &mut Saved::default())
            .expect("trusted");
    }

    /// A core with the app's own file empty and, if given, the person's own file.
    fn core(&self, user_file: Option<PathBuf>) -> Core {
        Core::new(
            self.config(),
            KnownHosts {
                team_files: Vec::new(),
                user_file,
                app_file: self.app_file(),
            },
        )
    }

    fn app_file(&self) -> PathBuf {
        self.personal.path().join("known_hosts")
    }

    fn mine(&self) -> ConnectionKey {
        ConnectionKey::personal(ConnectionId::new("mine"))
    }

    fn web(&self) -> ConnectionKey {
        ConnectionKey::in_folder(self.root(), ConnectionId::new("web"))
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("folder created");
    std::fs::write(path, text).expect("file written");
}

/// `ssh-ed25519 AAAA…` of `server`'s host key.
fn host_key(keys: &Path, server: &str) -> String {
    let path = keys
        .join("hostkeys")
        .join(server)
        .join("ssh_host_ed25519_key.pub");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut fields = text.split_whitespace();
    format!(
        "{} {}",
        fields.next().expect("key type"),
        fields.next().expect("key")
    )
}

/// Opens `key` with nobody to ask, and returns how it ended: connected or failed. The session
/// is closed again.
async fn open(core: &Core, key: &ConnectionKey) -> Result<SessionState, ResolveError> {
    let mut events = core.subscribe();
    let session = core.open(key, SIZE, Arc::new(NonInteractive)).await?;
    let state = settled(&mut events, session).await;
    core.close(session);
    Ok(state)
}

/// The state `session` ends connecting in: connected or failed.
async fn settled(
    events: &mut Subscription<CoreEvent>,
    session: spelaionssh_core::SessionId,
) -> SessionState {
    let waited = tokio::time::timeout(LIMIT, async {
        loop {
            let event = events.recv().await.expect("the core is there");
            match event {
                CoreEvent::SessionOpened {
                    session: id, state, ..
                }
                | CoreEvent::SessionChanged { session: id, state }
                    if id == session
                        && matches!(
                            state,
                            SessionState::Connected | SessionState::Failed { .. }
                        ) =>
                {
                    return state;
                }
                CoreEvent::SessionOpened { .. }
                | CoreEvent::SessionChanged { .. }
                | CoreEvent::SessionOnConnection { .. }
                | CoreEvent::SessionRemoved { .. }
                | CoreEvent::LegacyAlgorithms { .. }
                | CoreEvent::KeyExchanges { .. }
                | CoreEvent::SessionNotices { .. }
                | CoreEvent::GroupChanged { .. }
                | CoreEvent::SecretNotSaved { .. }
                | CoreEvent::HostKeyOffers { .. }
                | CoreEvent::ServerFigures { .. }
                | CoreEvent::SessionLogFailed { .. }
                | CoreEvent::SessionLog { .. } => {}
            }
        }
    })
    .await;
    waited.expect("connected or failed in time")
}

fn failure(state: &SessionState) -> FailureKind {
    match state {
        SessionState::Failed { failure } => failure.kind.clone(),
        other => panic!("not failed: {other:?}"),
    }
}

/// The team's file verifies the target for its own server and for a personal one, with nobody
/// to say yes, once the folder is trusted; before that it is not read, and nothing is learned.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_is_verified_by_the_teams_known_hosts_once_the_folder_is_trusted() {
    let Some(folders) = Folders::new() else {
        return;
    };
    folders.pin("target");

    // Not trusted: the team's server does not resolve, and a personal one finds the target
    // unknown (refused, since nobody can say yes).
    let core = folders.core(None);
    assert!(matches!(
        open(&core, &folders.web()).await,
        Err(ResolveError::Untrusted { .. })
    ));
    let state = open(&core, &folders.mine()).await.expect("resolves");
    assert!(
        matches!(failure(&state), FailureKind::HostKeyRejected { ref hop } if hop.number == 1),
        "{:?}",
        failure(&state)
    );

    folders.trust();
    let core = folders.core(None);
    assert_eq!(
        open(&core, &folders.web()).await.expect("resolves"),
        SessionState::Connected
    );
    assert_eq!(
        open(&core, &folders.mine()).await.expect("resolves"),
        SessionState::Connected
    );
    assert!(!folders.app_file().exists(), "nothing was learned");
}

/// A key the team's file pins differently blocks, for the team's server and a personal one,
/// even though the person's own file holds the key the target presents. The team's file is
/// named, at its line, and is not written.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_differs_from_the_teams_file_blocks_even_if_the_persons_own_has_it() {
    let Some(folders) = Folders::new() else {
        return;
    };
    // The team pins another server's key under the target's name.
    folders.pin("bastion2");
    folders.trust();
    let user_file = folders.personal.path().join("user_known_hosts");
    std::fs::write(
        &user_file,
        format!("{} {}\n", folders.name(), host_key(&folders.keys, "target")),
    )
    .expect("user known_hosts");
    let before = std::fs::read_to_string(folders.team_known_hosts()).expect("team file");

    let core = folders.core(Some(user_file));
    for key in [folders.web(), folders.mine()] {
        let state = open(&core, &key).await.expect("resolves");
        let FailureKind::HostKeyChanged { stored } = failure(&state) else {
            panic!("{key}: {state:?}");
        };
        assert_eq!(stored.file, folders.team_known_hosts(), "{key}");
        assert_eq!(stored.line, 2, "{key}");
    }
    assert_eq!(
        std::fs::read_to_string(folders.team_known_hosts()).expect("team file"),
        before,
        "read, never written"
    );
    assert!(!folders.app_file().exists(), "nothing was learned");
}

/// An entry added to the team's file after it was trusted is not used: the team's server waits
/// for its review, shown entry by entry, and a personal server finds the target unknown. Once
/// accepted, both are verified by it.
#[tokio::test(flavor = "multi_thread")]
async fn an_entry_changed_after_the_folder_was_trusted_waits_for_review() {
    let Some(folders) = Folders::new() else {
        return;
    };
    std::fs::create_dir_all(folders.team_known_hosts().parent().expect("a parent"))
        .expect("folder");
    std::fs::write(
        folders.team_known_hosts(),
        format!("elsewhere {}\n", host_key(&folders.keys, "target")),
    )
    .expect("known_hosts written");
    folders.trust();
    folders.pin("target");

    let core = folders.core(None);
    match open(&core, &folders.web()).await {
        Err(ResolveError::NeedsReview { changes, .. }) => {
            let fields: Vec<&str> = changes.iter().map(|c| c.field.as_str()).collect();
            let name = format!("known_hosts: {}", folders.name());
            assert_eq!(
                fields,
                [name.as_str(), "known_hosts: elsewhere"],
                "{changes:?}"
            );
        }
        other => panic!("expected a review, got {other:?}"),
    }
    let state = open(&core, &folders.mine()).await.expect("resolves");
    assert!(
        matches!(failure(&state), FailureKind::HostKeyRejected { ref hop } if hop.number == 1),
        "{:?}",
        failure(&state)
    );

    folders
        .config()
        .accept_review(&folders.web(), &mut Saved::default())
        .expect("accepted");
    core.reload(folders.config());
    assert_eq!(
        open(&core, &folders.web()).await.expect("resolves"),
        SessionState::Connected
    );
    assert_eq!(
        open(&core, &folders.mine()).await.expect("resolves"),
        SessionState::Connected
    );
    assert!(!folders.app_file().exists(), "nothing was learned");
}
