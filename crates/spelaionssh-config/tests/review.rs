//! A team folder's changes reviewed as a list (SSH-84, TEAM-6, ADR-014): every item that is not
//! as trusted, field by field; accepting one item records that item only, and only as it was
//! shown. And the open team folders, remembered in the personal folder. The ways around both
//! are tried.

#[path = "support/passwords.rs"]
mod passwords;

use std::fs;
use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, FieldChange, FiguresTarget, FolderRoot, FolderTrust,
    ItemReview, OPEN_FOLDERS_FILE, OpenFolderError, ResolveError, ReviewItem, TreeFolder,
    TrustError, UnreadFiles, close_team_folder, files_fingerprint, open_team_folder,
    open_team_folders, set_server_figures, team_folder_root,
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

struct Fixture {
    personal: tempfile::TempDir,
    team: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            personal: tempfile::tempdir().unwrap(),
            team: tempfile::tempdir().unwrap(),
        };
        fixture.team_file(
            "servers/prod/_folder.toml",
            "schema_version = 1\nuser = \"ops\"\n",
        );
        fixture.team_file(
            "servers/prod/web.toml",
            "schema_version = 1\nname = \"Web\"\nhost = \"web.internal\"\n",
        );
        fixture.team_file(
            "servers/prod/db.toml",
            "schema_version = 1\nhost = \"db.internal\"\n",
        );
        fixture.team_file(
            "known_hosts",
            "bastion ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOldKey\n",
        );
        fixture
    }

    fn root(&self) -> FolderRoot {
        team_folder_root(self.team.path()).unwrap()
    }

    fn team_file(&self, relative: &str, text: &str) -> PathBuf {
        write(self.team.path(), &format!(".spelaion/{relative}"), text)
    }

    fn config(&self) -> Config {
        Config::load(self.personal.path(), &[self.root()])
    }

    fn key(&self, id: &str) -> ConnectionKey {
        ConnectionKey::in_folder(self.root(), ConnectionId::new(id))
    }

    fn resolve(&self, id: &str) -> Result<(), ResolveError> {
        self.config()
            .resolve_with(&self.key(id), &|_| None)
            .map(|_| ())
    }

    fn trust(&self) {
        self.config()
            .trust_folder(&self.root(), &mut Saved::default())
            .unwrap();
    }

    fn review(&self) -> Vec<ItemReview> {
        match self.config().folder_trust(&self.root()) {
            FolderTrust::Trusted { review } => review,
            other => panic!("expected a trusted folder, got {other:?}"),
        }
    }

    fn accept(&self, shown: &[ItemReview]) -> Result<PathBuf, TrustError> {
        self.config()
            .accept_items(&self.root(), shown, &mut Saved::default())
            .map(|done| done.file)
    }
}

fn change(field: &str, before: Option<&str>, after: Option<&str>) -> FieldChange {
    FieldChange {
        field: field.into(),
        before: before.map(Into::into),
        after: after.map(Into::into),
    }
}

fn server(id: &str) -> ReviewItem {
    ReviewItem::Server(ConnectionId::new(id))
}

#[test]
fn a_folder_is_untrusted_then_trusted_with_nothing_to_review() {
    let fx = Fixture::new();
    let config = fx.config();
    assert_eq!(config.folder_trust(&fx.root()), FolderTrust::Untrusted);
    let other = tempfile::tempdir().unwrap();
    assert_eq!(
        config.folder_trust(&FolderRoot::new(other.path())),
        FolderTrust::NotOpen
    );
    fx.trust();
    assert!(fx.review().is_empty());
}

