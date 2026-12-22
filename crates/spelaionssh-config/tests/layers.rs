//! Several team folders, and saving where the person chooses (SSH-88, TEAM-1, TEAM-10,
//! ADR-014): a server saved, moved or deleted in a team folder from the app is the person's own
//! and needs no review; nothing else is accepted on the way. Read-only folders, folders out of
//! reach, two folders with the same ids. None of these folders is a git repository: trust is
//! pinned to content, so a plain folder (a share) works the same.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, FolderError, FolderRoot, FolderTrust, LayerError, Listing,
    ResolveError, ServerFile, open_team_folder, open_team_folder_entries, open_team_folders,
    set_team_folder_read_only,
};

use passwords::Saved;

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

const WEB: &str = "schema_version = 1\n# the front end\nname = \"Web\"\nhost = \"web.internal\"\nuser = \"ops\"\n";

/// A personal folder and two team folders, both open, the first trusted.
struct Fixture {
    personal: tempfile::TempDir,
    one: tempfile::TempDir,
    two: tempfile::TempDir,
    roots: [FolderRoot; 2],
}

impl Fixture {
    fn new() -> Self {
        let one = tempfile::tempdir().unwrap();
        let two = tempfile::tempdir().unwrap();
        write(one.path(), ".spelaion/servers/web.toml", WEB);
        write(
            two.path(),
            ".spelaion/servers/web.toml",
            &WEB.replace("web.internal", "web.other"),
        );
        let roots = [
            spelaionssh_config::team_folder_root(one.path()).unwrap(),
            spelaionssh_config::team_folder_root(two.path()).unwrap(),
        ];
        let fx = Self {
            personal: tempfile::tempdir().unwrap(),
            one,
            two,
            roots,
        };
        write(
            fx.personal.path(),
            "servers/mine.toml",
            "schema_version = 1\n# kept\nhost = \"mine.lan\"\n",
        );
        open_team_folder(fx.personal.path(), fx.one.path()).unwrap();
        open_team_folder(fx.personal.path(), fx.two.path()).unwrap();
        fx.config()
            .trust_folder(&fx.root(1), &mut Saved::default())
            .unwrap();
        fx
    }

    fn root(&self, n: u8) -> FolderRoot {
        self.roots[usize::from(n - 1)].clone()
    }

    fn config(&self) -> Config {
        Config::load(
            self.personal.path(),
            &open_team_folders(self.personal.path()).unwrap(),
        )
    }

    fn key(&self, n: u8, id: &str) -> ConnectionKey {
        ConnectionKey::in_folder(self.root(n), ConnectionId::new(id))
    }

    fn file(&self, n: u8, id: &str) -> PathBuf {
        let dir = if n == 1 { &self.one } else { &self.two };
        dir.path()
            .join(".spelaion/servers")
            .join(format!("{id}.toml"))
    }

    fn review(&self, n: u8) -> usize {
        match self.config().folder_trust(&self.root(n)) {
            FolderTrust::Trusted { review } => review.len(),
            other => panic!("{other:?}"),
        }
    }

    fn trust_text(&self) -> String {
        fs::read_to_string(self.personal.path().join("ssh/trusted-folders.toml")).unwrap()
    }
}

fn server(host: &str) -> ServerFile {
    let mut server = ServerFile::new(host.to_owned());
    server.user = Some("ops".into());
    server
}

#[test]
fn a_server_saved_in_a_team_folder_needs_no_review() {
    let fx = Fixture::new();
    let config = fx.config();
    let id = config.new_id_in(Some(&fx.root(1)), "DB");
    assert_eq!(id.as_str(), "DB");
    config
        .create_server(
            &fx.key(1, "DB"),
            &server("db.internal"),
            &mut Saved::default(),
        )
        .unwrap();
    assert!(fx.file(1, "DB").exists());
    assert_eq!(fx.review(1), 0);
    fx.config()
        .resolve_with(&fx.key(1, "DB"), &|_| None)
        .unwrap();

    // Edited from the app: the file keeps its comment, and still needs no review.
    let mut web = fx.config().server(&fx.key(1, "web")).unwrap().clone();
    web.host = "web2.internal".into();
    fx.config().save_server(&fx.key(1, "web"), &web).unwrap();
    let text = fs::read_to_string(fx.file(1, "web")).unwrap();
    assert!(text.contains("# the front end"), "{text}");
    assert!(text.contains("web2.internal"), "{text}");
    assert_eq!(fx.review(1), 0);
}

