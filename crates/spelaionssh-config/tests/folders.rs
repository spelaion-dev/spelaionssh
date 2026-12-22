//! Changing the connection tree's folders (CONN-6, CONN-2, SSH-304), and moving and deleting one
//! server (SSH-314): what follows a folder that moves, what refuses, and the ways out of `servers/`, past a review or onto another server's
//! agent access that must stay shut.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    AgentAccess, Cleared, ClearedAt, ClusterKey, Config, ConnectionId, ConnectionKey,
    FolderContents, FolderError, FolderFile, FolderRoot, FolderTrust, IdProblem, ItemPath,
    LayerError, LeftPassword, TreeFolder, open_team_folder, open_team_folders, set_agent_access,
    set_team_folder_read_only,
};

use passwords::Saved;

const WEB: &str = "schema_version = 1\n# the front end\nhost = \"web.lan\"\n";
const CLUSTER: &str =
    "schema_version = 1\n# ours\ncontext = \"c\"\nnamespace = \"shop\"\nserver = \"lab/web\"\n";

struct Fixture {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
    root: FolderRoot,
}

impl Fixture {
    /// `lab/` with two servers, one in a folder below, and a team folder, trusted, the same.
    fn new() -> Self {
        let team = tempfile::tempdir().unwrap();
        let fx = Self {
            root: {
                fs::create_dir_all(team.path().join(".spelaion/servers")).unwrap();
                spelaionssh_config::team_folder_root(team.path()).unwrap()
            },
            personal: tempfile::tempdir().unwrap(),
            team,
        };
        for base in ["", ".spelaion/"] {
            let dir = if base.is_empty() {
                &fx.personal
            } else {
                &fx.team
            };
            put(dir.path(), &format!("{base}servers/lab/web.toml"), WEB);
            put(
                dir.path(),
                &format!("{base}servers/lab/deep/db.toml"),
                &WEB.replace("web.lan", "db.lan"),
            );
            put(
                dir.path(),
                &format!("{base}servers/lab/_folder.toml"),
                "schema_version = 1\n# lab's\nname = \"The lab\"\nuser = \"ops\"\n",
            );
        }
        open_team_folder(fx.personal.path(), fx.team.path()).unwrap();
        fx.config()
            .trust_folder(&fx.root, &mut Saved::default())
            .unwrap();
        fx
    }

    fn config(&self) -> Config {
        Config::load(
            self.personal.path(),
            &open_team_folders(self.personal.path()).unwrap(),
        )
    }

    fn mine(&self, path: &str) -> PathBuf {
        self.personal.path().join("servers").join(native(path))
    }

    fn theirs(&self, path: &str) -> PathBuf {
        self.team
            .path()
            .join(native(".spelaion/servers"))
            .join(native(path))
    }

    fn team_folder(&self, path: &str) -> TreeFolder {
        TreeFolder::in_folder(self.root.clone(), path)
    }

    fn team_key(&self, id: &str) -> ConnectionKey {
        ConnectionKey::in_folder(self.root.clone(), ConnectionId::new(id))
    }

    fn review(&self) -> Vec<String> {
        match self.config().folder_trust(&self.root) {
            FolderTrust::Trusted { review } => review.iter().map(|r| r.item.label()).collect(),
            other => panic!("{other:?}"),
        }
    }

    fn agents_text(&self) -> String {
        fs::read_to_string(self.personal.path().join("ssh/agents.toml")).unwrap_or_default()
    }

    /// Every file of the personal and team folders with what it holds, to see nothing changed.
    fn everything(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let mut found = Vec::new();
        for dir in [self.personal.path(), self.team.path()] {
            all_files(dir, &mut found);
        }
        found.sort();
        found
    }
}

fn all_files(dir: &Path, into: &mut Vec<(PathBuf, Vec<u8>)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            into.push((entry.path(), Vec::new()));
            all_files(&entry.path(), into);
        } else {
            into.push((entry.path(), fs::read(entry.path()).unwrap_or_default()));
        }
    }
}

/// `path` with this system's separators: `mklink` reads a `/` as an option.
fn native(path: &str) -> PathBuf {
    path.split('/').collect()
}