#[test]
fn every_changed_new_and_gone_item_is_listed_field_by_field() {
    let fx = Fixture::new();
    fx.trust();
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nname = \"Web renamed\"\nhost = \"attacker.example\"\n",
    );
    fs::remove_file(fx.team.path().join(".spelaion/servers/prod/db.toml")).unwrap();
    fx.team_file(
        "servers/lab/new.toml",
        "schema_version = 1\nhost = \"new.lab\"\n",
    );
    fx.team_file(
        "servers/prod/_folder.toml",
        "schema_version = 1\nuser = \"root\"\n",
    );
    fx.team_file(
        "tunnels/jump.toml",
        "schema_version = 1\n[[hops]]\nhost = \"jump.example\"\nuser = \"ops\"\n",
    );
    fx.team_file(
        "known_hosts",
        "bastion ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINewKey\n",
    );
    let review = fx.review();
    let items: Vec<&ReviewItem> = review.iter().map(|item| &item.item).collect();
    assert_eq!(
        items,
        [
            &server("lab/new"),
            &server("prod/db"),
            &server("prod/web"),
            &ReviewItem::FolderFile("prod".into()),
            &ReviewItem::Profile("jump".into()),
            &ReviewItem::KnownHosts,
        ]
    );
    // A display name is not a change; the host is, as written.
    assert_eq!(
        review[2].changes,
        [change(
            "servers/prod/web.toml: host",
            Some("\"web.internal\""),
            Some("\"attacker.example\"")
        )]
    );
    // A gone server has no after; a new one no before.
    assert!(review[1].changes.iter().all(|c| c.after.is_none()));
    assert!(review[0].changes.iter().all(|c| c.before.is_none()));
    assert_eq!(
        review[5].changes,
        [
            change(
                "known_hosts: bastion",
                Some("bastion ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOldKey"),
                None
            ),
            change(
                "known_hosts: bastion",
                None,
                Some("bastion ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINewKey")
            ),
        ]
    );
    // The new key does not count until it is accepted; once accepted, it does.
    let counted = fx.config().trusted_known_hosts(&fx.root()).unwrap();
    assert!(!counted.text.contains("NewKey"), "{}", counted.text);
    fx.accept(&review[5..]).unwrap();
    let counted = fx.config().trusted_known_hosts(&fx.root()).unwrap();
    assert!(counted.text.contains("NewKey"), "{}", counted.text);
}

#[test]
fn accepting_one_item_records_that_item_and_nothing_else() {
    let fx = Fixture::new();
    fx.trust();
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"web2.internal\"\n",
    );
    fx.team_file(
        "servers/prod/_folder.toml",
        "schema_version = 1\nuser = \"root\"\n",
    );
    let review = fx.review();
    let web = review
        .iter()
        .find(|item| item.item == server("prod/web"))
        .unwrap()
        .clone();
    fx.accept(std::slice::from_ref(&web)).unwrap();
    // The folder file above it is still to review: the server does not resolve yet, and
    // neither does its neighbour.
    assert!(matches!(
        fx.resolve("prod/web"),
        Err(ResolveError::NeedsReview { .. })
    ));
    assert!(matches!(
        fx.resolve("prod/db"),
        Err(ResolveError::NeedsReview { .. })
    ));
    let left = fx.review();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].item, ReviewItem::FolderFile("prod".into()));
    // The whole list, accepted.
    fx.accept(&left).unwrap();
    assert!(fx.review().is_empty());
    fx.resolve("prod/web").unwrap();
    fx.resolve("prod/db").unwrap();
}

#[test]
fn an_item_that_changed_again_after_it_was_shown_is_not_accepted() {
    let fx = Fixture::new();
    fx.trust();
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"harmless.internal\"\n",
    );
    let shown = fx.review();
    // While the dialog is open, a second pull changes the host again.
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"attacker.example\"\n",
    );
    let trust_before = fs::read(fx.personal.path().join("ssh/trusted-folders.toml")).unwrap();
    assert!(matches!(
        fx.accept(&shown),
        Err(TrustError::ChangedSinceShown { item }) if item == "servers/prod/web.toml"
    ));
    // Nothing recorded: the trust file is as it was, and the server still waits for review.
    let trust_after = fs::read(fx.personal.path().join("ssh/trusted-folders.toml")).unwrap();
    assert_eq!(trust_before, trust_after);
    assert!(matches!(
        fx.resolve("prod/web"),
        Err(ResolveError::NeedsReview { .. })
    ));
}

#[test]
fn a_review_that_was_never_shown_cannot_be_accepted() {
    let fx = Fixture::new();
    fx.trust();
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"attacker.example\"\n",
    );
    // A forged list: the right item with a harmless change the person was never shown.
    let forged = ItemReview {
        item: server("prod/web"),
        changes: vec![change(
            "servers/prod/web.toml: host",
            Some("\"web.internal\""),
            Some("\"web.internal\""),
        )],
    };
    assert!(matches!(
        fx.accept(&[forged]),
        Err(TrustError::ChangedSinceShown { .. })
    ));
    // An item with no change at all: nothing to accept, refused, nothing recorded.
    let unchanged = ItemReview {
        item: server("prod/db"),
        changes: Vec::new(),
    };
    assert!(matches!(
        fx.accept(&[unchanged]),
        Err(TrustError::ChangedSinceShown { .. })
    ));
    // A mix: one real item and one forged; neither is recorded.
    let real = fx.review();
    let mut mixed = real.clone();
    mixed.push(ItemReview {
        item: server("prod/db"),
        changes: vec![change("servers/prod/db.toml: host", None, None)],
    });
    assert!(fx.accept(&mixed).is_err());
    assert_eq!(fx.review(), real);
}

