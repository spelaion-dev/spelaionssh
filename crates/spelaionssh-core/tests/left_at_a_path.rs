//! A new server never starts with the agent access or the password an earlier one left at its
//! path (ADR-040), through the core with a keychain: each way a person's action creates one, and
//! what each says of the keychain. The files and the trust are `spelaionssh-config`'s tests. The
//! keychain is in memory: the real one is never asked.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use spelaionssh_config::{
    AgentAccess, AgentChange, AgentSwitch, AgentTarget, AgentsWriteError, Cleared, ClusterFile,
    ClusterKey, ConnectionId, ConnectionImport, FolderContents, FolderRoot, FolderTrust,
    ImportedServer, ItemPath, ItemReview, LayerError, LeftPassword, LeftPlace, ReviewItem,
    ServerFile, TreeFolder, change_agent_access, open_team_folder, open_team_folders,
    set_propose_connections,
};
use spelaionssh_core::secrets::{Keychain, KeychainError};
use spelaionssh_core::transfer::{Cost, ImportOutcome, export, import};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts, Secret};
use spelaionssh_store::{FILE_NAME, Store};

const WEB: &str =
    "schema_version = 1\nhost = \"web.lan\"\nuser = \"u\"\npassword = { secret = \"keychain\" }\n";
const REMOVED: Cleared = Cleared {
    agents: true,
    password: LeftPassword::Removed,
};
const PASS: &str = "correct horse battery staple";
const COST: Cost = Cost {
    memory_kib: 19 * 1024,
    iterations: 1,
    lanes: 1,
};

#[derive(Default)]
struct MemoryKeychain {
    entries: Mutex<HashMap<String, String>>,
    /// There, and answering nothing, as one that is locked.
    locked: AtomicBool,
    /// There is none in this system.
    absent: AtomicBool,
}

impl MemoryKeychain {
    fn answer(&self, entry: &str) -> Result<(), KeychainError> {
        if self.locked.load(Ordering::SeqCst) {
            return Err(KeychainError::Failed {
                entry: entry.into(),
                message: "locked".into(),
            });
        }
        Ok(())
    }

    fn all(&self) -> HashMap<String, String> {
        self.entries.lock().unwrap().clone()
    }
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        !self.absent.load(Ordering::SeqCst)
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        self.answer(entry)?;
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(entry)
            .cloned()
            .map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        self.answer(entry)?;
        self.entries
            .lock()
            .unwrap()
            .insert(entry.into(), secret.expose().into());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.answer(entry)?;
        self.entries.lock().unwrap().remove(entry);
        Ok(())
    }
}