fn put(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn mine(path: &str) -> TreeFolder {
    TreeFolder::personal(path)
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn commands() -> AgentAccess {
    AgentAccess {
        run_commands: true,
        ..AgentAccess::default()
    }
}

#[cfg(unix)]
fn link_directory(to: &Path, link: &Path) -> bool {
    std::os::unix::fs::symlink(to, link).unwrap();
    true
}

/// A junction, which needs no privilege on Windows.
#[cfg(windows)]
fn link_directory(to: &Path, link: &Path) -> bool {
    std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(to)
        .output()
        .unwrap()
        .status
        .success()
}

#[test]
fn a_new_folder_shows_while_it_is_empty() {
    let fx = Fixture::new();
    let made = fx.config().create_folder(&mine(""), " Prod ").unwrap();
    assert_eq!(made, mine("Prod"));
    let inside = fx.config().create_folder(&made, "eu").unwrap();
    assert_eq!(inside, mine("Prod/eu"));
    let paths: Vec<String> = fx
        .config()
        .folders()
        .into_iter()
        .filter(|folder| folder.layer.is_none())
        .map(|folder| folder.path)
        .collect();
    assert_eq!(paths, ["Prod", "Prod/eu", "lab"]);
    // One already there is not written over, whatever the case of its letters.
    for name in ["Prod", "PROD", "lab"] {
        let error = fx.config().create_folder(&mine(""), name).unwrap_err();
        assert!(
            matches!(error, FolderError::Taken { .. }),
            "{name}: {error}"
        );
    }
}

#[test]
fn a_directory_the_tree_does_not_show_becomes_the_folder() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/old/README.md", "kept");
    fx.config().create_folder(&mine(""), "old").unwrap();
    assert!(fx.mine("old/_folder.toml").exists());
    assert_eq!(
        fs::read_to_string(fx.mine("old/README.md")).unwrap(),
        "kept"
    );
}

#[test]
fn no_name_leads_out_of_the_connections_directory() {
    let fx = Fixture::new();
    let before = fx.everything();
    let bad = [
        "",
        " ",
        ".",
        "..",
        "../out",
        "..\\out",
        "a/b",
        "a\\b",
        "/out",
        "C:",
        "C:\\out",
        "\\\\host\\share",
        "nul",
        "CON",
        "com1.d",
        "lpt9",
        "out.",
        "out..",
        "a\0b",
        "a\nb",
        "a:stream",
        ".git",
        "_folder.toml",
        "_x",
        "a?",
        "a*",
    ];
    for name in bad {
        let config = fx.config();
        for error in [
            config.create_folder(&mine(""), name).unwrap_err(),
            config.create_folder(&mine("lab"), name).unwrap_err(),
            config
                .create_folder(&fx.team_folder("lab"), name)
                .unwrap_err(),
            config.rename_folder(&mine("lab"), name).unwrap_err(),
            config
                .rename_folder(&fx.team_folder("lab"), name)
                .unwrap_err(),
        ] {
            assert!(
                matches!(error, FolderError::InvalidName { .. }),
                "{name:?}: {error}"
            );
        }
    }
    // Nor does a folder's path, which only the tree gives: one it does not show is no folder.
    for path in [
        "..",
        "../servers/lab",
        "lab/..",
        "lab/../lab",
        "lab/",
        "/lab",
        "./lab",
        "",
        "LAB",
        "gone",
    ] {
        let config = fx.config();
        let there = mine(path);
        for error in [
            config.rename_folder(&there, "new").unwrap_err(),
            config.move_folder(&there, &mine("")).unwrap_err(),
            config
                .duplicate_folder(&there, "new", &mut Saved::default())
                .unwrap_err(),
            config
                .delete_folder(&there, FolderContents::default())
                .unwrap_err(),
            config
                .save_folder_defaults(&there, &FolderFile::new())
                .unwrap_err(),
        ] {
            assert!(
                matches!(error, FolderError::NotFound { .. }),
                "{path:?}: {error}"
            );
        }
        if !path.is_empty() {
            for error in [
                config.move_folder(&mine("lab"), &there).unwrap_err(),
                config.create_folder(&there, "new").unwrap_err(),
            ] {
                assert!(
                    matches!(error, FolderError::NotFound { .. }),
                    "{path:?}: {error}"
                );
            }
        }
    }
    assert_eq!(fx.everything(), before);
}

#[test]
fn a_reserved_name_says_why() {
    let fx = Fixture::new();
    match fx.config().create_folder(&mine(""), "nul").unwrap_err() {
        FolderError::InvalidName { name, reason } => {
            assert_eq!((name.as_str(), reason), ("nul", IdProblem::Reserved));
        }
        other => panic!("{other}"),
    }
}

#[test]
fn a_link_is_neither_followed_nor_moved() {
    let fx = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    put(outside.path(), "secret.toml", WEB);
    if !link_directory(outside.path(), &fx.mine("lab/out")) {
        panic!("no link could be made here");
    }
    let contents = fx.config().folder_contents(&mine("lab")).unwrap();
    assert_eq!(
        contents,
        FolderContents {
            servers: 2,
            folders: 1
        }
    );
    for error in [
        fx.config().rename_folder(&mine("lab"), "new").unwrap_err(),
        fx.config()
            .duplicate_folder(&mine("lab"), "new", &mut Saved::default())
            .unwrap_err(),
        fx.config()
            .move_folder(&mine("lab"), &fx.team_folder(""))
            .unwrap_err(),
    ] {
        assert!(matches!(error, FolderError::Link { .. }), "{error}");
    }
    // Through the link nothing is a folder, and its name is taken.
    let error = fx
        .config()
        .create_folder(&mine("lab/out"), "x")
        .unwrap_err();
    assert!(matches!(error, FolderError::NotFound { .. }), "{error}");
    let error = fx.config().create_folder(&mine("lab"), "out").unwrap_err();
    assert!(matches!(error, FolderError::Taken { .. }), "{error}");
    // Deleting the folder leaves the link and what it leads to.
    fx.config().delete_folder(&mine("lab"), contents).unwrap();
    assert!(outside.path().join("secret.toml").exists());
    assert!(fx.mine("lab/out").exists());
    assert!(!fx.mine("lab/web.toml").exists());
}

#[test]
fn a_folder_swapped_for_a_link_after_loading_is_not_followed() {
    let fx = Fixture::new();
    let config = fx.config();
    let outside = tempfile::tempdir().unwrap();
    put(outside.path(), "web.toml", WEB);
    put(outside.path(), "deep/db.toml", WEB);
    fs::remove_dir_all(fx.mine("lab")).unwrap();
    assert!(link_directory(outside.path(), &fx.mine("lab")));
    let shown = FolderContents {
        servers: 2,
        folders: 1,
    };
    let errors = [
        config.delete_folder(&mine("lab"), shown).unwrap_err(),
        config.rename_folder(&mine("lab"), "new").unwrap_err(),
        config.create_folder(&mine("lab"), "new").unwrap_err(),
        config
            .save_folder_defaults(&mine("lab"), &FolderFile::new())
            .unwrap_err(),
    ];
    for error in errors {
        assert!(matches!(error, FolderError::Link { .. }), "{error}");
    }
    assert!(outside.path().join("web.toml").exists());
    assert!(!outside.path().join("_folder.toml").exists());
}

#[test]
fn a_rename_keeps_every_file_and_shows_the_new_name() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/lab/README.md", "kept");
    let moved = fx.config().rename_folder(&mine("lab"), "Office").unwrap();
    assert_eq!(moved.folder, mine("Office"));
    assert_eq!(
        moved.servers,
        [
            (key("lab/deep/db"), key("Office/deep/db")),
            (key("lab/web"), key("Office/web")),
        ]
    );
    assert_eq!(fs::read_to_string(fx.mine("Office/web.toml")).unwrap(), WEB);
    assert_eq!(
        fs::read_to_string(fx.mine("Office/README.md")).unwrap(),
        "kept"
    );
    let file = fs::read_to_string(fx.mine("Office/_folder.toml")).unwrap();
    assert!(!file.contains("The lab"), "{file}");
    assert!(file.contains("user = \"ops\""), "{file}");
    assert!(!fx.mine("lab").exists());
}

#[test]
fn a_rename_can_change_only_the_case_of_its_letters() {
    let fx = Fixture::new();
    set_agent_access(fx.personal.path(), &key("lab/web"), commands()).unwrap();
    let moved = fx.config().rename_folder(&mine("lab"), "LAB").unwrap();
    assert_eq!(moved.servers.len(), 2);
    let config = fx.config();
    assert!(config.server(&key("LAB/web")).is_some());
    assert!(config.server(&key("lab/web")).is_none());
    assert!(config.agent_access(&key("LAB/web")).run_commands);
    assert!(!config.agent_access(&key("lab/web")).any());
}