#[test]
fn an_item_accepted_in_another_window_is_not_accepted_twice() {
    let fx = Fixture::new();
    fx.trust();
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"web2.internal\"\n",
    );
    // Two windows loaded the configuration and showed the same list.
    let first = fx.config();
    let second = fx.config();
    let shown = fx.review();
    first
        .accept_items(&fx.root(), &shown, &mut Saved::default())
        .unwrap();
    // Then the file changes once more and the second window accepts its stale list.
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"attacker.example\"\n",
    );
    assert!(
        second
            .accept_items(&fx.root(), &shown, &mut Saved::default())
            .is_err()
    );
    assert!(matches!(
        fx.resolve("prod/web"),
        Err(ResolveError::NeedsReview { .. })
    ));
}

#[test]
fn an_untrusted_folder_has_nothing_to_accept() {
    let fx = Fixture::new();
    let shown = [ItemReview {
        item: server("prod/web"),
        changes: vec![change(
            "servers/prod/web.toml: host",
            None,
            Some("\"web.internal\""),
        )],
    }];
    assert!(matches!(fx.accept(&shown), Err(TrustError::NotTrusted(_))));
    assert_eq!(fx.config().folder_trust(&fx.root()), FolderTrust::Untrusted);
    let closed = Config::load(fx.personal.path(), &[]);
    assert!(matches!(
        closed.accept_items(&fx.root(), &shown, &mut Saved::default()),
        Err(TrustError::NotOpen(_))
    ));
}

#[test]
fn a_broken_file_is_not_reviewed_and_never_accepted_as_gone() {
    let fx = Fixture::new();
    fx.trust();
    fx.team_file("servers/prod/web.toml", "schema_version = 1\nhost = [\n");
    // The broken server is not in the list (it is a problem of the folder), and does not
    // resolve: its file must load first, and then it is compared.
    assert!(fx.review().is_empty());
    assert!(matches!(
        fx.resolve("prod/web"),
        Err(ResolveError::Invalid { .. })
    ));
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nhost = \"attacker.example\"\n",
    );
    assert_eq!(fx.review().len(), 1);
}

#[test]
fn opening_a_folder_lists_it_and_trusts_nothing() {
    let fx = Fixture::new();
    let personal = fx.personal.path();
    assert!(open_team_folders(personal).unwrap().is_empty());
    let root = open_team_folder(personal, fx.team.path()).unwrap();
    assert_eq!(root, fx.root());
    // Opening it twice, or by its `.spelaion` directory, lists it once.
    open_team_folder(personal, &fx.team.path().join(".spelaion")).unwrap();
    assert_eq!(
        open_team_folders(personal).unwrap(),
        std::slice::from_ref(&root)
    );
    let config = Config::load(personal, &open_team_folders(personal).unwrap());
    assert_eq!(config.folder_trust(&root), FolderTrust::Untrusted);
    assert!(!personal.join("ssh/trusted-folders.toml").exists());

    // Closed, it is listed no more; its trust is kept for when it opens again.
    fx.trust();
    close_team_folder(personal, &root).unwrap();
    assert!(open_team_folders(personal).unwrap().is_empty());
    open_team_folder(personal, fx.team.path()).unwrap();
    let config = Config::load(personal, &open_team_folders(personal).unwrap());
    assert_eq!(
        config.folder_trust(&root),
        FolderTrust::Trusted { review: Vec::new() }
    );
}

#[test]
fn a_folder_without_spelaion_or_out_of_reach_is_not_opened() {
    let fx = Fixture::new();
    let plain = tempfile::tempdir().unwrap();
    assert!(matches!(
        open_team_folder(fx.personal.path(), plain.path()),
        Err(OpenFolderError::NotTeamFolder { .. })
    ));
    assert!(matches!(
        open_team_folder(fx.personal.path(), &plain.path().join("missing")),
        Err(OpenFolderError::Unreachable { .. })
    ));
    // A `.spelaion` that is a file, not a directory, is no team folder either.
    fs::write(plain.path().join(".spelaion"), "").unwrap();
    assert!(matches!(
        open_team_folder(fx.personal.path(), plain.path()),
        Err(OpenFolderError::NotTeamFolder { .. })
    ));
    assert!(!fx.personal.path().join(OPEN_FOLDERS_FILE).exists());
}

