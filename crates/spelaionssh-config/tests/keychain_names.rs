//! The names of a team folder's keychain entries (ADR-042): SpelaionDB's, held here as text for
//! each system, so that a bastion's password is typed once for both products; and never one that
//! another folder's entry can have.

#[path = "support/passwords.rs"]
mod passwords;

use std::path::{Path, PathBuf};

use spelaionssh_config::{
    Config, ConnectionId, ConnectionKey, FolderRoot, ResolveError, SecretOwner, SecretRef,
    close_team_folder, old_entries, open_team_folder, open_team_folder_entries, open_team_folders,
    secret_reference, server_password_entry, set_team_folder_read_only,
};

/// The entry each of a team folder's references reads: hop 1 of the profile `bastion`, its proxy,
/// `keychain:directory`, and the server `prod/web`'s own.
fn names(root: &FolderRoot) -> [String; 4] {
    let hop = SecretOwner::ProfileHop {
        layer: Some(root.clone()),
        profile: "bastion".into(),
        hop: 0,
    };
    let proxy = SecretOwner::ProfileProxy {
        layer: Some(root.clone()),
        profile: "bastion".into(),
    };
    [
        reads("keychain", &hop),
        reads("keychain", &proxy),
        reads("keychain:directory", &hop),
        server_password_entry(&ConnectionKey::in_folder(
            root.clone(),
            ConnectionId::new("prod/web"),
        )),
    ]
}

fn reads(reference: &str, owner: &SecretOwner) -> String {
    match secret_reference(reference, owner) {
        Ok(SecretRef::Keychain { entry }) => entry,
        other => panic!("{other:?}"),
    }
}