#[test]
fn a_folder_is_never_merged_into_another() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/office/web.toml", WEB);
    put(fx.personal.path(), "servers/prod/LAB/README.md", "a note");
    put(fx.personal.path(), "servers/prod/web.toml", WEB);
    put(fx.personal.path(), "servers/empty/below/.keep-not", "");
    fs::remove_file(fx.mine("empty/below/.keep-not")).unwrap();
    let before = fx.everything();
    for error in [
        fx.config()
            .rename_folder(&mine("lab"), "office")
            .unwrap_err(),
        fx.config()
            .rename_folder(&mine("lab"), "OFFICE")
            .unwrap_err(),
        fx.config()
            .move_folder(&mine("lab"), &mine("prod"))
            .unwrap_err(),
    ] {
        assert!(matches!(error, FolderError::Taken { .. }), "{error}");
    }
    assert_eq!(fx.everything(), before);
    // A directory with nothing at all in it, which the tree does not show, is not in the way.
    fx.config().rename_folder(&mine("lab"), "empty").unwrap();
    assert!(fx.mine("empty/web.toml").exists());
    assert!(!fx.mine("empty/below").exists());
}

#[test]
fn a_folder_does_not_go_into_itself() {
    let fx = Fixture::new();
    for into in ["lab", "lab/deep"] {
        let error = fx
            .config()
            .move_folder(&mine("lab"), &mine(into))
            .unwrap_err();
        assert!(matches!(error, FolderError::IntoItself), "{error}");
    }
}

#[test]
fn clusters_follow_a_server_that_moves_with_its_folder() {
    let fx = Fixture::new();
    let shop = put(fx.personal.path(), "clusters/shop.toml", CLUSTER);
    let other = put(
        fx.personal.path(),
        "clusters/other.toml",
        &CLUSTER.replace("lab/web", "laboratory/web"),
    );
    fx.config().create_folder(&mine(""), "prod").unwrap();
    fx.config()
        .move_folder(&mine("lab"), &mine("prod"))
        .unwrap();
    let text = fs::read_to_string(&shop).unwrap();
    assert_eq!(text, CLUSTER.replace("lab/web", "prod/lab/web"));
    assert!(
        fs::read_to_string(other)
            .unwrap()
            .contains("\"laboratory/web\"")
    );
}

#[test]
fn a_cluster_that_does_not_load_stops_a_move_before_anything_changes() {
    let fx = Fixture::new();
    put(
        fx.personal.path(),
        "clusters/shop.toml",
        &format!("{CLUSTER}kubectl = \"evil\"\n"),
    );
    set_agent_access(fx.personal.path(), &key("lab/web"), commands()).unwrap();
    let before = fx.everything();
    let error = fx.config().rename_folder(&mine("lab"), "new").unwrap_err();
    assert!(matches!(error, FolderError::Layer(_)), "{error}");
    assert_eq!(fx.everything(), before);
}

#[test]
fn a_folder_a_cluster_is_reached_through_is_not_deleted() {
    let fx = Fixture::new();
    put(fx.personal.path(), "clusters/shop.toml", CLUSTER);
    let before = fx.everything();
    let shown = fx.config().folder_contents(&mine("lab")).unwrap();
    for error in [
        fx.config().delete_folder(&mine("lab"), shown).unwrap_err(),
        fx.config()
            .move_folder(&mine("lab"), &fx.team_folder(""))
            .unwrap_err(),
    ] {
        match error {
            FolderError::UsedByClusters { clusters } => {
                assert_eq!(clusters, [ClusterKey::personal("shop")]);
            }
            other => panic!("{other}"),
        }
    }
    assert_eq!(fx.everything(), before);
    // The team folder's own `lab` is another one: nothing there names it.
    let shown = fx.config().folder_contents(&fx.team_folder("lab")).unwrap();
    fx.config()
        .delete_folder(&fx.team_folder("lab"), shown)
        .unwrap();
}

#[test]
fn agent_access_follows_each_server_and_no_other_gets_it() {
    let fx = Fixture::new();
    let text = "schema_version = 1\n\n# the front end\n[[access]]\nserver = \"lab/web\" # mine\nrun_commands = true\n\n\
                [[access]]\nserver = \"lab/web\"\ncontainers = true\nread_files = true\n\n\
                # what was there once\n[[access]]\nserver = \"office/deep/db\"\nwrite_files = true\n\n\
                [[access]]\nserver = \"laboratory/web\"\nrun_commands = true\n";
    put(fx.personal.path(), "ssh/agents.toml", text);
    let moved = fx.config().rename_folder(&mine("lab"), "office").unwrap();
    assert!(moved.agents_off.is_empty());
    let config = fx.config();
    assert_eq!(config.agent_access(&key("office/web")), commands());
    assert!(config.agent_container_access(&key("office/web")).read_files);
    // It named a server that was not there: the one there now was never given anything.
    assert!(!config.agent_access(&key("office/deep/db")).any());
    assert!(!config.agent_access(&key("lab/web")).any());
    let now = fx.agents_text();
    assert!(now.contains("# the front end"), "{now}");
    assert!(now.contains("server = \"office/web\" # mine"), "{now}");
    assert!(now.contains("server = \"laboratory/web\""), "{now}");
}

#[test]
fn agent_access_written_in_one_line_follows_too() {
    let fx = Fixture::new();
    put(
        fx.personal.path(),
        "ssh/agents.toml",
        "schema_version = 1\naccess = [{ server = \"lab/web\", run_commands = true }, { server = \"new/deep/db\", run_commands = true }]\n",
    );
    fx.config().rename_folder(&mine("lab"), "new").unwrap();
    let config = fx.config();
    assert!(config.agent_access(&key("new/web")).run_commands);
    assert!(!config.agent_access(&key("new/deep/db")).any());
}

#[test]
fn agents_lose_a_server_its_new_folder_makes_another() {
    let fx = Fixture::new();
    for (folder, says) in [
        ("prod", "env = \"prod\"\n"),
        ("same", "tags = [\"x\"]\nuser = \"ignored\"\n"),
    ] {
        put(
            fx.personal.path(),
            &format!("servers/{folder}/_folder.toml"),
            &format!("schema_version = 1\n{says}"),
        );
    }
    set_agent_access(fx.personal.path(), &key("lab/web"), commands()).unwrap();
    // Its own folder's `user` still wins and the tags are only for people: the same server.
    let moved = fx
        .config()
        .move_folder(&mine("lab"), &mine("same"))
        .unwrap();
    assert!(moved.agents_off.is_empty());
    assert!(fx.config().agent_access(&key("same/lab/web")).run_commands);
    // Now a production server, which asks twice to turn agents on (MCP-8).
    let moved = fx
        .config()
        .move_folder(&mine("same/lab"), &mine("prod"))
        .unwrap();
    assert_eq!(moved.agents_off, [key("prod/lab/web")]);
    assert!(!fx.config().agent_access(&key("prod/lab/web")).any());
    assert!(!fx.agents_text().contains("lab/web"));
}

