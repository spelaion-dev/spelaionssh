//! A new server or cluster never starts with the agent access or the password an earlier one left
//! at its path (ADR-040): each way of creating one, with both left there first. And the list of
//! what is left where there is no server, which only the person removes.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    AgentAccess, AgentChange, AgentSwitch, AgentTarget, AgentsWriteError, Cleared, ClearedAt,
    ClusterFile, ClusterKey, Config, ConnectionId, ConnectionImport, ConnectionKey, FolderRoot,
    FolderTrust, ImportWriteError, ImportedServer, ItemPath, ItemReview, ItemText, LayerError,
    LeftAccessError, LeftPassword, LeftPlace, ReviewItem, ServerFile, TransferFileError,
    TrustError, change_agent_access, close_team_folder, create_server_item, open_team_folder,
    open_team_folders, save_import, write_item,
};

use passwords::Saved;

const WEB: &str = "schema_version = 1\nhost = \"web.lan\"\n";
const PANES: &str = "schema_version = 1\ncontext = \"c\"\nnamespace = \"shop\"\n";
const REMOVED: Cleared = Cleared {
    agents: true,
    password: LeftPassword::Removed,
};

struct Fixture {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
    root: FolderRoot,
}

impl Fixture {
    /// An open team folder, trusted while it had one server, `old`; and one of the person's.
    fn new() -> Self {
        let team = tempfile::tempdir().unwrap();
        put(team.path(), ".spelaion/servers/old.toml", WEB);
        let personal = tempfile::tempdir().unwrap();
        put(personal.path(), "servers/mine.toml", WEB);
        let root = open_team_folder(personal.path(), team.path()).unwrap();
        let fx = Self {
            personal,
            team,
            root,
        };
        fx.trust().unwrap();
        fx
    }

    fn config(&self) -> Config {
        Config::load(
            self.personal.path(),
            &open_team_folders(self.personal.path()).unwrap(),
        )
    }

    fn trust(&self) -> Result<Vec<ClearedAt>, TrustError> {
        self.config()
            .trust_folder(&self.root, &mut Saved::default())
            .map(|accepted| accepted.cleared)
    }

    fn team_key(&self, id: &str) -> ConnectionKey {
        ConnectionKey::in_folder(self.root.clone(), ConnectionId::new(id))
    }

    fn team_file(&self, path: &str) -> PathBuf {
        self.team.path().join(".spelaion").join(path)
    }

    /// Access left for the server `key` and its containers.
    fn leave(&self, key: &ConnectionKey) {
        self.leave_at(&AgentTarget::Server(key.clone()));
        self.leave_at(&AgentTarget::Containers(key.clone()));
    }

    fn leave_at(&self, target: &AgentTarget) {
        let_run(self.personal.path(), target, true);
    }

    fn may(&self, key: &ConnectionKey) -> bool {
        self.may_at(&AgentTarget::Server(key.clone()))
            || self.may_at(&AgentTarget::Containers(key.clone()))
    }

    /// Whether the person's file gives access there, a server or not.
    fn may_at(&self, target: &AgentTarget) -> bool {
        let path = ItemPath::from(target);
        let text = self.agents_text();
        let entries: Vec<&str> = text.split("[[access]]").skip(1).collect();
        let named = match target {
            AgentTarget::Server(key) => format!("server = \"{}\"", key.id),
            AgentTarget::Containers(key) => format!("containers_of = \"{}\"", key.id),
            AgentTarget::Cluster(key) => format!("cluster = \"{}\"", key.id),
        };
        entries.iter().any(|entry| {
            entry.contains(&named) && entry.contains("folder = ") == path.folder().is_some()
        })
    }

    fn agents_text(&self) -> String {
        fs::read_to_string(self.personal.path().join("ssh/agents.toml")).unwrap_or_default()
    }

    fn trust_text(&self) -> String {
        fs::read_to_string(self.personal.path().join("ssh/trusted-folders.toml")).unwrap()
    }

    fn break_agents(&self) {
        put(
            self.personal.path(),
            "ssh/agents.toml",
            "schema_version = 1\nnot toml [",
        );
    }

