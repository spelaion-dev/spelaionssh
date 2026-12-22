//! What the person's `ssh/server-figures.toml` says of a server or a folder follows it when it is
//! moved or renamed, to another layer too, and goes with it when it is deleted (ADR-041); and a
//! new server never starts with what an earlier one left at its path (ADR-040).

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::Path;

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, FiguresTarget, FolderRoot, FolderTrust,
    SERVER_FIGURES_FILE, ServerFile, TreeFolder, open_team_folder, open_team_folders,
    set_server_figures,
};

use passwords::Saved;

const WEB: &str = "schema_version = 1\nhost = \"web.lan\"\n";

struct Fixture {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
    root: FolderRoot,
}

impl Fixture {
    /// `lab/web`, `lab/deep/db` and `other/app`, the person's own and in a trusted team folder.
    fn new() -> Self {
        let personal = tempfile::tempdir().unwrap();
        let team = tempfile::tempdir().unwrap();
        for id in ["lab/web", "lab/deep/db", "other/app"] {
            put(personal.path(), &format!("servers/{id}.toml"), WEB);
            put(team.path(), &format!(".spelaion/servers/{id}.toml"), WEB);
        }
        let root = open_team_folder(personal.path(), team.path()).unwrap();
        let fx = Self {
            personal,
            team,
            root,
        };
        let mut none = Saved::default();
        fx.config().trust_folder(&fx.root, &mut none).unwrap();
        fx
    }

    fn config(&self) -> Config {
        let open = open_team_folders(self.personal.path()).unwrap();
        Config::load(self.personal.path(), &open)
    }

    fn set(&self, target: &FiguresTarget, on: bool) {
        set_server_figures(self.personal.path(), target, on).unwrap();
    }

    fn shows(&self, target: &FiguresTarget) -> bool {
        self.config().shows_server_figures(target)
    }

    /// The file without its version, or nothing.
    fn file(&self) -> String {
        fs::read_to_string(self.personal.path().join(SERVER_FIGURES_FILE))
            .unwrap()
            .replace("schema_version = 1\n", "")
            .trim()
            .to_owned()
    }
}

fn put(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
}