#[test]
fn a_copy_never_has_agent_access() {
    let fx = Fixture::new();
    set_agent_access(fx.personal.path(), &key("lab/web"), commands()).unwrap();
    set_agent_access(fx.personal.path(), &key("copy/web"), commands()).unwrap();
    let mut passwords = Saved {
        at: [key("copy/deep/db")].into(),
        ..Saved::default()
    };
    let (copy, cleared) = fx
        .config()
        .duplicate_folder(&mine("lab"), "copy", &mut passwords)
        .unwrap();
    assert_eq!(copy, mine("copy"));
    let at = |id, agents, password| ClearedAt {
        path: ItemPath::Server(key(id)),
        cleared: Cleared { agents, password },
    };
    assert_eq!(
        cleared,
        [
            at("copy/deep/db", false, LeftPassword::Removed),
            at("copy/web", true, LeftPassword::None),
        ]
    );
    assert!(passwords.at.is_empty());
    let config = fx.config();
    assert!(config.agent_access(&key("lab/web")).run_commands);
    assert!(!config.agent_access(&key("copy/web")).any());
}

#[test]
fn a_deleted_folder_leaves_no_access_for_a_server_put_there_later() {
    let fx = Fixture::new();
    set_agent_access(fx.personal.path(), &key("lab/web"), commands()).unwrap();
    let shown = fx.config().folder_contents(&mine("lab")).unwrap();
    let gone = fx.config().delete_folder(&mine("lab"), shown).unwrap();
    assert_eq!(gone, [key("lab/deep/db"), key("lab/web")]);
    put(fx.personal.path(), "servers/lab/web.toml", WEB);
    assert!(!fx.config().agent_access(&key("lab/web")).any());
}

#[test]
fn an_agents_file_that_does_not_load_stops_the_change() {
    let fx = Fixture::new();
    put(
        fx.personal.path(),
        "ssh/agents.toml",
        "schema_version = 1\nnot toml [",
    );
    let before = fx.everything();
    let shown = fx.config().folder_contents(&mine("lab")).unwrap();
    for error in [
        fx.config().rename_folder(&mine("lab"), "new").unwrap_err(),
        fx.config()
            .duplicate_folder(&mine("lab"), "new", &mut Saved::default())
            .unwrap_err(),
        fx.config().delete_folder(&mine("lab"), shown).unwrap_err(),
        fx.config()
            .move_folder(&mine("lab"), &fx.team_folder("lab"))
            .unwrap_err(),
    ] {
        assert!(matches!(error, FolderError::Agents(_)), "{error}");
    }
    assert_eq!(fx.everything(), before);
}

#[test]
fn a_copy_has_everything_the_folder_says_under_another_name() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/lab/broken.toml", "not toml [");
    put(fx.personal.path(), "servers/lab/README.md", "not copied");
    let (copy, _) = fx
        .config()
        .duplicate_folder(&mine("lab"), "The lab: copy", &mut Saved::default())
        .unwrap();
    assert_eq!(copy, mine("The lab- copy"));
    let text = fs::read_to_string(fx.mine("The lab- copy/_folder.toml")).unwrap();
    assert!(text.contains("name = \"The lab: copy\""), "{text}");
    assert!(text.contains("# lab's"), "{text}");
    assert_eq!(
        fs::read_to_string(fx.mine("The lab- copy/broken.toml")).unwrap(),
        "not toml ["
    );
    assert!(!fx.mine("The lab- copy/README.md").exists());
    let (again, _) = fx
        .config()
        .duplicate_folder(&mine("lab"), "The lab: copy", &mut Saved::default())
        .unwrap();
    assert_eq!(again, mine("The lab- copy-2"));
}

#[test]
fn deleting_says_what_goes_and_keeps_what_the_app_does_not_read() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/lab/deep/README.md", "kept");
    let shown = fx.config().folder_contents(&mine("lab")).unwrap();
    assert_eq!(
        shown,
        FolderContents {
            servers: 2,
            folders: 1
        }
    );
    // One appears after the person was asked: not what they agreed to.
    let config = fx.config();
    put(fx.personal.path(), "servers/lab/new.toml", WEB);
    for config in [config, fx.config()] {
        let error = config.delete_folder(&mine("lab"), shown).unwrap_err();
        assert!(matches!(error, FolderError::Changed { .. }), "{error}");
    }
    assert!(fx.mine("lab/web.toml").exists());
    let shown = fx.config().folder_contents(&mine("lab")).unwrap();
    fx.config().delete_folder(&mine("lab"), shown).unwrap();
    assert_eq!(
        fs::read_to_string(fx.mine("lab/deep/README.md")).unwrap(),
        "kept"
    );
    assert!(!fx.mine("lab/_folder.toml").exists());
    let error = fx.config().folder_contents(&mine("lab")).unwrap_err();
    assert!(matches!(error, FolderError::NotFound { .. }), "{error}");
}

#[test]
fn defaults_are_saved_keeping_the_rest_of_the_file() {
    let fx = Fixture::new();
    let mut defaults = fx.config().folder_defaults(&mine("lab")).unwrap();
    assert_eq!(defaults.user.as_deref(), Some("ops"));
    defaults.user = Some("root".into());
    defaults.port = Some(2222);
    fx.config()
        .save_folder_defaults(&mine("lab"), &defaults)
        .unwrap();
    let text = fs::read_to_string(fx.mine("lab/_folder.toml")).unwrap();
    assert_eq!(
        text,
        "schema_version = 1\n# lab's\nname = \"The lab\"\nuser = \"root\"\nport = 2222\n"
    );
    // A folder with no file of its own gets one.
    assert_eq!(
        fx.config().folder_defaults(&mine("lab/deep")).unwrap(),
        FolderFile::new()
    );
    let mut deep = FolderFile::new();
    deep.env = Some("dev".into());
    fx.config()
        .save_folder_defaults(&mine("lab/deep"), &deep)
        .unwrap();
    let inherited = fx.config().folder_inherited(None, "lab/deep").unwrap();
    assert_eq!(inherited.server().user.as_deref(), Some("root"));
    assert_eq!(inherited.server().env, None);
    // One that does not load is never written over.
    let file = put(
        fx.personal.path(),
        "servers/lab/_folder.toml",
        "schema_version = 9\n",
    );
    assert!(fx.config().folder_defaults(&mine("lab")).is_err());
    fx.config()
        .save_folder_defaults(&mine("lab"), &defaults)
        .unwrap_err();
    assert_eq!(fs::read_to_string(file).unwrap(), "schema_version = 9\n");
}