fn put(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn mine(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

struct Fixture {
    personal: spelaionssh_testing::Folder,
    keychain: Arc<MemoryKeychain>,
    core: Core,
}

impl Fixture {
    /// One server of the person's, `mine`, with its access and its password.
    fn new() -> Self {
        let personal = spelaionssh_testing::folder();
        put(personal.path(), "servers/mine.toml", WEB);
        let keychain = Arc::new(MemoryKeychain::default());
        let core = Core::with_keychain(
            Config::load(personal.path(), &[]),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: personal.path().join("known_hosts"),
            },
            keychain.clone(),
        );
        let fx = Self {
            personal,
            keychain,
            core,
        };
        fx.leave(&mine("mine"));
        fx
    }

    fn load(&self) -> Config {
        Config::load(
            self.personal.path(),
            &open_team_folders(self.personal.path()).unwrap_or_default(),
        )
    }

    fn reload(&self) {
        self.core.reload(self.load());
    }

    /// Access on `key` and in its containers, and a password saved for it.
    fn leave(&self, key: &ConnectionKey) {
        for target in [
            AgentTarget::Server(key.clone()),
            AgentTarget::Containers(key.clone()),
        ] {
            self.allow(&target);
        }
        self.keychain
            .entries
            .lock()
            .unwrap()
            .insert(entry(key), "of-an-earlier-one".into());
        self.reload();
    }

    fn allow(&self, target: &AgentTarget) {
        let change = AgentChange {
            switch: AgentSwitch::RunCommands,
            on: true,
        };
        change_agent_access::<AgentsWriteError>(self.personal.path(), target, change, |_| Ok(()))
            .unwrap();
    }

    /// Whether agents may do anything on `key`, or in its containers, as it is now.
    fn may(&self, key: &ConnectionKey) -> bool {
        let config = self.load();
        let nothing = AgentAccess::default();
        config.agent_access(key) != nothing || config.agent_container_access(key) != nothing
    }

    fn password(&self, key: &ConnectionKey) -> Option<String> {
        self.keychain.all().get(&entry(key)).cloned()
    }

    /// `key` is there with neither, and the other server keeps its own.
    fn assert_starts_with_nothing(&self, key: &ConnectionKey) {
        assert!(self.load().server(key).is_some(), "{key} is not there");
        assert!(!self.may(key), "{key} has access");
        assert_eq!(self.password(key), None, "{key} has a password");
        assert!(self.may(&mine("mine")));
        assert!(self.password(&mine("mine")).is_some());
    }

    /// An open team folder with `servers`, not trusted.
    fn team(&self, servers: &[&str]) -> (spelaionssh_testing::Folder, FolderRoot) {
        let team = spelaionssh_testing::folder();
        for server in servers {
            put(
                team.path(),
                &format!(".spelaion/servers/{server}.toml"),
                WEB,
            );
        }
        let root = open_team_folder(self.personal.path(), team.path()).unwrap();
        self.reload();
        (team, root)
    }

    fn review(&self, root: &FolderRoot) -> Vec<ItemReview> {
        match self.load().folder_trust(root) {
            FolderTrust::Trusted { review } => review,
            other => panic!("{other:?}"),
        }
    }
}

/// The keychain entry of a server's own password.
fn entry(key: &ConnectionKey) -> String {
    spelaionssh_config::server_password_entry(key)
}

fn import_of(id: &str) -> ConnectionImport {
    ConnectionImport {
        servers: vec![ImportedServer {
            id: ConnectionId::new(id),
            alias: id.to_owned(),
            line: None,
            server: ServerFile::new("web.lan"),
        }],
        profiles: Vec::new(),
        notes: Vec::new(),
    }
}

#[test]
fn a_server_saved_as_new_starts_with_nothing() {
    let fx = Fixture::new();
    let key = mine("lab/web");
    fx.leave(&key);
    let created = fx
        .core
        .create_server(&key, &ServerFile::new("web.lan"))
        .unwrap();
    assert_eq!(created.cleared, REMOVED);
    fx.assert_starts_with_nothing(&key);
}

#[test]
fn a_cluster_saved_as_new_starts_with_nothing() {
    let fx = Fixture::new();
    let key = ClusterKey::personal("shop");
    let target = AgentTarget::Cluster(key.clone());
    fx.allow(&target);
    fx.reload();
    let file = ClusterFile {
        schema_version: 1,
        name: None,
        description: None,
        env: None,
        context: "c".into(),
        namespace: "shop".into(),
        server: None,
        selector: None,
        workload: None,
    };
    let created = fx.core.create_cluster(&key, &file).unwrap();
    assert!(created.cleared.agents);
    assert_eq!(fx.load().agent_cluster_access(&key), AgentAccess::default());
    assert!(fx.may(&mine("mine")));
}

#[test]
fn an_import_from_another_program_starts_with_nothing() {
    let fx = Fixture::new();
    let key = mine("openssh/web");
    fx.leave(&key);
    let done = fx.core.import_connections(&import_of("openssh/web"));
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    assert_eq!(done.cleared.len(), 1);
    assert_eq!(done.cleared[0].path, ItemPath::Server(key.clone()));
    assert_eq!(done.cleared[0].cleared, REMOVED);
    fx.assert_starts_with_nothing(&key);
}

/// The command line has no [`Core`], and goes the same way.
#[test]
fn the_command_lines_import_starts_with_nothing_too() {
    let fx = Fixture::new();
    let key = mine("putty/web");
    fx.leave(&key);
    let done = spelaionssh_core::import_connections(
        fx.personal.path(),
        &import_of("putty/web"),
        &*fx.keychain,
    );
    assert_eq!(done.cleared[0].cleared, REMOVED);
    fx.assert_starts_with_nothing(&key);
}

#[tokio::test]
async fn an_agents_proposal_accepted_starts_with_nothing() {
    let fx = Fixture::new();
    let store = Store::open(fx.personal.path().join("ssh").join(FILE_NAME))
        .await
        .unwrap();
    set_propose_connections(fx.personal.path(), true).unwrap();
    fx.reload();
    let receipt = fx
        .core
        .agent_propose_connections(
            &store,
            "codex",
            &[json!({ "host": "web.lan", "user": "u", "name": "web" })],
        )
        .await
        .unwrap();
    let key = mine("from-agents/web");
    fx.leave(&key);
    let accepted = fx
        .core
        .accept_proposal(
            &store,
            receipt.proposal.unwrap(),
            "from-agents",
            &[1].into(),
        )
        .await
        .unwrap();
    assert_eq!(
        accepted.added,
        std::slice::from_ref(&key),
        "{:?}",
        accepted.not_added
    );
    assert_eq!(accepted.cleared.len(), 1);
    assert_eq!(accepted.cleared[0].cleared, REMOVED);
    fx.assert_starts_with_nothing(&key);
}

/// A file from another machine, with `web` in it and `secret` as its password.
fn from_another_machine(secret: Option<&str>) -> Vec<u8> {
    let other = spelaionssh_testing::folder();
    put(other.path(), "servers/web.toml", WEB);
    let keychain = MemoryKeychain::default();
    if let Some(secret) = secret {
        let mut entries = keychain.entries.lock().unwrap();
        entries.insert(entry(&mine("web")), secret.into());
    }
    let config = Config::load(other.path(), &[]);
    let pass = Secret::new(PASS);
    export(&config, &keychain, &[], &pass, &pass, COST)
        .unwrap()
        .0
}

#[test]
fn an_encrypted_import_starts_with_the_password_it_brings_and_no_other() {
    for brought in [None, Some("of-this-one")] {
        let fx = Fixture::new();
        let key = mine("web");
        fx.leave(&key);
        let report = import(
            &from_another_machine(brought),
            &Secret::new(PASS),
            fx.personal.path(),
            &*fx.keychain,
            &[],
        )
        .unwrap();
        assert_eq!(report[0].outcome, ImportOutcome::Imported);
        assert_eq!(report[0].cleared, REMOVED);
        assert!(!fx.may(&key));
        assert_eq!(fx.password(&key).as_deref(), brought);
        assert!(fx.password(&mine("mine")).is_some());
    }
}

#[test]
fn an_encrypted_import_over_a_server_that_is_there_keeps_its_access() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/web.toml", WEB);
    let key = mine("web");
    fx.leave(&key);
    let report = import(
        &from_another_machine(Some("of-this-one")),
        &Secret::new(PASS),
        fx.personal.path(),
        &*fx.keychain,
        &[(spelaionssh_config::ItemKind::Server, "web".into())],
    )
    .unwrap();
    assert_eq!(report[0].outcome, ImportOutcome::Replaced);
    assert!(report[0].cleared.is_nothing());
    assert!(fx.may(&key));
}