#[test]
fn saving_over_a_change_nobody_reviewed_is_refused() {
    let fx = Fixture::new();
    // A pull changes the host; the person opens the editor and saves the name only.
    write(
        fx.one.path(),
        ".spelaion/servers/web.toml",
        &WEB.replace("web.internal", "attacker.example"),
    );
    let config = fx.config();
    let mut web = config.server(&fx.key(1, "web")).unwrap().clone();
    web.name = Some("Web renamed".into());
    let trust = fx.trust_text();
    assert!(matches!(
        config.save_server(&fx.key(1, "web"), &web),
        Err(LayerError::NeedsReview { .. })
    ));
    // Nothing written: the pull's file as it was, the trust as it was, and still to review.
    assert!(
        fs::read_to_string(fx.file(1, "web"))
            .unwrap()
            .contains("name = \"Web\"")
    );
    assert_eq!(fx.trust_text(), trust);
    assert_eq!(fx.review(1), 1);
    // Nor can it be deleted, or moved out, to get rid of the review.
    assert!(matches!(
        config.delete_server(&fx.key(1, "web")),
        Err(FolderError::Layer(LayerError::NeedsReview { .. }))
    ));
    assert!(matches!(
        config.move_server(
            &fx.key(1, "web"),
            &ConnectionKey::personal(ConnectionId::new("web"))
        ),
        Err(FolderError::Layer(LayerError::NeedsReview { .. }))
    ));
    // And a new server the pull added, never reviewed, cannot be saved over either.
    write(
        fx.one.path(),
        ".spelaion/servers/new.toml",
        "schema_version = 1\nhost = \"x\"\n",
    );
    assert!(matches!(
        fx.config()
            .save_server(&fx.key(1, "new"), &server("harmless")),
        Err(LayerError::NeedsReview { .. })
    ));
    assert!(matches!(
        fx.config().create_server(
            &fx.key(1, "new"),
            &server("harmless"),
            &mut Saved::default()
        ),
        Err(LayerError::Taken { .. })
    ));
}

#[test]
fn nothing_is_saved_in_an_untrusted_read_only_or_closed_folder() {
    let fx = Fixture::new();
    // The second folder is open and not trusted.
    assert!(matches!(
        fx.config()
            .create_server(&fx.key(2, "db"), &server("db"), &mut Saved::default()),
        Err(LayerError::Trust(_))
    ));
    assert!(!fx.file(2, "db").exists());
    // Read-only, by the person's choice.
    set_team_folder_read_only(fx.personal.path(), &fx.root(1), true).unwrap();
    let entries = open_team_folder_entries(fx.personal.path()).unwrap();
    assert!(entries.iter().any(|e| e.root == fx.root(1) && e.read_only));
    assert!(matches!(
        fx.config()
            .create_server(&fx.key(1, "db"), &server("db"), &mut Saved::default()),
        Err(LayerError::ReadOnly(_))
    ));
    assert!(matches!(
        fx.config().delete_server(&fx.key(1, "web")),
        Err(FolderError::Layer(LayerError::ReadOnly(_)))
    ));
    assert!(matches!(
        fx.config().move_server(
            &ConnectionKey::personal(ConnectionId::new("mine")),
            &fx.key(1, "mine")
        ),
        Err(FolderError::Layer(LayerError::ReadOnly(_)))
    ));
    assert!(fx.file(1, "web").exists() && !fx.file(1, "db").exists());
    // A folder loaded but no longer open.
    set_team_folder_read_only(fx.personal.path(), &fx.root(1), false).unwrap();
    let loaded = fx.config();
    spelaionssh_config::close_team_folder(fx.personal.path(), &fx.root(1)).unwrap();
    assert!(matches!(
        loaded.create_server(&fx.key(1, "db"), &server("db"), &mut Saved::default()),
        Err(LayerError::NotOpen(_))
    ));
}