/// SpelaionDB's names since its 0.22 (its ADR-113), as text, and the server's in the same form.
#[test]
#[cfg(windows)]
fn a_team_folders_names_are_spelaiondbs_on_windows() {
    assert_eq!(
        names(&FolderRoot::new(r"C:\work\a")),
        [
            r"repo:\\?\C:\work\a//tunnel/bastion/1/password",
            r"repo:\\?\C:\work\a//tunnel/bastion/proxy/password",
            r"repo:\\?\C:\work\a//directory",
            r"ssh-repo:\\?\C:\work\a//prod/web/password",
        ]
    );
    // A share keeps its form in both products, and a drive's root its `\`.
    assert_eq!(
        names(&FolderRoot::new(r"\\?\UNC\server\share\team"))[0],
        r"repo:\\?\UNC\server\share\team//tunnel/bastion/1/password"
    );
    assert_eq!(
        names(&FolderRoot::new(r"D:\"))[0],
        r"repo:\\?\D:\//tunnel/bastion/1/password"
    );
}

#[test]
#[cfg(not(windows))]
fn a_team_folders_names_are_spelaiondbs_on_linux_and_macos() {
    assert_eq!(
        names(&FolderRoot::new("/work/a")),
        [
            "repo:/work/a//tunnel/bastion/1/password",
            "repo:/work/a//tunnel/bastion/proxy/password",
            "repo:/work/a//directory",
            "ssh-repo:/work/a//prod/web/password",
        ]
    );
}

/// SpelaionDB's rule (`keychain_prefix` over `canonical_folder`, in its `identity.rs`) on a folder
/// that is there, against the names of the same folder opened here.
#[test]
fn a_folder_opened_in_both_products_has_the_same_names() {
    let personal = tempfile::tempdir().unwrap();
    let team = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(team.path().join(".spelaion")).unwrap();
    let root = open_team_folder(personal.path(), team.path()).unwrap();
    let spelaiondb = |own: &str| {
        let canonical = std::fs::canonicalize(team.path()).unwrap();
        format!("repo:{}//{own}", canonical.display())
    };
    let [hop, proxy, named, _] = names(&root);
    assert_eq!(hop, spelaiondb("tunnel/bastion/1/password"));
    assert_eq!(proxy, spelaiondb("tunnel/bastion/proxy/password"));
    assert_eq!(named, spelaiondb("directory"));
}

/// A team folder opened and trusted, whose path is no longer the canonical one it was opened by:
/// its letters changed case, or it moved and a link was left where it was.
struct Renamed {
    personal: tempfile::TempDir,
    _base: tempfile::TempDir,
    opened: FolderRoot,
    now: PathBuf,
}

impl Renamed {
    fn new() -> Self {
        let personal = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let before = base.path().join("Team");
        std::fs::create_dir_all(before.join(".spelaion/servers")).unwrap();
        std::fs::write(
            before.join(".spelaion/servers/web.toml"),
            "schema_version = 1\nhost = \"h\"\nuser = \"u\"\npassword = { secret = \"keychain:directory\" }\n",
        )
        .unwrap();
        let opened = open_team_folder(personal.path(), &before).unwrap();
        #[cfg(windows)]
        let now = {
            let now = base.path().join("TEAM");
            std::fs::rename(&before, &now).unwrap();
            now
        };
        #[cfg(not(windows))]
        let now = {
            let now = base.path().join("moved");
            std::fs::rename(&before, &now).unwrap();
            std::os::unix::fs::symlink(&now, &before).unwrap();
            now
        };
        Self {
            personal,
            opened,
            now: std::fs::canonicalize(now).unwrap(),
            _base: base,
        }
    }

    fn open(&self) -> Vec<FolderRoot> {
        open_team_folders(self.personal.path()).unwrap()
    }
}

/// SpelaionDB makes the path canonical each time it names an entry: the path this folder was
/// opened by names another one.
#[test]
fn a_folder_whose_path_changed_since_it_was_opened_has_spelaiondbs_names() {
    let fx = Renamed::new();
    let [root] = fx.open().try_into().unwrap();
    assert_eq!(
        names(&root)[2],
        format!("repo:{}//directory", fx.now.display())
    );
}

/// It is one folder still, for everything that finds it in the list.
#[test]
fn a_folder_whose_path_changed_is_open_once_and_can_be_changed_and_closed() {
    let fx = Renamed::new();
    let personal = fx.personal.path();
    let root = open_team_folder(personal, &fx.now).unwrap();
    assert_eq!(fx.open(), std::slice::from_ref(&root));
    set_team_folder_read_only(personal, &root, true).unwrap();
    let entries = open_team_folder_entries(personal).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!((&entries[0].root, entries[0].read_only), (&root, true));
    close_team_folder(personal, &root).unwrap();
    assert_eq!(fx.open(), []);
}

/// What was trusted was the folder at the old path: where that path leads now is asked about.
#[test]
fn trust_does_not_follow_a_path_to_where_it_leads_now() {
    let fx = Renamed::new();
    let before = Config::load(fx.personal.path(), std::slice::from_ref(&fx.opened));
    before
        .trust_folder(&fx.opened, &mut passwords::Saved::default())
        .unwrap();
    let open = fx.open();
    let web = ConnectionKey::in_folder(open[0].clone(), ConnectionId::new("web"));
    assert!(matches!(
        Config::load(fx.personal.path(), &open).resolve(&web),
        Err(ResolveError::Untrusted { .. })
    ));
}

/// Two texts that are one path find the same server, so they must name the same entries: with
/// `/work//a`, the folder `/work` would have had one of the same name.
#[test]
fn every_way_to_write_a_path_gives_the_same_names() {
    let (written, others) = if cfg!(windows) {
        (r"C:\work\a", [r"c:\work\a", r"C:\work\a\", "C:/work//a"])
    } else {
        ("/work/a", ["/work/a/", "/work//a", "/work/./a"])
    };
    for other in others {
        assert_eq!(FolderRoot::new(written), FolderRoot::new(other));
        assert_eq!(
            names(&FolderRoot::new(written)),
            names(&FolderRoot::new(other))
        );
    }
}

/// Two servers of two folders, one inside the other, whose names met before.
#[test]
fn a_folder_inside_another_has_names_of_its_own() {
    let (outer, inner) = if cfg!(windows) {
        (r"C:\work\a", r"C:\work\a\sub")
    } else {
        ("/work/a", "/work/a/sub")
    };
    let server = |folder: &str, id: &str| {
        server_password_entry(&ConnectionKey::in_folder(
            FolderRoot::new(Path::new(folder)),
            ConnectionId::new(id),
        ))
    };
    assert_ne!(server(outer, "sub/web"), server(inner, "web"));
    let named = |folder: &str, name: &str| {
        reads(
            &format!("keychain:{name}"),
            &SecretOwner::Server(ConnectionKey::in_folder(
                FolderRoot::new(folder),
                ConnectionId::new("web"),
            )),
        )
    };
    for name in ["sub/db", "sub//db", "/sub/db", r"\sub/db", "/sub//db"] {
        for own in ["db", "/db"] {
            assert_ne!(named(outer, name), named(inner, own), "{name} and {own}");
        }
    }
}

// The names entries had before, and when one may be read: only when no other folder can have
// written it.

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn an_entry_that_is_not_a_team_folders_never_had_another_name() {
    let personal = tempfile::tempdir().unwrap();
    for entry in [
        "ssh~/prod/web/password",
        "~/tunnel/bastion/1/password",
        "directory",
        "a//b",
        "key:/home/ana/.ssh/id_ed25519",
        "",
    ] {
        assert_eq!(
            old_entries(personal.path(), entry),
            <[&str; 0]>::default(),
            "{entry}"
        );
    }
}

#[cfg(windows)]
mod on_windows {
    use super::*;

    #[test]
    fn a_shared_entry_is_looked_for_as_spelaiondb_named_it_and_then_as_we_did() {
        let personal = tempfile::tempdir().unwrap();
        let [hop, _, named, server] =
            names(&FolderRoot::new(r"C:\work\a")).map(|name| old_entries(personal.path(), &name));
        assert_eq!(
            hop,
            [
                r"repo:\\?\C:\work\a/tunnel/bastion/1/password",
                r"repo:C:\work\a/tunnel/bastion/1/password",
            ]
        );
        assert_eq!(
            named,
            [r"repo:\\?\C:\work\a/directory", r"repo:C:\work\a/directory"]
        );
        // A server's entry was only ever ours.
        assert_eq!(server, [r"ssh-repo:C:\work\a/prod/web/password"]);
        // Both products named a share's alike.
        assert_eq!(
            old_entries(
                personal.path(),
                &names(&FolderRoot::new(r"\\?\UNC\server\share\team"))[2]
            ),
            [r"repo:\\?\UNC\server\share\team/directory"]
        );
    }

    /// No Windows folder holds a `/`: an old name says where its folder ends, whatever is around.
    #[test]
    fn no_folder_around_and_no_broken_list_makes_a_name_uncertain() {
        let personal = tempfile::tempdir().unwrap();
        write(personal.path(), "trusted-workspaces.toml", "not = [toml");
        let team = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(team.path().join(".spelaion")).unwrap();
        std::fs::create_dir_all(team.path().join("sub").join(".spelaion")).unwrap();
        let root = open_team_folder(personal.path(), team.path()).unwrap();
        let entry = server_password_entry(&ConnectionKey::in_folder(
            root.clone(),
            ConnectionId::new("sub/web"),
        ));
        assert_eq!(
            old_entries(personal.path(), &entry),
            [format!("ssh-repo:{root}/sub/web/password")]
        );
    }

    #[test]
    fn a_name_with_two_slashes_is_never_an_old_one() {
        let personal = tempfile::tempdir().unwrap();
        for own in ["/db", "sub//db"] {
            assert!(old_entries(personal.path(), &format!(r"repo:\\?\C:\a//{own}")).is_empty());
        }
    }
}

#[cfg(not(windows))]
mod on_linux_and_macos {
    use std::path::PathBuf;

    use super::*;

    /// A folder with a team folder `a` in it, and `a/sub` with nothing of a team folder's.
    struct Around {
        _dir: tempfile::TempDir,
        personal: tempfile::TempDir,
        a: PathBuf,
    }

    impl Around {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let a = std::fs::canonicalize(dir.path()).unwrap().join("a");
            std::fs::create_dir_all(a.join(".spelaion")).unwrap();
            std::fs::create_dir_all(a.join("sub")).unwrap();
            Self {
                _dir: dir,
                personal: tempfile::tempdir().unwrap(),
                a,
            }
        }

        fn old(&self, folder: &Path, id: &str) -> Vec<String> {
            let entry = server_password_entry(&ConnectionKey::in_folder(
                FolderRoot::new(folder),
                ConnectionId::new(id),
            ));
            old_entries(self.personal.path(), &entry)
        }

        /// `a`'s own server keeps its old name, and `sub/web`, which `a/sub`'s `web` shared,
        /// has none that may be read.
        fn assert_only_what_met_is_left(&self) {
            assert_eq!(
                self.old(&self.a, "web"),
                [format!("ssh-repo:{}/web/password", self.a.display())]
            );
            assert!(self.old(&self.a, "sub/web").is_empty());
        }
    }

    #[test]
    fn both_products_named_an_entry_alike_before() {
        let fx = Around::new();
        let folder = fx.a.display();
        let [hop, proxy, named, server] = names(&FolderRoot::new(&fx.a))
            .map(|name| old_entries(fx.personal.path(), &name).join(" and "));
        assert_eq!(hop, format!("repo:{folder}/tunnel/bastion/1/password"));
        assert_eq!(
            proxy,
            format!("repo:{folder}/tunnel/bastion/proxy/password")
        );
        assert_eq!(named, format!("repo:{folder}/directory"));
        assert_eq!(server, format!("ssh-repo:{folder}/prod/web/password"));
        // With no team folder at `sub`, it is certain too.
        assert_eq!(
            fx.old(&fx.a, "sub/web"),
            [format!("ssh-repo:{folder}/sub/web/password")]
        );
    }

    #[test]
    fn a_name_two_folders_on_disk_shared_is_neithers() {
        for dir in [".spelaion", ".spelunk"] {
            let fx = Around::new();
            let sub = fx.a.join("sub");
            std::fs::create_dir_all(sub.join(dir)).unwrap();
            fx.assert_only_what_met_is_left();
            // The other way round: `a/sub`'s `web` was also `a`'s `sub/web`.
            assert!(fx.old(&sub, "web").is_empty(), "{dir}");
        }
    }

    #[test]
    fn a_shared_name_may_be_another_folders_too() {
        let fx = Around::new();
        std::fs::create_dir_all(fx.a.join("tunnel").join(".spelaion")).unwrap();
        let [hop, proxy, named, _] =
            names(&FolderRoot::new(&fx.a)).map(|name| old_entries(fx.personal.path(), &name).len());
        assert_eq!([hop, proxy, named], [0, 0, 1]);
    }

    /// Its disk is not connected now, and only one of the lists names it.
    #[test]
    fn a_folder_that_is_gone_counts_while_a_list_names_it() {
        type Text = fn(&str) -> String;
        let lists: [(&str, Text); 5] = [
            ("ssh/trusted-folders.toml", |root| {
                format!("schema_version = 1\n[[folder]]\nroot = \"{root}\"\n")
            }),
            ("trusted-workspaces.toml", |root| {
                format!("version = 2\ntrusted = [\"{root}\"]\n")
            }),
            ("trusted-workspaces.toml", |root| {
                format!("version = 2\nlegacy = [\"{root}\"]\n")
            }),
            ("trusted-workspaces.toml", |root| {
                format!(
                    "version = 2\n[[pinned]]\nroot = \"{root}\"\nitem = \"tunnel:x\"\n\
                     [pinned.fields]\nhost = \"h\"\n"
                )
            }),
            // Before SpelaionDB's snapshots, with no version.
            ("trusted-workspaces.toml", |root| {
                format!("trusted = [\"{root}\"]\n")
            }),
        ];
        for (file, text) in lists {
            let fx = Around::new();
            let text = text(&fx.a.join("sub").display().to_string());
            write(fx.personal.path(), file, &text);
            fx.assert_only_what_met_is_left();
            // Read, and never written.
            assert_eq!(
                std::fs::read_to_string(fx.personal.path().join(file)).unwrap(),
                text
            );
        }
    }

    #[test]
    fn a_list_that_cannot_be_read_leaves_nothing_certain() {
        for (file, text) in [
            ("ssh/trusted-folders.toml", "not = [toml"),
            ("ssh/trusted-folders.toml", "schema_version = 99\n"),
            ("trusted-workspaces.toml", "not = [toml"),
            ("trusted-workspaces.toml", "trusted = \"/work/a\"\n"),
            ("trusted-workspaces.toml", "version = 3\n"),
            ("trusted-workspaces.toml", "[[pinned]]\nitem = \"x\"\n"),
        ] {
            let fx = Around::new();
            write(fx.personal.path(), file, text);
            assert!(fx.old(&fx.a, "web").is_empty(), "{file}: {text}");
        }
        // There, and not a file.
        let fx = Around::new();
        std::fs::create_dir_all(fx.personal.path().join("trusted-workspaces.toml")).unwrap();
        assert!(fx.old(&fx.a, "web").is_empty());
    }

    #[test]
    fn a_folder_that_cannot_be_looked_at_counts_as_a_team_folder() {
        let fx = Around::new();
        std::os::unix::fs::symlink(fx.a.join("loop"), fx.a.join("loop")).unwrap();
        assert!(fx.old(&fx.a, "loop/web").is_empty());
        assert_eq!(fx.old(&fx.a, "web").len(), 1);
    }

    /// A folder whose path is not UTF-8 is named with U+FFFD, which a repository can write in a
    /// server's path.
    #[test]
    fn a_name_that_may_stand_for_a_path_that_is_not_utf8_is_not_certain() {
        let fx = Around::new();
        assert!(fx.old(&fx.a, "s\u{FFFD}b/web").is_empty());
    }

    #[test]
    fn a_name_with_two_slashes_is_never_an_old_one() {
        let fx = Around::new();
        let folder = fx.a.display();
        for own in ["/db", "sub//db"] {
            let entry = format!("repo:{folder}//{own}");
            assert!(old_entries(fx.personal.path(), &entry).is_empty(), "{own}");
        }
        // The root of the disk ends in the `/` that would follow it.
        for entry in names(&FolderRoot::new("/")) {
            assert!(
                old_entries(fx.personal.path(), &entry).is_empty(),
                "{entry}"
            );
        }
    }
}