#[test]
fn a_folder_just_trusted_starts_with_nothing() {
    let fx = Fixture::new();
    let (_team, root) = fx.team(&["web"]);
    let key = ConnectionKey::in_folder(root.clone(), ConnectionId::new("web"));
    fx.leave(&key);
    let accepted = fx.core.trust_folder(&root).unwrap();
    assert_eq!(accepted.cleared.len(), 1);
    assert_eq!(accepted.cleared[0].cleared, REMOVED);
    fx.assert_starts_with_nothing(&key);
}

#[test]
fn a_server_new_in_the_review_starts_with_nothing_and_one_that_is_back_keeps_all() {
    let fx = Fixture::new();
    let (team, root) = fx.team(&["old"]);
    fx.core.trust_folder(&root).unwrap();
    let new = ConnectionKey::in_folder(root.clone(), ConnectionId::new("new"));
    let old = ConnectionKey::in_folder(root.clone(), ConnectionId::new("old"));
    fx.leave(&new);
    fx.leave(&old);
    let old_file = team.path().join(".spelaion/servers/old.toml");
    std::fs::remove_file(&old_file).unwrap();
    put(team.path(), ".spelaion/servers/new.toml", WEB);
    fx.reload();
    let shown: Vec<_> = fx
        .review(&root)
        .into_iter()
        .filter(|item| item.item == ReviewItem::Server(ConnectionId::new("new")))
        .collect();
    assert_eq!(shown.len(), 1);
    let accepted = fx.core.accept_items(&root, &shown).unwrap();
    assert_eq!(accepted.cleared[0].cleared, REMOVED);
    fx.assert_starts_with_nothing(&new);

    // `old` was on another branch for a while, and nobody accepted that it went.
    std::fs::write(&old_file, WEB).unwrap();
    fx.reload();
    assert!(fx.review(&root).is_empty());
    assert!(fx.may(&old));
    assert!(fx.password(&old).is_some());
}