#[test]
fn a_connection_moved_from_personal_to_a_team_folder_is_one_new_file_there() {
    let fx = Fixture::new();
    let mine = ConnectionKey::personal(ConnectionId::new("mine"));
    fx.config()
        .move_server(&mine, &fx.key(1, "lab/mine"))
        .unwrap();
    let moved = fx.file(1, "lab/mine");
    assert_eq!(
        fs::read_to_string(&moved).unwrap(),
        "schema_version = 1\n# kept\nhost = \"mine.lan\"\n"
    );
    assert!(!fx.personal.path().join("servers/mine.toml").exists());
    assert_eq!(fx.review(1), 0);
    // Back out of the team folder: its file and its snapshot are gone.
    fx.config()
        .move_server(&fx.key(1, "lab/mine"), &mine)
        .unwrap();
    assert!(!moved.exists());
    assert!(!fx.trust_text().contains("lab/mine"));
    assert_eq!(fx.review(1), 0);
    // Never over another server.
    assert!(matches!(
        fx.config().move_server(&mine, &fx.key(1, "web")),
        Err(FolderError::Layer(LayerError::Taken { .. }))
    ));
}

#[test]
fn a_server_deleted_from_a_team_folder_takes_its_snapshot_along() {
    let fx = Fixture::new();
    fx.config().delete_server(&fx.key(1, "web")).unwrap();
    assert!(!fx.file(1, "web").exists());
    assert_eq!(fx.review(1), 0);
    // A server that comes back with the same id is new, and reviewed.
    write(fx.one.path(), ".spelaion/servers/web.toml", WEB);
    assert_eq!(fx.review(1), 1);
}

#[test]
fn two_folders_with_the_same_ids_are_told_apart() {
    let fx = Fixture::new();
    fx.config()
        .trust_folder(&fx.root(2), &mut Saved::default())
        .unwrap();
    let config = fx.config();
    let one = config.server(&fx.key(1, "web")).unwrap().host.clone();
    let two = config.server(&fx.key(2, "web")).unwrap().host.clone();
    assert_eq!((one.as_str(), two.as_str()), ("web.internal", "web.other"));
    // Saving one leaves the other as it was, and its trust as it was.
    let mut web = config.server(&fx.key(2, "web")).unwrap().clone();
    web.port = Some(2222);
    config.save_server(&fx.key(2, "web"), &web).unwrap();
    assert!(
        !fs::read_to_string(fx.file(1, "web"))
            .unwrap()
            .contains("2222")
    );
    assert_eq!((fx.review(1), fx.review(2)), (0, 0));
    // A new id is free per folder.
    assert_eq!(config.new_id_in(Some(&fx.root(1)), "web").as_str(), "web-2");
    assert_eq!(config.new_id_in(None, "web").as_str(), "web");
}

#[test]
fn a_folder_out_of_reach_is_listed_from_its_snapshot_and_used_for_nothing() {
    let fx = Fixture::new();
    let away = fx.one.path().join("away");
    fs::rename(fx.one.path().join(".spelaion"), &away).unwrap();
    let config = fx.config();
    assert_eq!(config.folder_trust(&fx.root(1)), FolderTrust::Unreachable);
    let listed: Vec<_> = config
        .list()
        .into_iter()
        .filter(|s| s.key.folder == Some(fx.root(1)))
        .collect();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0].listing,
        Listing::Unreachable {
            host: Some("web.internal".into())
        }
    );
    assert!(matches!(
        config.resolve_with(&fx.key(1, "web"), &|_| None),
        Err(ResolveError::Unreachable { .. })
    ));
    assert!(matches!(
        config.create_server(&fx.key(1, "db"), &server("db"), &mut Saved::default()),
        Err(LayerError::Unreachable(_))
    ));
    // Nothing of its trust was lost: back, it is as it was.
    fs::rename(&away, fx.one.path().join(".spelaion")).unwrap();
    assert_eq!(fx.review(1), 0);
    fx.config()
        .resolve_with(&fx.key(1, "web"), &|_| None)
        .unwrap();

    // An untrusted folder out of reach lists nothing, and is still listed as a folder.
    fs::rename(fx.two.path().join(".spelaion"), fx.two.path().join("away")).unwrap();
    let config = fx.config();
    assert_eq!(config.folder_trust(&fx.root(2)), FolderTrust::Unreachable);
    assert!(
        config
            .list()
            .iter()
            .all(|s| s.key.folder != Some(fx.root(2)))
    );
}
