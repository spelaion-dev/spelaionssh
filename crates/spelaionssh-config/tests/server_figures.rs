//! Whose status line shows a server's CPU, memory and disk (ADR-041, TERM-13): the person's own
//! `ssh/server-figures.toml`, off by default, the nearest entry deciding, and nothing of a team
//! folder.

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, FiguresTarget, FiguresWriteError, FolderRoot,
    SERVER_FIGURES_FILE, TreeFolder, check_team_folder, set_server_figures,
};

const SERVER: &str = "schema_version = 1\nhost = \"10.0.0.1\"\nuser = \"ops\"\n";

struct Person {
    dir: tempfile::TempDir,
    team: tempfile::TempDir,
}

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

impl Person {
    fn new() -> Self {
        let person = Self {
            dir: tempfile::tempdir().unwrap(),
            team: tempfile::tempdir().unwrap(),
        };
        for id in ["web", "shop/web", "shop/eu/db"] {
            write(person.dir.path(), &format!("servers/{id}.toml"), SERVER);
            let team = format!(".spelaion/servers/{id}.toml");
            write(person.team.path(), &team, SERVER);
        }
        person
    }

    /// The team folder's root as the app names it.
    fn root(&self) -> FolderRoot {
        spelaionssh_config::team_folder_root(self.team.path()).unwrap()
    }

    fn config(&self) -> Config {
        Config::load(self.dir.path(), &[self.root()])
    }

    fn says(&self, text: &str) -> Config {
        write(self.dir.path(), SERVER_FIGURES_FILE, text);
        self.config()
    }

    fn file(&self) -> String {
        fs::read_to_string(self.dir.path().join(SERVER_FIGURES_FILE)).unwrap()
    }

    fn set(&self, target: &FiguresTarget, on: bool) {
        set_server_figures(self.dir.path(), target, on).unwrap();
    }
}

fn own(id: &str) -> FiguresTarget {
    FiguresTarget::Server(ConnectionKey::personal(ConnectionId::new(id)))
}

fn folder(path: &str) -> FiguresTarget {
    FiguresTarget::Folder(TreeFolder {
        layer: None,
        path: path.into(),
    })
}

fn shown(config: &Config, ids: [&str; 3]) -> [bool; 3] {
    ids.map(|id| config.shows_server_figures(&own(id)))
}

const ALL: [&str; 3] = ["web", "shop/web", "shop/eu/db"];

#[test]
fn off_with_no_file() {
    let person = Person::new();
    assert_eq!(shown(&person.config(), ALL), [false; 3]);
    assert!(person.config().server_figures_problem().is_none());
}

#[test]
fn the_nearest_entry_decides() {
    let person = Person::new();
    let config = person.says(
        "schema_version = 1\n\
         [[show]]\ntree_folder = \"\"\non = true\n\
         [[show]]\ntree_folder = \"shop\"\non = false\n\
         [[show]]\nserver = \"shop/eu/db\"\non = true\n",
    );
    assert_eq!(shown(&config, ALL), [true, false, true]);
    assert!(config.shows_server_figures(&folder("")));
    assert!(!config.shows_server_figures(&folder("shop")));
    assert!(!config.shows_server_figures(&folder("shop/eu")));
    // Another folder whose name starts the same is another folder.
    assert!(config.shows_server_figures(&own("shopping/web")));
}

#[test]
fn a_team_folders_servers_are_named_with_it_and_the_persons_without() {
    let person = Person::new();
    let root = person.root();
    let written = root.as_path().display().to_string();
    let config = person.says(&format!(
        "schema_version = 1\n[[show]]\nfolder = '{written}'\ntree_folder = \"shop\"\non = true\n"
    ));
    let team = |id: &str| {
        let key = ConnectionKey::in_folder(root.clone(), ConnectionId::new(id));
        config.shows_server_figures(&FiguresTarget::Server(key))
    };
    assert_eq!(ALL.map(team), [false, true, true]);
    assert_eq!(shown(&config, ALL), [false; 3]);
}

/// A quick connection is no server of the tree: the whole personal layer turned on leaves it
/// out.
#[test]
fn a_quick_connection_shows_none() {
    let person = Person::new();
    let config = person.says("schema_version = 1\n[[show]]\ntree_folder = \"\"\non = true\n");
    let quick = spelaionssh_config::QuickTarget::parse("ana@web-1").unwrap();
    assert!(!config.shows_server_figures(&FiguresTarget::Server(quick.key())));
}