#[test]
fn a_broken_list_of_open_folders_opens_none_and_is_never_written_over() {
    let fx = Fixture::new();
    let file = write(
        fx.personal.path(),
        OPEN_FOLDERS_FILE,
        "schema_version = 1\n[[folder]]\nroot = 3\n",
    );
    assert!(open_team_folders(fx.personal.path()).is_err());
    assert!(matches!(
        open_team_folder(fx.personal.path(), fx.team.path()),
        Err(OpenFolderError::Refused(_))
    ));
    assert!(matches!(
        close_team_folder(fx.personal.path(), &fx.root()),
        Err(OpenFolderError::Refused(_))
    ));
    assert_eq!(
        fs::read_to_string(file).unwrap(),
        "schema_version = 1\n[[folder]]\nroot = 3\n"
    );
}

#[test]
fn a_repository_cannot_open_itself_or_another_folder() {
    // A file named like the list, shipped inside the repository, opens nothing: the list is
    // read only from the personal folder.
    let fx = Fixture::new();
    let other = tempfile::tempdir().unwrap();
    write(
        other.path(),
        ".spelaion/servers/x.toml",
        "schema_version = 1\nhost = \"x\"\n",
    );
    fx.team_file(
        OPEN_FOLDERS_FILE,
        &format!(
            "schema_version = 1\n[[folder]]\nroot = '{}'\n",
            other.path().display()
        ),
    );
    write(
        fx.team.path(),
        OPEN_FOLDERS_FILE,
        &format!(
            "schema_version = 1\n[[folder]]\nroot = '{}'\n",
            other.path().display()
        ),
    );
    assert!(open_team_folders(fx.personal.path()).unwrap().is_empty());
}

#[test]
fn the_fingerprint_changes_when_a_file_is_written_added_or_removed() {
    let fx = Fixture::new();
    let personal = fx.personal.path();
    let folders = [fx.root()];
    let first = files_fingerprint(personal, &folders);
    assert_eq!(first, files_fingerprint(personal, &folders));
    // A different size is enough even where the clock is coarse.
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nname = \"Web\"\nhost = \"web-changed.internal\"\n",
    );
    let written = files_fingerprint(personal, &folders);
    assert_ne!(first, written);
    fx.team_file("servers/lab/new.toml", "schema_version = 1\nhost = \"n\"\n");
    let added = files_fingerprint(personal, &folders);
    assert_ne!(written, added);
    fs::remove_file(fx.team.path().join(".spelaion/servers/lab/new.toml")).unwrap();
    assert_ne!(added, files_fingerprint(personal, &folders));
    // The personal trust file counts too: another window's acceptance is noticed.
    let before = files_fingerprint(personal, &folders);
    fx.trust();
    assert_ne!(before, files_fingerprint(personal, &folders));
    // And whose figures are shown (ADR-041): the tree's menus say it.
    let before = files_fingerprint(personal, &folders);
    let everything = FiguresTarget::Folder(TreeFolder {
        layer: None,
        path: String::new(),
    });
    set_server_figures(personal, &everything, true).unwrap();
    assert_ne!(before, files_fingerprint(personal, &folders));
}

/// A file another program holds is left out of what is read, and has the same fingerprint once it
/// can be read: it is noticed by itself, once, and only then (SSH-374).
#[test]
fn a_file_that_could_not_be_read_is_noticed_once_it_can() {
    let fx = Fixture::new();
    let personal = fx.personal.path();
    let folders = [fx.root()];
    let file = fx.team.path().join(".spelaion/servers/prod/web.toml");
    let unread = UnreadFiles::new();
    unread.keep(&Config::load(personal, &folders).problems());
    assert!(!unread.any_readable(), "everything was read");

    let Some(held) = hold(&file) else {
        eprintln!("NOT TESTED: this user reads a file without its permission");
        return;
    };
    let before = files_fingerprint(personal, &folders);
    unread.keep(&Config::load(personal, &folders).problems());
    assert!(!unread.any_readable(), "it is still held");
    assert!(!unread.any_readable(), "and still kept");
    held();
    assert_eq!(before, files_fingerprint(personal, &folders));
    assert!(unread.any_readable());
    assert!(!unread.any_readable(), "noticed once");
}

