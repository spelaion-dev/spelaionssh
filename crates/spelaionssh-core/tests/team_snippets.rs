//! A team folder's snippets in the core (ADR-031): sent by key, their line read from the
//! configuration and used only while the folder is trusted and the snippet as it was trusted.
//! The gate is tried without a server; then, against testing/docker's `target` reached as a
//! team folder's server, a trusted snippet reaches it with the server's own host, a team
//! server's name that is not in the set goes into no line, and a snippet changed after it was
//! trusted is sent to no session. Without testing/docker's variables those say they were
//! skipped, and skipped is not tested.

#[path = "../../spelaionssh-config/tests/support/passwords.rs"]
mod passwords;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaionssh_config::{
    ConnectionId, FolderRoot, ServerField, TeamSnippetError, TeamSnippetKey, team_folder_root,
};
use spelaionssh_core::snippets::SnippetSendError;
use spelaionssh_core::{
    Config, ConnectionKey, Core, InputOrigin, KnownHosts, NonInteractive, OutputBatch, Sending,
    SessionId, SessionState, TerminalSize, ViewGone, ViewId, ViewSink,
};
use spelaionssh_testing as env;

use passwords::Saved;

const SIZE: TerminalSize = TerminalSize {
    cols: 120,
    rows: 24,
};
const LIMIT: Duration = Duration::from_secs(30);

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn snippet(line: &str) -> String {
    format!("schema_version = 1\nname = \"Where\"\nline = '{line}'\n")
}

struct Team {
    personal: spelaionssh_testing::Folder,
    team: spelaionssh_testing::Folder,
    root: FolderRoot,
}

impl Team {
    fn new() -> Self {
        let personal = spelaionssh_testing::folder();
        let team = spelaionssh_testing::folder();
        write(
            team.path(),
            ".spelaion/snippets/where.toml",
            &snippet("echo team-at-${server.host}-$$((6*7))"),
        );
        let root = team_folder_root(team.path()).unwrap();
        Team {
            personal,
            team,
            root,
        }
    }

    fn file(&self, relative: &str, text: &str) {
        write(self.team.path(), &format!(".spelaion/{relative}"), text);
    }

    fn load(&self) -> Config {
        Config::load(self.personal.path(), std::slice::from_ref(&self.root))
    }

    fn key(&self, id: &str) -> TeamSnippetKey {
        TeamSnippetKey {
            folder: self.root.clone(),
            id: id.to_owned(),
        }
    }

    fn core(&self, known_hosts: std::path::PathBuf) -> Core {
        Core::new(
            self.load(),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: known_hosts,
            },
        )
    }
}

#[test]
fn an_untrusted_or_changed_team_snippet_is_neither_previewed_nor_sent() {
    let team = Team::new();
    let core = team.core(team.personal.path().join("known_hosts"));
    let untrusted = |result: Result<_, SnippetSendError>| {
        matches!(
            result,
            Err(SnippetSendError::Team(TeamSnippetError::Untrusted { .. }))
        )
    };
    assert!(untrusted(
        core.preview_team_snippet(&[], &team.key("where"))
            .map(|_| ())
    ));
    assert!(untrusted(
        core.send_team_snippet(&[], &team.key("where"), Sending::PersonAgreed)
            .map(|_| ())
    ));

    team.load()
        .trust_folder(&team.root, &mut Saved::default())
        .unwrap();
    core.reload(team.load());
    assert_eq!(
        core.preview_team_snippet(&[], &team.key("where")),
        Ok(Vec::new())
    );
    // No session that is not there gets it either: the session is checked after the gate.
    assert_eq!(
        core.preview_team_snippet(&[SessionId(999)], &team.key("where")),
        Err(SnippetSendError::NoSession(999))
    );

    team.file("snippets/where.toml", &snippet("reboot"));
    core.reload(team.load());
    assert!(matches!(
        core.send_team_snippet(&[], &team.key("where"), Sending::PersonAgreed),
        Err(SnippetSendError::Team(TeamSnippetError::NeedsReview { .. }))
    ));
    assert!(matches!(
        core.preview_team_snippet(&[], &team.key("nothing")),
        Err(SnippetSendError::Team(TeamSnippetError::NotFound { .. }))
    ));
}

/// A view that answers cursor queries as xterm.js does.
#[derive(Default)]
struct Terminal {
    bytes: Mutex<Vec<u8>>,
    core: Mutex<Option<(Core, ViewId, SessionId)>>,
}

struct Sink(Arc<Terminal>);

impl ViewSink for Sink {
    fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
        let end = batch.end();
        let asks = batch.bytes.windows(4).any(|w| w == b"\x1b[6n");
        self.0.bytes.lock().unwrap().extend(batch.bytes);
        if let Some((core, view, session)) = self.0.core.lock().unwrap().as_ref() {
            core.acknowledge(*view, end);
            if asks {
                core.write(*session, b"\x1b[1;5R".to_vec(), InputOrigin::View(*view));
            }
        }
        Ok(())
    }
    fn screen(&self, _: Vec<u8>) -> Result<(), ViewGone> {
        Ok(())
    }
    fn state(&self, _: &SessionState) -> Result<(), ViewGone> {
        Ok(())
    }
}