    fn review(&self) -> Vec<ItemReview> {
        match self.config().folder_trust(&self.root) {
            FolderTrust::Trusted { review } => review,
            other => panic!("{other:?}"),
        }
    }

    /// Accepts all the review shows.
    fn accept(&self, passwords: &mut Saved) -> Result<Vec<ClearedAt>, TrustError> {
        self.config()
            .accept_items(&self.root, &self.review(), passwords)
            .map(|accepted| accepted.cleared)
    }

    /// What is left, by path, and where.
    fn left(&self) -> Vec<(ItemPath, LeftPlace)> {
        self.config()
            .access_left()
            .into_iter()
            .map(|left| (left.path, left.place))
            .collect()
    }
}

fn put(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn mine(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

/// Agents let run commands on `target`, or not any more.
fn let_run(personal: &Path, target: &AgentTarget, on: bool) {
    let change = AgentChange {
        switch: AgentSwitch::RunCommands,
        on,
    };
    change_agent_access::<AgentsWriteError>(personal, target, change, |_| Ok(())).unwrap();
}

fn commands() -> AgentAccess {
    AgentAccess {
        run_commands: true,
        ..AgentAccess::default()
    }
}

fn saved_at(keys: &[ConnectionKey]) -> Saved {
    Saved {
        at: keys.iter().cloned().collect(),
        ..Saved::default()
    }
}

fn cluster() -> ClusterFile {
    ClusterFile {
        schema_version: 1,
        name: None,
        description: None,
        env: None,
        context: "c".into(),
        namespace: "shop".into(),
        server: None,
        selector: None,
        workload: None,
    }
}

fn import(ids: &[&str]) -> ConnectionImport {
    ConnectionImport {
        servers: ids
            .iter()
            .map(|id| ImportedServer {
                id: ConnectionId::new(*id),
                alias: (*id).to_owned(),
                line: None,
                server: ServerFile::new("web.lan"),
            })
            .collect(),
        profiles: Vec::new(),
        notes: Vec::new(),
    }
}

fn item(name: &str) -> ItemText {
    ItemText {
        name: name.into(),
        text: WEB.into(),
    }
}

fn server_at(key: &ConnectionKey) -> ItemPath {
    ItemPath::Server(key.clone())
}

#[test]
fn a_server_saved_as_new_finds_no_access_and_no_password() {
    let fx = Fixture::new();
    for key in [mine("lab/web"), fx.team_key("lab/web")] {
        fx.leave(&key);
        fx.leave(&mine("mine"));
        let mut passwords = saved_at(&[key.clone(), mine("mine")]);
        let created = fx
            .config()
            .create_server(&key, &ServerFile::new("web.lan"), &mut passwords)
            .unwrap();
        assert!(created.file.exists());
        assert_eq!(created.cleared, REMOVED);
        assert!(fx.config().server(&key).is_some());
        assert!(!fx.may(&key), "{}", fx.agents_text());
        // Another server's are its own.
        assert!(fx.may(&mine("mine")));
        assert_eq!(passwords.at, [mine("mine")].into());
    }
}

#[test]
fn a_new_server_where_nothing_was_left_says_nothing() {
    let fx = Fixture::new();
    let created = fx
        .config()
        .create_server(
            &mine("web"),
            &ServerFile::new("web.lan"),
            &mut Saved::default(),
        )
        .unwrap();
    assert!(created.cleared.is_nothing());
    // And makes no file of agent access.
    assert_eq!(fx.agents_text(), "");
}

#[test]
fn a_cluster_saved_as_new_finds_no_access() {
    let fx = Fixture::new();
    for key in [
        ClusterKey::personal("shop"),
        ClusterKey::in_folder(fx.root.clone(), "shop"),
    ] {
        fx.leave_at(&AgentTarget::Cluster(key.clone()));
        // A server of the same name is another thing.
        let server = ConnectionKey {
            folder: key.folder.clone(),
            id: ConnectionId::new("shop"),
        };
        fx.leave(&server);
        let created = fx.config().create_cluster(&key, &cluster()).unwrap();
        assert_eq!(
            created.cleared,
            Cleared {
                agents: true,
                password: LeftPassword::None
            }
        );
        assert!(!fx.may_at(&AgentTarget::Cluster(key)));
        assert!(fx.may(&server));
    }
}

#[test]
fn an_imported_server_finds_no_access_and_no_password() {
    let fx = Fixture::new();
    fx.leave(&mine("openssh/web"));
    fx.leave(&mine("mine"));
    let mut passwords = saved_at(&[mine("openssh/web"), mine("mine")]);
    let done = save_import(
        fx.personal.path(),
        &import(&["openssh/web", "openssh/db", "mine"]),
        &mut passwords,
    );
    assert_eq!(
        (done.written.len(), done.kept.len(), done.failed.len()),
        (2, 1, 0)
    );
    assert_eq!(
        done.cleared,
        [ClearedAt {
            path: server_at(&mine("openssh/web")),
            cleared: REMOVED
        }]
    );
    assert!(!fx.may(&mine("openssh/web")));
    // The one that was there already loses nothing.
    assert!(fx.may(&mine("mine")));
    assert_eq!(passwords.at, [mine("mine")].into());
}

#[test]
fn a_server_brought_whole_finds_no_access_and_no_password() {
    let fx = Fixture::new();
    fx.leave(&mine("web"));
    let mut passwords = saved_at(&[mine("web")]);
    let cleared = create_server_item(fx.personal.path(), &item("web"), &mut passwords, |file| {
        // What it brings is saved once the path is clear.
        assert!(!fx.may(&mine("web")));
        file().map(drop)
    })
    .unwrap();
    assert_eq!(cleared, REMOVED);
    assert!(fx.config().server(&mine("web")).is_some());
    assert!(!fx.may(&mine("web")));
    assert!(passwords.at.is_empty());

    // The way that replaces one never makes a new one.
    let error = write_item(
        fx.personal.path(),
        spelaionssh_config::ItemKind::Server,
        &item("new"),
    )
    .unwrap_err();
    assert!(
        matches!(error, TransferFileError::NotThere { .. }),
        "{error}"
    );
}

#[test]
fn saving_an_edit_never_makes_a_new_server_nor_loses_access() {
    let fx = Fixture::new();
    let gone = fx.team_key("gone");
    fx.leave(&mine("mine"));
    fx.leave(&mine("gone"));
    fx.leave(&gone);
    let config = fx.config();
    for key in [mine("gone"), gone.clone()] {
        assert!(matches!(
            config.save_server(&key, &ServerFile::new("x")),
            Err(LayerError::NotThere { .. })
        ));
    }
    assert!(matches!(
        config.save_cluster(&ClusterKey::personal("gone"), &cluster()),
        Err(LayerError::NotThere { .. })
    ));
    assert!(!fx.team_file("servers/gone.toml").exists());
    config
        .save_server(&mine("mine"), &ServerFile::new("other"))
        .unwrap();
    for key in [mine("mine"), mine("gone"), gone] {
        assert!(fx.may(&key), "{key:?}");
    }
}

#[test]
fn creating_where_something_is_loses_nothing() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/broken.toml", "not toml [");
    for key in [mine("mine"), mine("broken"), fx.team_key("old")] {
        fx.leave(&key);
        let mut passwords = saved_at(std::slice::from_ref(&key));
        let before = fx.agents_text();
        assert!(matches!(
            fx.config()
                .create_server(&key, &ServerFile::new("x"), &mut passwords),
            Err(LayerError::Taken { .. })
        ));
        assert_eq!(fx.agents_text(), before);
        assert_eq!(passwords.at, [key].into());
    }
}

#[test]
fn nothing_is_created_while_the_access_file_does_not_load() {
    let fx = Fixture::new();
    fx.break_agents();
    let before = fx.agents_text();
    let mut passwords = saved_at(&[mine("web")]);
    let config = fx.config();
    for key in [mine("web"), fx.team_key("web")] {
        let error = config
            .create_server(&key, &ServerFile::new("x"), &mut passwords)
            .unwrap_err();
        assert!(matches!(error, LayerError::Agents(_)), "{error}");
        assert!(error.to_string().contains("agents.toml"), "{error}");
    }
    assert!(matches!(
        config.create_cluster(&ClusterKey::personal("shop"), &cluster()),
        Err(LayerError::Agents(_))
    ));
    let done = save_import(fx.personal.path(), &import(&["web"]), &mut passwords);
    assert!(done.written.is_empty());
    assert!(matches!(done.failed[0].1, ImportWriteError::Agents(_)));
    assert!(matches!(
        create_server_item(fx.personal.path(), &item("web"), &mut passwords, |file| {
            file().map(drop)
        }),
        Err(TransferFileError::Agents(_))
    ));
    assert!(!fx.personal.path().join("servers/web.toml").exists());
    assert!(!fx.team_file("servers/web.toml").exists());
    assert!(!fx.personal.path().join("clusters").exists());
    assert_eq!(fx.agents_text(), before);
    assert_eq!(passwords.at, [mine("web")].into());
}

#[test]
fn a_server_that_could_not_be_written_leaves_what_was_there() {
    let fx = Fixture::new();
    fx.leave(&mine("lab/web"));
    let before = fx.agents_text();
    // Its folder cannot be made: a file has the name.
    put(fx.personal.path(), "servers/lab", "a file");
    let mut passwords = saved_at(&[mine("lab/web")]);
    fx.config()
        .create_server(&mine("lab/web"), &ServerFile::new("x"), &mut passwords)
        .unwrap_err();
    assert_eq!(fx.agents_text(), before);
    assert_eq!(passwords.at, [mine("lab/web")].into());

    // Nor one whose secrets were not saved.
    fx.leave(&mine("web"));
    let before = fx.agents_text();
    passwords.at.insert(mine("web"));
    create_server_item(fx.personal.path(), &item("web"), &mut passwords, |_| {
        Err(TransferFileError::Step {
            detail: "the keychain refused".into(),
        })
    })
    .unwrap_err();
    assert_eq!(fx.agents_text(), before);
    assert!(passwords.at.contains(&mine("web")));
}

#[test]
fn a_keychain_that_does_not_answer_stops_nothing_and_is_said() {
    let fx = Fixture::new();
    let mut passwords = Saved {
        refuses: true,
        ..saved_at(&[mine("web")])
    };
    let created = fx
        .config()
        .create_server(&mine("web"), &ServerFile::new("x"), &mut passwords)
        .unwrap();
    assert!(created.file.exists());
    assert_eq!(created.cleared.password, LeftPassword::MayRemain);
}

#[test]
fn every_server_and_cluster_of_a_folder_starts_with_nothing_when_it_is_trusted() {
    let fx = Fixture::new();
    // A clone made where another one was: nothing is trusted there yet.
    fs::remove_file(fx.personal.path().join("ssh/trusted-folders.toml")).unwrap();
    let shop = ClusterKey::in_folder(fx.root.clone(), "shop");
    put(fx.team.path(), ".spelaion/clusters/shop.toml", PANES);
    put(
        fx.team.path(),
        ".spelaion/servers/broken.toml",
        "not toml [",
    );
    fx.leave(&fx.team_key("old"));
    fx.leave(&fx.team_key("broken"));
    fx.leave(&mine("mine"));
    fx.leave_at(&AgentTarget::Cluster(shop.clone()));
    let mut passwords = saved_at(&[fx.team_key("old"), mine("mine")]);
    let mut cleared = fx
        .config()
        .trust_folder(&fx.root, &mut passwords)
        .unwrap()
        .cleared;
    cleared.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(
        cleared,
        [
            ClearedAt {
                path: server_at(&fx.team_key("old")),
                cleared: REMOVED
            },
            ClearedAt {
                path: ItemPath::Cluster(shop.clone()),
                cleared: Cleared {
                    agents: true,
                    password: LeftPassword::None
                }
            }
        ]
    );
    assert!(!fx.may(&fx.team_key("old")));
    assert!(!fx.may_at(&AgentTarget::Cluster(shop)));
    assert!(fx.may(&mine("mine")));
    assert_eq!(passwords.at, [mine("mine")].into());
    // The one that does not load is not trusted: it is new once it does, and cleared then.
    assert!(fx.may(&fx.team_key("broken")));
    put(fx.team.path(), ".spelaion/servers/broken.toml", WEB);
    fx.accept(&mut passwords).unwrap();
    assert!(!fx.may(&fx.team_key("broken")));
}

#[test]
fn trusting_again_a_folder_keeps_what_its_servers_had() {
    let fx = Fixture::new();
    fx.leave(&fx.team_key("old"));
    assert_eq!(fx.trust().unwrap(), []);
    assert!(fx.may(&fx.team_key("old")));
}

#[test]
fn a_server_new_in_the_review_starts_with_nothing_once_accepted() {
    let fx = Fixture::new();
    let (new, old) = (fx.team_key("new"), fx.team_key("old"));
    let shop = ClusterKey::in_folder(fx.root.clone(), "shop");
    put(fx.team.path(), ".spelaion/servers/new.toml", WEB);
    put(fx.team.path(), ".spelaion/servers/quiet.toml", WEB);
    put(fx.team.path(), ".spelaion/clusters/shop.toml", PANES);
    put(
        fx.team.path(),
        ".spelaion/servers/old.toml",
        &WEB.replace("web.lan", "moved.lan"),
    );
    fx.leave(&new);
    fx.leave(&old);
    fx.leave_at(&AgentTarget::Cluster(shop.clone()));
    let config = fx.config();
    // Said before, of the new ones only.
    for (path, said) in [
        (server_at(&new), true),
        (server_at(&old), false),
        (server_at(&fx.team_key("quiet")), false),
        (ItemPath::Cluster(shop.clone()), true),
        (server_at(&mine("mine")), false),
    ] {
        assert_eq!(config.accepting_removes_access(&path), said, "{path:?}");
    }
    let mut passwords = saved_at(&[new.clone(), old.clone()]);
    let cleared = fx.accept(&mut passwords).unwrap();
    assert_eq!(cleared.len(), 2);
    assert!(cleared.contains(&ClearedAt {
        path: server_at(&new),
        cleared: REMOVED
    }));
    assert!(!fx.may(&new));
    assert!(!fx.may_at(&AgentTarget::Cluster(shop)));
    // The one that changed keeps its own.
    assert!(fx.may(&old));
    assert_eq!(passwords.at, [old].into());
}

#[test]
fn a_server_reviewed_alone_starts_with_nothing_too() {
    let fx = Fixture::new();
    let new = fx.team_key("new");
    put(fx.team.path(), ".spelaion/servers/new.toml", WEB);
    fx.leave(&new);
    let accepted = fx
        .config()
        .accept_review(&new, &mut saved_at(std::slice::from_ref(&new)))
        .unwrap();
    assert_eq!(accepted.cleared[0].cleared, REMOVED);
    assert!(!fx.may(&new));
}

#[test]
fn a_server_that_comes_back_as_it_was_keeps_everything() {
    let fx = Fixture::new();
    let old = fx.team_key("old");
    fx.leave(&old);
    let mut passwords = saved_at(std::slice::from_ref(&old));
    // Another branch, and back.
    fs::remove_file(fx.team_file("servers/old.toml")).unwrap();
    assert_eq!(fx.review().len(), 1);
    assert!(fx.may(&old));
    put(fx.team.path(), ".spelaion/servers/old.toml", WEB);
    assert!(fx.review().is_empty());
    assert_eq!(fx.trust().unwrap(), []);
    assert!(fx.may(&old));

    // Its removal accepted, by itself it takes nothing; the one that comes later is new.
    fs::remove_file(fx.team_file("servers/old.toml")).unwrap();
    assert_eq!(fx.accept(&mut passwords).unwrap(), []);
    assert!(fx.may(&old));
    assert_eq!(passwords.at, [old.clone()].into());
    put(fx.team.path(), ".spelaion/servers/old.toml", WEB);
    assert_eq!(fx.accept(&mut passwords).unwrap()[0].cleared, REMOVED);
    assert!(!fx.may(&old));
}

#[test]
fn nothing_new_is_accepted_while_the_access_file_does_not_load() {
    let fx = Fixture::new();
    fx.break_agents();
    let before = fx.trust_text();
    // A change of what was trusted is accepted: it clears nothing.
    put(
        fx.team.path(),
        ".spelaion/servers/old.toml",
        &WEB.replace("web.lan", "moved.lan"),
    );
    put(fx.team.path(), ".spelaion/servers/new.toml", WEB);
    let mut passwords = saved_at(&[fx.team_key("new")]);
    assert!(matches!(
        fx.accept(&mut passwords),
        Err(TrustError::Agents(_))
    ));
    assert!(matches!(fx.trust(), Err(TrustError::Agents(_))));
    assert_eq!(fx.trust_text(), before);
    assert_eq!(passwords.at, [fx.team_key("new")].into());
    let changed: Vec<ItemReview> = fx
        .review()
        .into_iter()
        .filter(|review| review.item == ReviewItem::Server(ConnectionId::new("old")))
        .collect();
    fx.config()
        .accept_items(&fx.root, &changed, &mut passwords)
        .unwrap();
}

#[test]
fn the_list_has_the_paths_with_access_and_no_server() {
    let fx = Fixture::new();
    fs::remove_file(fx.team_file("servers/old.toml")).unwrap();
    put(fx.personal.path(), "servers/broken.toml", "not toml [");
    put(fx.personal.path(), "clusters/broken.toml", "not toml [");
    fx.leave(&mine("gone"));
    fx.leave(&mine("mine"));
    fx.leave(&mine("broken"));
    fx.leave(&fx.team_key("old"));
    fx.leave_at(&AgentTarget::Cluster(ClusterKey::personal("gone")));
    fx.leave_at(&AgentTarget::Cluster(ClusterKey::personal("broken")));
    assert_eq!(
        fx.left(),
        [
            (server_at(&mine("gone")), LeftPlace::NoServer),
            // On another branch, say: listed, and only the person removes it.
            (server_at(&fx.team_key("old")), LeftPlace::NoServer),
            (
                ItemPath::Cluster(ClusterKey::personal("gone")),
                LeftPlace::NoServer
            ),
        ]
    );
    let left = fx.config().access_left();
    assert_eq!(
        (left[0].access, left[0].containers),
        (commands(), commands())
    );
}

#[test]
fn a_folder_closed_or_out_of_reach_is_never_one_with_no_servers() {
    let fx = Fixture::new();
    let old = fx.team_key("old");
    let shop = ClusterKey::in_folder(fx.root.clone(), "shop");
    fx.leave(&old);
    fx.leave_at(&AgentTarget::Cluster(shop.clone()));
    let before = fx.agents_text();
    let unavailable = [
        (server_at(&old), LeftPlace::Unavailable),
        (ItemPath::Cluster(shop), LeftPlace::Unavailable),
    ];

    close_team_folder(fx.personal.path(), &fx.root).unwrap();
    assert_eq!(fx.left(), unavailable);
    open_team_folder(fx.personal.path(), fx.team.path()).unwrap();
    assert_eq!(fx.left().len(), 1, "the server is there again");

    // Its drive is gone: nothing can be told of it.
    let away = fx.team.path().join("away");
    fs::rename(fx.team.path().join(".spelaion"), &away).unwrap();
    assert_eq!(fx.left(), unavailable);
    // Nothing is created there either, whatever is left.
    assert!(matches!(
        fx.config().create_server(
            &fx.team_key("new"),
            &ServerFile::new("x"),
            &mut Saved::default()
        ),
        Err(LayerError::Unreachable(_))
    ));
    assert_eq!(fx.agents_text(), before);
}

#[test]
fn a_folder_that_went_since_it_was_loaded_gets_no_new_server() {
    let fx = Fixture::new();
    let loaded = fx.config();
    let new = fx.team_key("new");
    fx.leave(&new);
    fs::rename(
        fx.team.path().join(".spelaion"),
        fx.team.path().join("away"),
    )
    .unwrap();
    let mut passwords = saved_at(std::slice::from_ref(&new));
    assert!(matches!(
        loaded.create_server(&new, &ServerFile::new("x"), &mut passwords),
        Err(LayerError::Unreachable(_))
    ));
    assert!(fx.may(&new));
    assert_eq!(passwords.at, [new].into());
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_nowhere_now_is_not_taken_for_no_server() {
    let fx = Fixture::new();
    std::os::unix::fs::symlink(
        fx.personal.path().join("not-mounted.toml"),
        fx.personal.path().join("servers/linked.toml"),
    )
    .unwrap();
    fx.leave(&mine("linked"));
    assert_eq!(
        fx.left(),
        [(server_at(&mine("linked")), LeftPlace::Unavailable)]
    );
}

#[test]
fn removing_takes_the_entries_and_the_password_of_that_path_only() {
    let fx = Fixture::new();
    fx.leave(&mine("gone"));
    fx.leave(&mine("mine"));
    fx.leave(&fx.team_key("gone"));
    let left = fx.config().access_left();
    let mut passwords = saved_at(&[mine("gone"), mine("mine"), fx.team_key("gone")]);
    let cleared = fx
        .config()
        .remove_left_access(&left[0], &mut passwords)
        .unwrap();
    assert_eq!(cleared, REMOVED);
    assert!(!fx.may(&mine("gone")));
    assert!(fx.may(&mine("mine")));
    assert!(fx.may(&fx.team_key("gone")));
    assert_eq!(passwords.at, [mine("mine"), fx.team_key("gone")].into());
    // Asked twice, there is nothing left to remove.
    assert!(matches!(
        fx.config().remove_left_access(&left[0], &mut passwords),
        Err(LeftAccessError::ChangedSinceShown)
    ));
}

#[test]
fn removing_what_a_closed_folder_left_is_the_persons_choice() {
    let fx = Fixture::new();
    let old = fx.team_key("old");
    fx.leave(&old);
    close_team_folder(fx.personal.path(), &fx.root).unwrap();
    let left = fx.config().access_left();
    let loaded = fx.config();
    let mut passwords = saved_at(std::slice::from_ref(&old));
    // Opened again meanwhile: its server is there, and what was asked is not so any more.
    open_team_folder(fx.personal.path(), fx.team.path()).unwrap();
    assert!(matches!(
        loaded.remove_left_access(&left[0], &mut passwords),
        Err(LeftAccessError::ChangedSinceShown)
    ));
    assert!(fx.may(&old));
    assert_eq!(passwords.at, [old.clone()].into());
    close_team_folder(fx.personal.path(), &fx.root).unwrap();
    loaded.remove_left_access(&left[0], &mut passwords).unwrap();
    assert!(!fx.may(&old));
    assert!(passwords.at.is_empty());
}

#[test]
fn a_server_put_there_since_the_list_was_shown_loses_nothing() {
    let fx = Fixture::new();
    fx.leave(&mine("gone"));
    let loaded = fx.config();
    let left = loaded.access_left();
    put(fx.personal.path(), "servers/gone.toml", WEB);
    let mut passwords = saved_at(&[mine("gone")]);
    assert!(matches!(
        loaded.remove_left_access(&left[0], &mut passwords),
        Err(LeftAccessError::ChangedSinceShown)
    ));
    assert!(fx.may(&mine("gone")));
    assert_eq!(passwords.at, [mine("gone")].into());
}

#[test]
fn removing_keeps_the_password_of_a_server_whose_name_differs_only_in_case() {
    let fx = Fixture::new();
    // Windows' credentials do not tell `MINE` from `mine`.
    fx.leave(&mine("MINE"));
    let left = fx.config().access_left();
    assert_eq!(left.len(), 1);
    let mut passwords = saved_at(&[mine("MINE")]);
    fx.config()
        .remove_left_access(&left[0], &mut passwords)
        .unwrap();
    assert!(!fx.may(&mine("MINE")));
    assert_eq!(passwords.at, [mine("MINE")].into());
}