#[test]
fn a_file_that_does_not_load_turns_nothing_on_and_is_not_written_over() {
    let on = "[[show]]\ntree_folder = \"\"\non = true\n";
    for broken in [
        format!("schema_version = 2\n{on}"),
        on.to_owned(),
        format!("schema_version = 1\nevery = 1\n{on}"),
        format!("schema_version = 1\n{on}[[show]]\non = true\n"),
        format!(
            "schema_version = 1\n{on}[[show]]\nserver = \"web\"\ntree_folder = \"a\"\non = true\n"
        ),
        format!("schema_version = 1\n{on}[[show]]\nserver = \"web\"\n"),
        format!("schema_version = 1\n{on}{on}"),
        "schema_version = 1\n[[show".to_owned(),
    ] {
        let person = Person::new();
        let config = person.says(&broken);
        assert_eq!(shown(&config, ALL), [false; 3], "{broken}");
        let problem = config.server_figures_problem().expect(&broken).clone();
        assert!(config.problems().contains(&problem), "{broken}");
        let refused = set_server_figures(person.dir.path(), &own("web"), true);
        assert!(matches!(refused, Err(FiguresWriteError::Broken(_))));
        assert_eq!(person.file(), broken);
    }
}

#[test]
fn turned_on_and_off_from_the_tree() {
    let person = Person::new();
    person.set(&folder("shop"), true);
    assert_eq!(shown(&person.config(), ALL), [false, true, true]);
    person.set(&own("shop/eu/db"), false);
    assert_eq!(shown(&person.config(), ALL), [false, true, false]);
    // Back to what its folder says: nothing of its own is left written.
    person.set(&own("shop/eu/db"), true);
    assert_eq!(shown(&person.config(), ALL), [false, true, true]);
    assert_eq!(person.file().matches("[[show]]").count(), 1);
    person.set(&folder("shop"), false);
    assert_eq!(shown(&person.config(), ALL), [false; 3]);
    assert_eq!(person.file().matches("[[show]]").count(), 0);
}

#[test]
fn a_team_folders_entry_is_written_with_its_root() {
    let person = Person::new();
    let server = FiguresTarget::Server(ConnectionKey::in_folder(
        person.root(),
        ConnectionId::new("web"),
    ));
    let whole = FiguresTarget::Folder(TreeFolder {
        layer: Some(person.root()),
        path: String::new(),
    });
    person.set(&whole, true);
    person.set(&server, false);
    let config = person.config();
    assert!(config.shows_server_figures(&whole));
    assert!(!config.shows_server_figures(&server));
    assert!(!config.shows_server_figures(&folder("")));
}

#[test]
fn what_else_the_person_wrote_is_kept() {
    let person = Person::new();
    person.says(
        "# mine\nschema_version = 1\n\n# the shop\n[[show]]\ntree_folder = \"shop\" # all\non = true\n",
    );
    person.set(&own("web"), true);
    let file = person.file();
    assert!(file.starts_with("# mine\n"), "{file}");
    assert!(
        file.contains("# the shop\n[[show]]\ntree_folder = \"shop\" # all\n"),
        "{file}"
    );
    assert_eq!(shown(&person.config(), ALL), [true, true, true]);
}

#[test]
fn a_list_written_in_one_line_is_read_and_changed_too() {
    let person = Person::new();
    person.says("schema_version = 1\nshow = [{ server = \"web\", on = true }]\n");
    person.set(&folder("shop"), true);
    assert_eq!(shown(&person.config(), ALL), [true, true, true]);
    person.set(&own("web"), false);
    assert_eq!(shown(&person.config(), ALL), [false, true, true]);
}

/// A team cannot turn it on for everybody: neither a server's file nor a `_folder.toml` has a
/// field for it, and the file itself means nothing in a repository.
#[test]
fn a_team_folder_cannot_turn_it_on() {
    for (file, text) in [
        (
            "servers/web.toml",
            format!("{SERVER}server_figures = true\n"),
        ),
        (
            "servers/web.toml",
            format!("{SERVER}[session]\nserver_figures = true\n"),
        ),
        (
            "servers/shop/_folder.toml",
            "schema_version = 1\nserver_figures = true\n".to_owned(),
        ),
    ] {
        let person = Person::new();
        write(person.team.path(), &format!(".spelaion/{file}"), &text);
        let report = check_team_folder(person.team.path()).unwrap();
        let said = format!("{report:?}");
        assert!(said.contains("unknown field `server_figures`"), "{said}");
    }
    let person = Person::new();
    let on = "schema_version = 1\n[[show]]\ntree_folder = \"\"\non = true\n";
    for place in [
        ".spelaion/ssh/server-figures.toml",
        ".spelaion/server-figures.toml",
    ] {
        write(person.team.path(), place, on);
    }
    let key = ConnectionKey::in_folder(person.root(), ConnectionId::new("web"));
    let config = person.config();
    assert!(!config.shows_server_figures(&FiguresTarget::Server(key)));
    assert_eq!(shown(&config, ALL), [false; 3]);
}