fn mine(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn server(key: &ConnectionKey) -> FiguresTarget {
    FiguresTarget::Server(key.clone())
}

fn folder(folder: &TreeFolder) -> FiguresTarget {
    FiguresTarget::Folder(folder.clone())
}

#[test]
fn a_server_moved_takes_its_entry_along_and_keeps_every_comment() {
    let fx = Fixture::new();
    let text = "schema_version = 1\n# mine\n\n[[show]]\nserver = \"lab/web\" # the front end\non = true\n\n[[show]]\nserver = \"lab/deep/db\"\non = true\n";
    put(fx.personal.path(), SERVER_FIGURES_FILE, text);
    let config = fx.config();
    config
        .move_server(&mine("lab/web"), &mine("other/web"))
        .unwrap();
    assert_eq!(
        fs::read_to_string(fx.personal.path().join(SERVER_FIGURES_FILE)).unwrap(),
        text.replace("\"lab/web\"", "\"other/web\"")
    );
    assert!(fx.shows(&server(&mine("other/web"))));
    assert!(!fx.shows(&server(&mine("lab/web"))));
}

#[test]
fn a_server_moved_to_another_layer_takes_its_entry_along_and_back() {
    let fx = Fixture::new();
    fx.set(&server(&mine("lab/web")), true);
    let theirs = ConnectionKey::in_folder(fx.root.clone(), ConnectionId::new("web"));
    fx.config().move_server(&mine("lab/web"), &theirs).unwrap();
    assert!(fx.shows(&server(&theirs)));
    assert!(!fx.shows(&server(&mine("web"))));
    fx.config().move_server(&theirs, &mine("web")).unwrap();
    assert!(fx.shows(&server(&mine("web"))));
    assert!(!fx.shows(&server(&theirs)));
    assert_eq!(fx.file(), "[[show]]\nserver = \"web\"\non = true");
}

#[test]
fn a_server_moved_has_what_its_new_folders_say_when_it_has_no_entry() {
    let fx = Fixture::new();
    fx.set(&folder(&TreeFolder::personal("lab")), true);
    fx.config()
        .move_server(&mine("lab/web"), &mine("other/web"))
        .unwrap();
    assert!(!fx.shows(&server(&mine("other/web"))));
    fx.config()
        .move_server(&mine("other/app"), &mine("lab/app"))
        .unwrap();
    assert!(fx.shows(&server(&mine("lab/app"))));
}

#[test]
fn an_entry_left_where_a_server_goes_is_not_its_own() {
    let fx = Fixture::new();
    fx.set(&server(&mine("other/web")), true);
    fx.config()
        .move_server(&mine("lab/web"), &mine("other/web"))
        .unwrap();
    assert!(!fx.shows(&server(&mine("other/web"))));
    assert_eq!(fx.file(), "");
}

#[test]
fn a_folder_renamed_or_moved_takes_its_entry_and_those_in_it_along() {
    let fx = Fixture::new();
    fx.set(&folder(&TreeFolder::personal("lab")), true);
    fx.set(&folder(&TreeFolder::personal("lab/deep")), false);
    fx.set(&server(&mine("lab/deep/db")), true);
    // Beside it, a name that only starts the same.
    fx.set(&server(&mine("lab2/x")), true);
    let expect = |path: &str| {
        let path = path.to_owned();
        assert!(fx.shows(&folder(&TreeFolder::personal(path.clone()))));
        assert!(!fx.shows(&folder(&TreeFolder::personal(format!("{path}/deep")))));
        assert!(fx.shows(&server(&mine(&format!("{path}/deep/db")))));
        assert!(fx.shows(&server(&mine("lab2/x"))));
    };
    fx.config()
        .rename_folder(&TreeFolder::personal("lab"), "plant")
        .unwrap();
    expect("plant");
    fx.config()
        .move_folder(
            &TreeFolder::personal("plant"),
            &TreeFolder::personal("other"),
        )
        .unwrap();
    expect("other/plant");
    assert!(!fx.file().contains("\"lab\"") && !fx.file().contains("lab/"));
}

#[test]
fn a_folder_moved_to_another_layer_takes_its_entries_along() {
    let fx = Fixture::new();
    fx.set(&folder(&TreeFolder::personal("lab")), true);
    fx.set(&server(&mine("lab/deep/db")), false);
    let into = TreeFolder::in_folder(fx.root.clone(), "other");
    fx.config()
        .move_folder(&TreeFolder::personal("lab"), &into)
        .unwrap();
    let there = |id: &str| ConnectionKey::in_folder(fx.root.clone(), ConnectionId::new(id));
    assert!(fx.shows(&server(&there("other/lab/web"))));
    assert!(!fx.shows(&server(&there("other/lab/deep/db"))));
    assert!(!fx.shows(&folder(&TreeFolder::personal("lab"))));
    // The team folder's own `lab` was not touched: nothing was said of it.
    assert!(!fx.shows(&server(&there("lab/web"))));
}

#[test]
fn a_server_or_a_folder_deleted_takes_its_entries_with_it() {
    let fx = Fixture::new();
    fx.set(&server(&mine("other/app")), true);
    fx.set(&server(&mine("lab/deep/db")), true);
    fx.set(&folder(&TreeFolder::personal("lab")), true);
    let team = ConnectionKey::in_folder(fx.root.clone(), ConnectionId::new("other/app"));
    fx.set(&server(&team), true);
    fx.config().delete_server(&mine("other/app")).unwrap();
    assert!(!fx.shows(&server(&mine("other/app"))));
    // The same path in another layer is another server.
    assert!(fx.shows(&server(&team)));
    let lab = TreeFolder::personal("lab");
    let shown = fx.config().folder_contents(&lab).unwrap();
    fx.config().delete_folder(&lab, shown).unwrap();
    assert!(!fx.file().contains("lab"));
    fx.config().delete_server(&team).unwrap();
    assert_eq!(fx.file(), "");
}

#[test]
fn a_server_created_where_an_entry_was_left_starts_with_the_figures_off() {
    let fx = Fixture::new();
    let file = ServerFile::new("web.lan");
    let new = mine("lab/new");
    fx.set(&server(&new), true);
    fx.config()
        .create_server(&new, &file, &mut Saved::default())
        .unwrap();
    assert!(!fx.shows(&server(&new)));
    // What the folder it is created in says still applies: the person said it of all there is in it.
    fx.set(&folder(&TreeFolder::personal("lab")), true);
    let another = mine("lab/another");
    fx.set(&server(&another), false);
    fx.config()
        .create_server(&another, &file, &mut Saved::default())
        .unwrap();
    assert!(fx.shows(&server(&another)));
}

#[test]
fn a_team_server_accepted_for_the_first_time_starts_with_the_figures_off() {
    let fx = Fixture::new();
    let key = ConnectionKey::in_folder(fx.root.clone(), ConnectionId::new("pulled"));
    fx.set(&server(&key), true);
    put(fx.team.path(), ".spelaion/servers/pulled.toml", WEB);
    let FolderTrust::Trusted { review } = fx.config().folder_trust(&fx.root) else {
        panic!("the folder is not trusted");
    };
    fx.config()
        .accept_items(&fx.root, &review, &mut Saved::default())
        .unwrap();
    assert!(!fx.shows(&server(&key)));
}

#[test]
fn a_file_that_does_not_load_stops_no_change_and_is_left_as_it_is() {
    let fx = Fixture::new();
    let broken = "schema_version = 1\n[[show]]\nserver = \"lab/web\"\nonn = true\n";
    put(fx.personal.path(), SERVER_FIGURES_FILE, broken);
    fx.config()
        .move_server(&mine("lab/web"), &mine("other/web"))
        .unwrap();
    fx.config().delete_server(&mine("other/web")).unwrap();
    fx.config()
        .create_server(
            &mine("lab/web"),
            &ServerFile::new("web.lan"),
            &mut Saved::default(),
        )
        .unwrap();
    assert_eq!(
        fs::read_to_string(fx.personal.path().join(SERVER_FIGURES_FILE)).unwrap(),
        broken
    );
}