#[test]
fn with_a_keychain_that_does_not_answer_the_server_is_there_and_it_is_said() {
    let fx = Fixture::new();
    let key = mine("web");
    fx.leave(&key);
    fx.keychain.locked.store(true, Ordering::SeqCst);
    let created = fx
        .core
        .create_server(&key, &ServerFile::new("web.lan"))
        .unwrap();
    assert_eq!(
        created.cleared,
        Cleared {
            agents: true,
            password: LeftPassword::MayRemain
        }
    );
    assert!(fx.load().server(&key).is_some());
    assert!(!fx.may(&key));
    assert!(!format!("{created:?}").contains("of-an-earlier-one"));
}

#[test]
fn with_no_keychain_at_all_there_is_no_password_to_speak_of() {
    let fx = Fixture::new();
    fx.keychain.absent.store(true, Ordering::SeqCst);
    let created = fx
        .core
        .create_server(&mine("web"), &ServerFile::new("web.lan"))
        .unwrap();
    assert!(created.cleared.is_nothing());
}

#[test]
fn nothing_is_created_nor_its_password_lost_while_the_access_file_does_not_load() {
    let fx = Fixture::new();
    let key = mine("web");
    fx.leave(&key);
    put(
        fx.personal.path(),
        "ssh/agents.toml",
        "schema_version = 1\nnot toml [",
    );
    fx.reload();
    let refused = fx
        .core
        .create_server(&key, &ServerFile::new("web.lan"))
        .unwrap_err();
    assert!(matches!(refused, LayerError::Agents(_)), "{refused:?}");
    assert!(fx.load().server(&key).is_none());
    assert!(fx.password(&key).is_some());
}

#[test]
fn the_person_removes_what_is_left_and_the_password_with_it() {
    let fx = Fixture::new();
    let gone = mine("gone");
    fx.leave(&gone);
    let left = fx.core.access_left();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].path, ItemPath::Server(gone.clone()));
    assert_eq!(left[0].place, LeftPlace::NoServer);
    assert_eq!(fx.core.remove_left_access(&left[0]).unwrap(), REMOVED);
    fx.reload();
    assert!(fx.core.access_left().is_empty());
    assert_eq!(fx.password(&gone), None);
    assert!(fx.may(&mine("mine")));
    assert!(fx.password(&mine("mine")).is_some());
}

/// A folder deleted says whose password the keychain may still hold, as one server deleted does;
/// a copy, whose paths may have had one.
#[test]
fn a_folder_deleted_or_copied_says_whose_password_the_keychain_did_not_remove() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/lab/web.toml", WEB);
    fx.reload();
    fx.keychain.locked.store(true, Ordering::SeqCst);
    let lab = TreeFolder::personal("lab");
    let copy = fx.core.duplicate_folder(&lab, "copy").unwrap();
    assert_eq!(copy.cleared.len(), 1);
    assert_eq!(copy.cleared[0].path, ItemPath::Server(mine("copy/web")));
    assert_eq!(copy.cleared[0].cleared.password, LeftPassword::MayRemain);
    fx.reload();
    let shown = FolderContents {
        servers: 1,
        folders: 0,
    };
    let gone = fx.core.delete_folder(&lab, shown).unwrap();
    assert_eq!(gone.servers, [mine("lab/web")]);
    assert_eq!(gone.passwords_left, [mine("lab/web")]);

    fx.keychain.locked.store(false, Ordering::SeqCst);
    fx.reload();
    let gone = fx
        .core
        .delete_folder(&TreeFolder::personal("copy"), shown)
        .unwrap();
    assert!(gone.passwords_left.is_empty());
}