impl Terminal {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes.lock().unwrap()).into_owned()
    }

    async fn until(&self, what: &str) {
        let waited = tokio::time::timeout(LIMIT, async {
            while !self.text().contains(what) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        assert!(
            waited.is_ok(),
            "timed out waiting for {what:?}: {:?}",
            self.text()
        );
    }
}

async fn open(core: &Core, key: &ConnectionKey) -> (SessionId, Arc<Terminal>) {
    let session = core
        .open(key, SIZE, Arc::new(NonInteractive))
        .await
        .expect("the session opens");
    let terminal = Arc::new(Terminal::default());
    let view = core
        .attach(session, Arc::new(Sink(terminal.clone())))
        .expect("the session is there");
    *terminal.core.lock().unwrap() = Some((core.clone(), view, session));
    (session, terminal)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trusted_team_snippet_reaches_a_team_server_and_a_changed_one_reaches_none() {
    let Some(target) = env::address(env::SSH_TARGET) else {
        return;
    };
    let Some(keys) = env::keys() else {
        return;
    };
    let team = Team::new();
    let (_, port) = target.rsplit_once(':').expect("host:port");
    let port: u16 = port.parse().expect("a port");
    let server = |name: &str| {
        format!(
            "schema_version = 1\nname = '{name}'\nhost = \"127.0.0.1\"\nport = {port}\n\
             user = \"{}\"\nauth = [\"key\"]\nidentity_file = '{}'\n",
            env::SSH_USER,
            keys.join("id_ed25519").display()
        )
    };
    team.file("servers/target.toml", &server("target"));
    // A teammate renamed a server: its name is not pinned, so it is checked when it goes in.
    team.file("servers/renamed.toml", &server("x; touch /tmp/owned"));
    team.file(
        "snippets/named.toml",
        "schema_version = 1\nline = \"echo named-${server.name}\"\n",
    );
    team.load()
        .trust_folder(&team.root, &mut Saved::default())
        .unwrap();
    let host_key = std::fs::read_to_string(keys.join("hostkeys/target/ssh_host_ed25519_key.pub"))
        .expect("target's host key");
    let mut fields = host_key.split_whitespace();
    let (kind, key) = (fields.next().expect("type"), fields.next().expect("key"));
    let known_hosts = team.personal.path().join("app_known_hosts");
    std::fs::write(&known_hosts, format!("[127.0.0.1]:{port} {kind} {key}\n")).unwrap();
    let core = team.core(known_hosts);

    let server_key = |id: &str| ConnectionKey::in_folder(team.root.clone(), ConnectionId::new(id));
    let (target_session, target_terminal) = open(&core, &server_key("target")).await;
    let (renamed_session, renamed_terminal) = open(&core, &server_key("renamed")).await;
    target_terminal.until("$ ").await;
    renamed_terminal.until("$ ").await;

    let sent = core
        .send_team_snippet(&[target_session], &team.key("where"), Sending::NotAsked)
        .expect("sent");
    assert_eq!(sent.sent, [target_session]);
    target_terminal.until("\r\nteam-at-127.0.0.1-42\r\n").await;

    // The renamed server's name holds `;` and a space: the line is made for no session, the
    // target's included, and that server and its name are said.
    match core.send_team_snippet(
        &[target_session, renamed_session],
        &team.key("named"),
        Sending::NotAsked,
    ) {
        Err(SnippetSendError::Refused { refused }) => {
            assert_eq!(refused.len(), 1, "{refused:?}");
            assert_eq!(refused[0].session, renamed_session);
            assert_eq!(refused[0].field, ServerField::Name);
        }
        other => panic!("{other:?}"),
    }

    // Changed after it was trusted: sent to no session, even with the person's agreement.
    team.file("snippets/where.toml", &snippet("echo changed-$$((6*7))"));
    core.reload(team.load());
    assert!(matches!(
        core.send_team_snippet(&[target_session], &team.key("where"), Sending::PersonAgreed),
        Err(SnippetSendError::Team(TeamSnippetError::NeedsReview { .. }))
    ));
    tokio::time::sleep(Duration::from_secs(1)).await;
    let (target_text, renamed_text) = (target_terminal.text(), renamed_terminal.text());
    assert!(!target_text.contains("named-"), "{target_text:?}");
    assert!(!target_text.contains("changed-42"), "{target_text:?}");
    assert!(!renamed_text.contains("named-"), "{renamed_text:?}");
    assert_eq!(
        target_text.matches("team-at-127.0.0.1-42\r\n").count(),
        1,
        "{target_text:?}"
    );
    core.close(target_session);
    core.close(renamed_session);
}