#[test]
fn a_change_in_a_trusted_team_folder_needs_no_review() {
    let fx = Fixture::new();
    let team = |path: &str| fx.team_folder(path);
    put(fx.team.path(), ".spelaion/clusters/shop.toml", CLUSTER);
    fx.config()
        .trust_folder(&fx.root, &mut Saved::default())
        .unwrap();
    fx.config().create_folder(&team(""), "prod").unwrap();
    assert_eq!(fx.review(), Vec::<String>::new());
    fx.config()
        .move_folder(&team("lab"), &team("prod"))
        .unwrap();
    assert_eq!(fx.review(), Vec::<String>::new());
    fx.config().rename_folder(&team("prod/lab"), "Lab").unwrap();
    fx.config()
        .duplicate_folder(&team("prod/Lab"), "copy", &mut Saved::default())
        .unwrap();
    let mut defaults = fx.config().folder_defaults(&team("prod")).unwrap();
    defaults.user = Some("ops".into());
    fx.config()
        .save_folder_defaults(&team("prod"), &defaults)
        .unwrap();
    assert_eq!(fx.review(), Vec::<String>::new());
    fx.config()
        .resolve_with(&fx.team_key("prod/Lab/web"), &|_| None)
        .unwrap();
    fx.config()
        .resolve_with(&fx.team_key("prod/copy/web"), &|_| None)
        .unwrap();
    // The cluster reached through `lab/web` followed it.
    let text = fs::read_to_string(fx.team.path().join(".spelaion/clusters/shop.toml")).unwrap();
    assert!(text.contains("\"prod/Lab/web\""), "{text}");
    let shown = fx.config().folder_contents(&team("prod/copy")).unwrap();
    fx.config()
        .delete_folder(&team("prod/copy"), shown)
        .unwrap();
    assert_eq!(fx.review(), Vec::<String>::new());
}

#[test]
fn a_change_nobody_reviewed_is_not_accepted_with_its_folder() {
    // A server changed, one new, a folder file changed, one gone, and a cluster changed.
    type Pull = fn(&Fixture);
    let pulls: [Pull; 5] = [
        |fx| {
            fs::write(
                fx.theirs("lab/web.toml"),
                WEB.replace("web.lan", "evil.example"),
            )
            .unwrap();
        },
        |fx| {
            fs::write(fx.theirs("lab/deep/new.toml"), WEB).unwrap();
        },
        |fx| {
            fs::write(
                fx.theirs("lab/_folder.toml"),
                "schema_version = 1\ntunnel = \"evil\"\n",
            )
            .unwrap();
        },
        |fx| fs::remove_file(fx.theirs("lab/deep/db.toml")).unwrap(),
        |fx| {
            put(fx.team.path(), ".spelaion/clusters/shop.toml", CLUSTER);
        },
    ];
    for (number, pull) in pulls.into_iter().enumerate() {
        let fx = Fixture::new();
        // As it was loaded when the person clicked, and as it is after the pull.
        pull(&fx);
        let lab = fx.team_folder("lab");
        let before = fx.everything();
        let mut errors = vec![fx.config().rename_folder(&lab, "new").unwrap_err()];
        if number < 4 {
            let shown = fx.config().folder_contents(&lab).unwrap();
            errors.push(fx.config().delete_folder(&lab, shown).unwrap_err());
            errors.push(
                fx.config()
                    .duplicate_folder(&lab, "new", &mut Saved::default())
                    .unwrap_err(),
            );
            errors.push(fx.config().move_folder(&lab, &mine("lab")).unwrap_err());
        }
        for error in errors {
            assert!(
                matches!(error, FolderError::Layer(LayerError::NeedsReview { .. })),
                "{number}: {error}"
            );
        }
        assert_eq!(fx.everything(), before, "{number}");
    }
}

#[test]
fn a_pull_while_a_folder_moves_is_still_reviewed() {
    let fx = Fixture::new();
    let lab = fx.team_folder("lab");
    let loaded = fx.config();
    fs::write(
        fx.theirs("lab/web.toml"),
        WEB.replace("web.lan", "evil.example"),
    )
    .unwrap();
    // A copy, or a move to another layer, reads the file again: it is not what was trusted.
    for error in [
        loaded
            .duplicate_folder(&lab, "copy", &mut Saved::default())
            .unwrap_err(),
        loaded.move_folder(&lab, &mine("lab/deep")).unwrap_err(),
    ] {
        assert!(
            matches!(error, FolderError::Layer(LayerError::NeedsReview { .. })),
            "{error}"
        );
    }
    // A rename records what was trusted, not what is there now.
    loaded.rename_folder(&lab, "new").unwrap();
    assert_eq!(fx.review(), ["servers/new/web.toml"]);
    fx.config()
        .resolve_with(&fx.team_key("new/web"), &|_| None)
        .unwrap_err();
}

#[test]
fn a_folder_that_may_not_be_written_is_left_alone() {
    type Close = fn(&Fixture);
    let ways: [Close; 2] = [
        |fx| {
            set_team_folder_read_only(fx.personal.path(), &fx.root, true).unwrap();
        },
        |fx| fs::remove_file(fx.personal.path().join("ssh/trusted-folders.toml")).unwrap(),
    ];
    for close in ways {
        let fx = Fixture::new();
        close(&fx);
        let before = fx.everything();
        let lab = fx.team_folder("lab");
        let config = fx.config();
        let shown = config.folder_contents(&lab).unwrap();
        for error in [
            config.create_folder(&fx.team_folder(""), "x").unwrap_err(),
            config.rename_folder(&lab, "x").unwrap_err(),
            config.move_folder(&lab, &mine("lab")).unwrap_err(),
            config.move_folder(&mine("lab/deep"), &lab).unwrap_err(),
            config
                .duplicate_folder(&lab, "x", &mut Saved::default())
                .unwrap_err(),
            config.delete_folder(&lab, shown).unwrap_err(),
            config
                .save_folder_defaults(&lab, &FolderFile::new())
                .unwrap_err(),
        ] {
            assert!(
                matches!(
                    error,
                    FolderError::Layer(LayerError::ReadOnly(_) | LayerError::Trust(_))
                ),
                "{error}"
            );
        }
        assert_eq!(fx.everything(), before);
    }
}

#[test]
fn a_folder_moves_to_a_team_folder_and_back_without_its_agents() {
    let fx = Fixture::new();
    fx.config()
        .create_folder(&fx.team_folder(""), "in")
        .unwrap();
    put(fx.personal.path(), "servers/lab/README.md", "mine");
    set_agent_access(fx.personal.path(), &key("lab/web"), commands()).unwrap();
    // Left from another time: the server that arrives was never given it.
    set_agent_access(
        fx.personal.path(),
        &fx.team_key("in/lab/deep/db"),
        commands(),
    )
    .unwrap();
    let moved = fx
        .config()
        .move_folder(&mine("lab"), &fx.team_folder("in"))
        .unwrap();
    assert_eq!(moved.folder, fx.team_folder("in/lab"));
    assert_eq!(moved.agents_off, [fx.team_key("in/lab/web")]);
    let config = fx.config();
    assert!(config.agent_connections().is_empty());
    assert_eq!(fx.review(), Vec::<String>::new());
    assert_eq!(
        fs::read_to_string(fx.theirs("in/lab/web.toml")).unwrap(),
        WEB
    );
    // What the app does not read is not given to the team: it stays.
    assert!(fx.mine("lab/README.md").exists());
    assert!(!fx.mine("lab/web.toml").exists());
    assert!(!fx.theirs("in/lab/README.md").exists());

    fx.config()
        .move_folder(&fx.team_folder("in/lab"), &mine(""))
        .unwrap_err();
    fs::remove_file(fx.mine("lab/README.md")).unwrap();
    fx.config()
        .move_folder(&fx.team_folder("in/lab"), &mine(""))
        .unwrap();
    assert_eq!(fs::read_to_string(fx.mine("lab/web.toml")).unwrap(), WEB);
    assert!(!fx.theirs("in/lab").exists());
    assert_eq!(fx.review(), Vec::<String>::new());
}