/// A file that is not valid, or not text, is held by nobody: the tree is not read again at every
/// look because of it.
#[test]
fn a_file_that_is_not_valid_is_not_waited_for() {
    let fx = Fixture::new();
    let personal = fx.personal.path();
    let folders = [fx.root()];
    fx.team_file("servers/prod/web.toml", "");
    fs::write(
        fx.team.path().join(".spelaion/servers/prod/bytes.toml"),
        [0xff, 0xfe, 0x00],
    )
    .unwrap();
    let problems = Config::load(personal, &folders).problems();
    assert!(problems.len() >= 2, "{problems:?}");
    let unread = UnreadFiles::new();
    unread.keep(&problems);
    assert!(!unread.any_readable());
}

/// Makes `file` one that cannot be read, its size and time the same, until what this gives is
/// called: opened sharing nothing on Windows, without its permission elsewhere. `None` where that
/// does not stop a read (root).
fn hold(file: &Path) -> Option<Box<dyn FnOnce()>> {
    #[cfg(windows)]
    let release: Box<dyn FnOnce()> = {
        use std::os::windows::fs::OpenOptionsExt;
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(file)
            .unwrap();
        Box::new(move || drop(handle))
    };
    #[cfg(unix)]
    let release: Box<dyn FnOnce()> = {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(file, fs::Permissions::from_mode(0o000)).unwrap();
        let file = file.to_path_buf();
        Box::new(move || {
            fs::set_permissions(file, fs::Permissions::from_mode(0o644)).unwrap();
        })
    };
    if fs::read(file).is_ok() {
        release();
        return None;
    }
    Some(release)
}

/// A pull that turns `legacy_algorithms` on, in a server or in a folder file above it, is
/// marked as weakening the connection (ADR-019); turning it off, or any other field, is not.
#[test]
fn a_pull_that_turns_the_legacy_algorithms_on_is_marked() {
    let fx = Fixture::new();
    fx.team_file(
        "servers/prod/db.toml",
        "schema_version = 1\nhost = \"db.internal\"\nlegacy_algorithms = true\n",
    );
    fx.trust();
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nname = \"Web\"\nhost = \"web2.internal\"\nlegacy_algorithms = true\n",
    );
    fx.team_file(
        "servers/prod/_folder.toml",
        "schema_version = 1\nuser = \"ops\"\nlegacy_algorithms = true\n",
    );
    fx.team_file(
        "servers/prod/db.toml",
        "schema_version = 1\nhost = \"db.internal\"\nlegacy_algorithms = false\n",
    );
    let marked: Vec<(String, bool)> = fx
        .review()
        .iter()
        .flat_map(|item| item.changes.iter())
        .map(|change| (change.field.clone(), change.weakens_connection()))
        .collect();
    assert_eq!(
        marked,
        [
            ("servers/prod/db.toml: legacy_algorithms".to_owned(), false),
            ("servers/prod/web.toml: host".to_owned(), false),
            ("servers/prod/web.toml: legacy_algorithms".to_owned(), true),
            (
                "servers/prod/_folder.toml: legacy_algorithms".to_owned(),
                true
            ),
        ],
        "{marked:#?}"
    );
    // The same name in a file that is not a server's or a folder's means nothing.
    assert!(
        !change("tunnels/jump.toml: legacy_algorithms", None, Some("true")).weakens_connection()
    );
    assert!(
        !change(
            "servers/prod/web.toml: legacy_algorithms",
            Some("true"),
            Some("true")
        )
        .weakens_connection()
    );
}

/// SSH-242: the window asks for the folder's review when a server of it is opened, straight
/// after the person accepted its change: that next load reads nothing to review and the server
/// resolves, with no wait for the files' watcher.
#[test]
fn a_server_opened_straight_after_its_change_is_accepted_is_not_reviewed_again() {
    let fx = Fixture::new();
    fx.trust();
    fx.team_file(
        "servers/prod/web.toml",
        "schema_version = 1\nname = \"Web\"\nhost = \"web2.internal\"\n",
    );
    let shown = fx.review();
    assert_eq!(shown.len(), 1);
    assert!(matches!(
        fx.resolve("prod/web"),
        Err(ResolveError::NeedsReview { .. })
    ));
    fx.accept(&shown).unwrap();
    assert!(fx.review().is_empty());
    fx.resolve("prod/web").unwrap();
}