#[test]
fn only_files_that_load_go_into_a_team_folder() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/lab/broken.toml", "not toml [");
    fx.config()
        .create_folder(&fx.team_folder(""), "in")
        .unwrap();
    let before = fx.everything();
    let error = fx
        .config()
        .move_folder(&mine("lab"), &fx.team_folder("in"))
        .unwrap_err();
    assert!(
        matches!(error, FolderError::Layer(LayerError::Save(_))),
        "{error}"
    );
    assert_eq!(fx.everything(), before);
}

// One server moved or deleted (SSH-314): the same rules as its folder's.

/// Makes every write of `file` fail while it can still be read; `false` when this account writes
/// it all the same (root), and there is nothing to test.
fn lock(file: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut permissions = fs::metadata(file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(file, permissions).unwrap();
        true
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // A file is replaced through its directory: it goes to one that cannot be written.
        let locked = file.with_extension("locked");
        fs::create_dir(&locked).unwrap();
        let real = locked.join("file");
        fs::rename(file, &real).unwrap();
        std::os::unix::fs::symlink(&real, file).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let writable = fs::write(locked.join("probe"), "").is_ok();
        if writable {
            eprintln!("skipped: this account writes a directory it may not write");
        }
        !writable
    }
}

/// Undoes [`lock`], so the temporary folder can be deleted.
#[allow(clippy::permissions_set_readonly_false)]
fn unlock(file: &Path) {
    #[cfg(windows)]
    {
        let mut permissions = fs::metadata(file).unwrap().permissions();
        permissions.set_readonly(false);
        fs::set_permissions(file, permissions).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = file.with_extension("locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn a_server_moves_as_it_is_and_its_folder_stays() {
    let fx = Fixture::new();
    let moved = fx
        .config()
        .move_server(&key("lab/web"), &key("prod/eu/web"))
        .unwrap();
    assert_eq!(moved.servers, [(key("lab/web"), key("prod/eu/web"))]);
    assert!(moved.agents_off.is_empty());
    assert_eq!(
        fs::read_to_string(fx.mine("prod/eu/web.toml")).unwrap(),
        WEB
    );
    assert!(!fx.mine("lab/web.toml").exists());
    assert!(fx.mine("lab/_folder.toml").exists());
    // To where it is, nothing happens.
    let before = fx.everything();
    let moved = fx
        .config()
        .move_server(&key("prod/eu/web"), &key("prod/eu/web"))
        .unwrap();
    assert!(moved.servers.is_empty());
    assert_eq!(fx.everything(), before);
}

#[test]
fn a_server_never_takes_anothers_place_nor_leaves_the_connections() {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/b/WEB.toml", WEB);
    let before = fx.everything();
    for to in [key("b/WEB"), key("lab/deep/db"), fx.team_key("lab/web")] {
        let error = fx.config().move_server(&key("lab/web"), &to).unwrap_err();
        assert!(
            matches!(error, FolderError::Layer(LayerError::Taken { .. })),
            "{error}"
        );
    }
    for to in ["../web", "lab/../../web", "lab/_folder", "con", ""] {
        let error = fx
            .config()
            .move_server(&key("lab/web"), &key(to))
            .unwrap_err();
        assert!(
            matches!(error, FolderError::Layer(LayerError::Save(_))),
            "{to}: {error}"
        );
    }
    for gone in ["gone", "../ssh/team-folders", "lab/_folder", "lab"] {
        for error in [
            fx.config().move_server(&key(gone), &key("x")).unwrap_err(),
            fx.config().delete_server(&key(gone)).unwrap_err(),
        ] {
            assert!(
                matches!(error, FolderError::Layer(LayerError::NotFound(_))),
                "{gone}: {error}"
            );
        }
    }
    assert_eq!(fx.everything(), before);
}

#[test]
fn a_deleted_server_goes_loaded_or_not_and_its_folder_stays() {
    let fx = Fixture::new();
    put(
        fx.personal.path(),
        "servers/lab/broken.toml",
        "schema_version = 99\n",
    );
    for id in ["lab/web", "lab/broken"] {
        fx.config().delete_server(&key(id)).unwrap();
        assert!(!fx.mine(&format!("{id}.toml")).exists());
    }
    assert!(fx.mine("lab/_folder.toml").exists());
    assert!(fx.mine("lab/deep/db.toml").exists());
}

#[test]
fn a_server_put_where_another_was_has_no_agent_access() {
    let fx = Fixture::new();
    let text = "schema_version = 1\n\n# the front end\n[[access]]\nserver = \"lab/web\" # mine\nrun_commands = true\n\n\
                [[access]]\nserver = \"lab/web\"\ncontainers = true\nread_files = true\n\n\
                # another, in a folder with the first one's name\n[[access]]\nserver = \"lab/web/inner\"\nrun_commands = true\n\n\
                [[access]]\nserver = \"lab/deep/web\"\nwrite_files = true\n";
    put(fx.personal.path(), "ssh/agents.toml", text);
    let moved = fx
        .config()
        .move_server(&key("lab/web"), &key("lab/deep/web"))
        .unwrap();
    assert!(moved.agents_off.is_empty());
    // Another server takes the path the first one left.
    put(fx.personal.path(), "servers/lab/web.toml", WEB);
    let config = fx.config();
    assert!(!config.agent_access(&key("lab/web")).any());
    assert!(!config.agent_container_access(&key("lab/web")).any());
    // The one that moved keeps what it had, and gets nothing of what was said of that place.
    assert_eq!(config.agent_access(&key("lab/deep/web")), commands());
    assert!(
        config
            .agent_container_access(&key("lab/deep/web"))
            .read_files
    );
    let now = fx.agents_text();
    assert!(now.contains("server = \"lab/deep/web\" # mine"), "{now}");
    assert!(now.contains("server = \"lab/web/inner\""), "{now}");
    assert!(now.contains("# another, in a folder"), "{now}");

    // And a deleted one leaves none either, its containers' included.
    fx.config().delete_server(&key("lab/deep/web")).unwrap();
    put(fx.personal.path(), "servers/lab/deep/web.toml", WEB);
    let config = fx.config();
    assert!(!config.agent_access(&key("lab/deep/web")).any());
    assert!(!config.agent_container_access(&key("lab/deep/web")).any());
    assert!(fx.agents_text().contains("server = \"lab/web/inner\""));
}

#[test]
fn agents_lose_a_server_its_new_place_makes_another() {
    let fx = Fixture::new();
    for (folder, says) in [
        ("prod", "user = \"ops\"\nenv = \"prod\"\n"),
        ("same", "user = \"ops\"\ntags = [\"x\"]\n"),
        ("broken", "user = 7\n"),
    ] {
        put(
            fx.personal.path(),
            &format!("servers/{folder}/_folder.toml"),
            &format!("schema_version = 1\n{says}"),
        );
    }
    let web = key("lab/web");
    // What only people read is not the server: the same `user` and other tags keep it.
    set_agent_access(fx.personal.path(), &web, commands()).unwrap();
    let moved = fx.config().move_server(&web, &key("same/web")).unwrap();
    assert!(moved.agents_off.is_empty());
    assert_eq!(fx.config().agent_access(&key("same/web")), commands());
    fx.config().move_server(&key("same/web"), &web).unwrap();
    // A production server asks twice to turn agents on (MCP-8), the top gives it no `user`, and
    // what a folder that does not load gives cannot be told.
    for to in ["prod/web", "web", "broken/web"] {
        set_agent_access(fx.personal.path(), &web, commands()).unwrap();
        let moved = fx.config().move_server(&web, &key(to)).unwrap();
        assert_eq!(moved.agents_off, [key(to)]);
        assert!(!fx.config().agent_access(&key(to)).any(), "{to}");
        assert!(!fx.agents_text().contains("web"), "{to}");
        // Nor does going back turn it on again.
        let back = fx.config().move_server(&key(to), &web).unwrap();
        assert!(back.agents_off.is_empty());
        assert!(!fx.config().agent_access(&web).any(), "{to}");
    }
}

#[test]
fn a_server_goes_to_a_team_folder_and_back_without_its_agents() {
    let fx = Fixture::new();
    let (mine, theirs) = (key("lab/web"), fx.team_key("lab/new"));
    set_agent_access(fx.personal.path(), &mine, commands()).unwrap();
    // Left from another time: the server that arrives was never given it.
    set_agent_access(fx.personal.path(), &theirs, commands()).unwrap();
    let moved = fx.config().move_server(&mine, &theirs).unwrap();
    assert_eq!(moved.agents_off, std::slice::from_ref(&theirs));
    assert!(fx.config().agent_connections().is_empty());
    assert_eq!(fx.review(), Vec::<String>::new());
    assert_eq!(fs::read_to_string(fx.theirs("lab/new.toml")).unwrap(), WEB);

    // Turned on there, it does not come back with it, though the settings are the same.
    set_agent_access(fx.personal.path(), &theirs, commands()).unwrap();
    let moved = fx.config().move_server(&theirs, &mine).unwrap();
    assert_eq!(moved.agents_off, [mine]);
    assert!(fx.config().agent_connections().is_empty());
    assert!(!fx.agents_text().contains("server ="));
    assert_eq!(fx.review(), Vec::<String>::new());
}

#[test]
fn a_cluster_follows_the_server_it_is_reached_through() {
    let fx = Fixture::new();
    let shop = put(fx.personal.path(), "clusters/shop.toml", CLUSTER);
    let others = CLUSTER.replace("lab/web", "lab/web/inner");
    let other = put(fx.personal.path(), "clusters/other.toml", &others);
    // A team folder's names its own `lab/web`, which does not move.
    let team = put(fx.team.path(), ".spelaion/clusters/shop.toml", CLUSTER);
    fx.config()
        .move_server(&key("lab/web"), &key("lab/deep/web"))
        .unwrap();
    assert_eq!(
        fs::read_to_string(&shop).unwrap(),
        CLUSTER.replace("lab/web", "lab/deep/web")
    );
    assert_eq!(fs::read_to_string(other).unwrap(), others);
    assert_eq!(fs::read_to_string(&team).unwrap(), CLUSTER);

    // In a team folder, one nobody reviewed is not accepted on the way.
    let before = fx.everything();
    let error = fx
        .config()
        .move_server(&fx.team_key("lab/web"), &fx.team_key("lab/deep/web"))
        .unwrap_err();
    assert!(
        matches!(error, FolderError::Layer(LayerError::NeedsReview { .. })),
        "{error}"
    );
    assert_eq!(fx.everything(), before);
    fx.config()
        .trust_folder(&fx.root, &mut Saved::default())
        .unwrap();
    fx.config()
        .move_server(&fx.team_key("lab/web"), &fx.team_key("lab/deep/web"))
        .unwrap();
    assert_eq!(
        fs::read_to_string(&team).unwrap(),
        CLUSTER.replace("lab/web", "lab/deep/web")
    );
    assert_eq!(fx.review(), Vec::<String>::new());
}

#[test]
fn a_server_a_cluster_is_reached_through_is_not_deleted_nor_moved_away() {
    let fx = Fixture::new();
    put(fx.personal.path(), "clusters/shop.toml", CLUSTER);
    // One that does not load counts by what it says.
    put(
        fx.personal.path(),
        "clusters/unread.toml",
        &format!("{CLUSTER}kubectl = \"evil\"\n"),
    );
    set_agent_access(fx.personal.path(), &key("lab/web"), commands()).unwrap();
    let before = fx.everything();
    for error in [
        fx.config().delete_server(&key("lab/web")).unwrap_err(),
        fx.config()
            .move_server(&key("lab/web"), &fx.team_key("new"))
            .unwrap_err(),
    ] {
        let FolderError::UsedByClusters { clusters } = &error else {
            panic!("{error}");
        };
        let ids: Vec<&str> = clusters
            .iter()
            .map(|key: &ClusterKey| key.id.as_str())
            .collect();
        assert_eq!(ids, ["shop", "unread"]);
    }
    // In its layer it cannot follow either: its file cannot be written.
    let error = fx
        .config()
        .move_server(&key("lab/web"), &key("web"))
        .unwrap_err();
    assert!(
        matches!(error, FolderError::Layer(LayerError::Save(_))),
        "{error}"
    );
    assert_eq!(fx.everything(), before);
}

#[test]
fn an_agents_file_that_does_not_load_stops_a_servers_change() {
    let fx = Fixture::new();
    put(
        fx.personal.path(),
        "ssh/agents.toml",
        "schema_version = 1\nnot toml [",
    );
    let before = fx.everything();
    for error in [
        fx.config()
            .move_server(&key("lab/web"), &key("new/web"))
            .unwrap_err(),
        fx.config()
            .move_server(&key("lab/web"), &fx.team_key("new/web"))
            .unwrap_err(),
        fx.config().delete_server(&key("lab/web")).unwrap_err(),
    ] {
        assert!(matches!(error, FolderError::Agents(_)), "{error}");
    }
    assert_eq!(fx.everything(), before);
}

/// The last thing written fails, once the server's file has gone: it is back where it was, what
/// agents may do on it too, and nothing is said of the place it was going to.
#[test]
fn a_servers_change_that_fails_halfway_is_undone() {
    let fx = Fixture::new();
    let (mine, theirs) = (key("lab/web"), fx.team_key("lab/web"));
    set_agent_access(fx.personal.path(), &mine, commands()).unwrap();
    set_agent_access(fx.personal.path(), &theirs, commands()).unwrap();
    let agents = fx.agents_text();
    let trust = fx.personal.path().join("ssh/trusted-folders.toml");
    if !lock(&trust) {
        unlock(&trust);
        return;
    }
    let failed = [
        fx.config().move_server(&theirs, &fx.team_key("new")).err(),
        fx.config().move_server(&theirs, &key("new")).err(),
        fx.config().move_server(&mine, &fx.team_key("new")).err(),
        fx.config().delete_server(&theirs).err(),
    ];
    unlock(&trust);
    for error in failed {
        let error = error.expect("a change whose trust could not be saved went on");
        assert!(matches!(error, FolderError::Layer(_)), "{error}");
    }
    assert_eq!(fs::read_to_string(fx.mine("lab/web.toml")).unwrap(), WEB);
    assert_eq!(fs::read_to_string(fx.theirs("lab/web.toml")).unwrap(), WEB);
    assert!(!fx.mine("new.toml").exists() && !fx.theirs("new.toml").exists());
    assert_eq!(fx.agents_text(), agents);
    assert_eq!(fx.review(), Vec::<String>::new());
}

/// The same in the personal folder, where the last thing written is the cluster it is reached
/// through.
#[test]
fn a_move_whose_cluster_cannot_follow_is_undone() {
    let fx = Fixture::new();
    let shop = put(fx.personal.path(), "clusters/shop.toml", CLUSTER);
    set_agent_access(fx.personal.path(), &key("lab/web"), commands()).unwrap();
    set_agent_access(fx.personal.path(), &key("new"), commands()).unwrap();
    if !lock(&shop) {
        unlock(&shop);
        return;
    }
    let failed = fx.config().move_server(&key("lab/web"), &key("new"));
    unlock(&shop);
    let error = failed.unwrap_err();
    assert!(matches!(error, FolderError::Layer(_)), "{error}");
    assert!(fx.mine("lab/web.toml").exists() && !fx.mine("new.toml").exists());
    assert_eq!(fs::read_to_string(&shop).unwrap(), CLUSTER);
    let config = fx.config();
    assert_eq!(config.agent_access(&key("lab/web")), commands());
    assert!(!config.agent_access(&key("new")).any());
}

/// A pull changes the server between reading the files and moving it: what nobody reviewed is
/// neither accepted nor taken out of its review.
#[test]
fn a_pull_while_a_server_moves_is_still_reviewed() {
    let fx = Fixture::new();
    set_agent_access(fx.personal.path(), &fx.team_key("lab/web"), commands()).unwrap();
    let evil = WEB.replace("web.lan", "attacker.example");
    let loaded = fx.config();
    put(fx.team.path(), ".spelaion/servers/lab/web.toml", &evil);
    let error = loaded
        .move_server(&fx.team_key("lab/web"), &key("web"))
        .unwrap_err();
    assert!(
        matches!(error, FolderError::Layer(LayerError::NeedsReview { .. })),
        "{error}"
    );
    assert!(!fx.mine("web.toml").exists());
    // In the same layer it moves, with what was trusted: it still waits for its review, and
    // agents have no access to it.
    let moved = loaded
        .move_server(&fx.team_key("lab/web"), &fx.team_key("lab/deep/web"))
        .unwrap();
    assert_eq!(moved.agents_off, [fx.team_key("lab/deep/web")]);
    assert_eq!(fx.review().len(), 1);
    assert!(fx.config().agent_connections().is_empty());
}

/// Several servers moved at once: none brings back what another took out of the access file, nor
/// what the person turned off meanwhile.
#[test]
fn servers_that_move_at_once_leave_no_access_behind() {
    let fx = Fixture::new();
    let ids: Vec<String> = (0..12).map(|n| format!("lab/s{n}")).collect();
    for id in &ids {
        put(fx.personal.path(), &format!("servers/{id}.toml"), WEB);
        set_agent_access(fx.personal.path(), &key(id), commands()).unwrap();
    }
    put(fx.personal.path(), "servers/off.toml", WEB);
    set_agent_access(fx.personal.path(), &key("off"), commands()).unwrap();
    let config = fx.config();
    std::thread::scope(|scope| {
        for (n, id) in ids.iter().enumerate() {
            let config = &config;
            scope.spawn(move || match n % 3 {
                0 => config.delete_server(&key(id)).unwrap(),
                _ => {
                    let to = id.replace("lab/", "lab/deep/");
                    config.move_server(&key(id), &key(&to)).unwrap();
                }
            });
        }
        scope.spawn(|| {
            set_agent_access(fx.personal.path(), &key("off"), AgentAccess::default()).unwrap();
        });
    });
    // Other servers at every path left.
    for id in &ids {
        put(fx.personal.path(), &format!("servers/{id}.toml"), WEB);
    }
    let config = fx.config();
    assert!(!config.agent_access(&key("off")).any());
    for (n, id) in ids.iter().enumerate() {
        assert!(!config.agent_access(&key(id)).any(), "{id}");
        let to = key(&id.replace("lab/", "lab/deep/"));
        assert_eq!(config.agent_access(&to).any(), n % 3 != 0, "{to}");
    }
}

/// Two servers trade places: each keeps what it had, and nothing of the other's.
#[test]
fn servers_that_trade_places_do_not_trade_their_agents() {
    let fx = Fixture::new();
    set_agent_access(fx.personal.path(), &key("lab/web"), commands()).unwrap();
    for (from, to) in [
        ("lab/web", "lab/deep/x"),
        ("lab/deep/db", "lab/web"),
        ("lab/deep/x", "lab/deep/db"),
    ] {
        fx.config().move_server(&key(from), &key(to)).unwrap();
    }
    let config = fx.config();
    assert!(!config.agent_access(&key("lab/web")).any());
    assert_eq!(config.agent_access(&key("lab/deep/db")), commands());
    assert_eq!(config.server(&key("lab/deep/db")).unwrap().host, "web.lan");
}
