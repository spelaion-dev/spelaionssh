//! Changing the tree's folders (CONN-6), and moving and deleting one server (SSH-314): what the core adds to the configuration's change. A
//! saved password follows its own server and never another's, and a folder something is open in
//! is not moved. The files, the trust and the agents are `spelaionssh-config`'s tests.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use spelaionssh_config::{ConnectionId, ConnectionKey, FolderContents, TreeFolder};
use spelaionssh_core::folders::FolderChangeError;
use spelaionssh_core::secrets::{Keychain, KeychainError};
use spelaionssh_core::{Config, Core, KnownHosts, NonInteractive, Secret, TerminalSize};

#[derive(Default)]
struct MemoryKeychain {
    entries: Mutex<HashMap<String, String>>,
    /// Refuses to write.
    refuses: bool,
    /// Refuses to delete too, as one that is locked.
    keeps: std::sync::atomic::AtomicBool,
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(entry)
            .cloned()
            .map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        if self.refuses {
            return Err(KeychainError::Failed {
                entry: entry.into(),
                message: "locked".into(),
            });
        }
        self.entries
            .lock()
            .unwrap()
            .insert(entry.into(), secret.expose().into());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        if self.keeps.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(KeychainError::Failed {
                entry: entry.into(),
                message: "locked".into(),
            });
        }
        self.entries.lock().unwrap().remove(entry);
        Ok(())
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

struct Fixture {
    personal: spelaionssh_testing::Folder,
    keychain: Arc<MemoryKeychain>,
    core: Core,
}

impl Fixture {
    /// `lab/web` and `lab/deep/db`, with the keychain holding `entries`.
    fn new(entries: &[(&str, &str)], refuses: bool) -> Self {
        let personal = spelaionssh_testing::folder();
        // Nothing listens there: a session to it is open all the same.
        let server = "schema_version = 1\nhost = \"127.0.0.1\"\nport = 1\nuser = \"u\"\n";
        write(personal.path(), "servers/lab/web.toml", server);
        write(personal.path(), "servers/lab/deep/db.toml", server);
        write(personal.path(), "servers/laboratory/other.toml", server);
        let keychain = Arc::new(MemoryKeychain {
            entries: Mutex::new(
                entries
                    .iter()
                    .map(|(entry, value)| ((*entry).to_owned(), (*value).to_owned()))
                    .collect(),
            ),
            refuses,
            keeps: false.into(),
        });
        let core = Core::with_keychain(
            Config::load(personal.path(), &[]),
            KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: personal.path().join("known_hosts"),
            },
            keychain.clone(),
        );
        Self {
            personal,
            keychain,
            core,
        }
    }

    fn entries(&self) -> Vec<(String, String)> {
        let mut entries: Vec<_> = self
            .keychain
            .entries
            .lock()
            .unwrap()
            .iter()
            .map(|(entry, value)| (entry.clone(), value.clone()))
            .collect();
        entries.sort();
        entries
    }
}

fn key(id: &str) -> ConnectionKey {
    ConnectionKey::personal(ConnectionId::new(id))
}

fn entry(entry: &str, value: &str) -> (String, String) {
    (entry.to_owned(), value.to_owned())
}

#[test]
fn a_saved_password_follows_its_server_and_one_left_there_is_removed() {
    let fx = Fixture::new(
        &[
            ("ssh~/lab/web/password", "of-web"),
            // Left by servers that were at `prod/…` once, and are not any more.
            ("ssh~/prod/web/password", "of-another"),
            ("ssh~/prod/deep/db/password", "of-another-too"),
        ],
        false,
    );
    let changed = fx
        .core
        .rename_folder(&TreeFolder::personal("lab"), "prod")
        .unwrap();
    assert_eq!(changed.moved.folder, TreeFolder::personal("prod"));
    assert!(changed.passwords_lost.is_empty());
    // `prod/deep/db` had none, so the one left at its path is not sent to it.
    assert_eq!(fx.entries(), [entry("ssh~/prod/web/password", "of-web")]);
}

#[test]
fn a_password_the_keychain_does_not_move_is_said_and_never_another_servers() {
    let fx = Fixture::new(
        &[
            ("ssh~/lab/web/password", "of-web"),
            ("ssh~/prod/web/password", "of-another"),
        ],
        true,
    );
    let changed = fx
        .core
        .rename_folder(&TreeFolder::personal("lab"), "prod")
        .unwrap();
    assert_eq!(changed.passwords_lost, [key("prod/web")]);
    assert!(changed.passwords_left.is_empty());
    assert!(!format!("{changed:?}").contains("of-web"));
    // Nor is it left for another server put at `lab/web`.
    assert_eq!(fx.entries(), []);
}

#[test]
fn a_copy_has_no_password_and_a_deleted_folder_leaves_none() {
    let fx = Fixture::new(
        &[
            ("ssh~/lab/web/password", "of-web"),
            ("ssh~/lab-2/web/password", "of-another"),
            ("ssh~/laboratory/other/password", "of-other"),
        ],
        false,
    );
    let copy = fx
        .core
        .duplicate_folder(&TreeFolder::personal("lab"), "lab-2")
        .unwrap();
    assert_eq!(copy.folder, TreeFolder::personal("lab-2"));
    assert_eq!(copy.cleared.len(), 1, "{:?}", copy.cleared);
    assert_eq!(copy.cleared[0].path.id(), "lab-2/web");
    assert_eq!(
        fx.entries(),
        [
            entry("ssh~/lab/web/password", "of-web"),
            entry("ssh~/laboratory/other/password", "of-other"),
        ]
    );
    fx.core.reload(Config::load(fx.personal.path(), &[]));
    let shown = FolderContents {
        servers: 2,
        folders: 1,
    };
    fx.core
        .delete_folder(&TreeFolder::personal("lab"), shown)
        .unwrap();
    assert_eq!(
        fx.entries(),
        [entry("ssh~/laboratory/other/password", "of-other")]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_with_something_open_is_not_moved_until_it_is_closed() {
    let fx = Fixture::new(&[("ssh~/lab/deep/db/password", "of-db")], false);
    let size = TerminalSize { cols: 80, rows: 24 };
    let session = fx
        .core
        .open(&key("lab/deep/db"), size, Arc::new(NonInteractive))
        .await
        .unwrap();
    let lab = TreeFolder::personal("lab");
    let top = TreeFolder::personal("laboratory");
    for refused in [
        fx.core.rename_folder(&lab, "prod"),
        fx.core.move_folder(&lab, &top),
    ] {
        match refused {
            Err(FolderChangeError::InUse { servers }) => {
                assert_eq!(servers, [key("lab/deep/db")]);
            }
            other => panic!("not refused: {other:?}"),
        }
    }
    assert!(fx.personal.path().join("servers").join("lab").is_dir());
    assert_eq!(
        fx.entries(),
        [entry("ssh~/lab/deep/db/password", "of-db")],
        "a refused move moves no password"
    );
    // One whose path only starts with the same letters is not inside.
    fx.core
        .rename_folder(&TreeFolder::personal("laboratory"), "annex")
        .unwrap();
    fx.core.close(session);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !fx.core.sessions().is_empty() && std::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    fx.core.reload(Config::load(fx.personal.path(), &[]));
    fx.core.rename_folder(&lab, "prod").unwrap();
}

// One server (SSH-314): the same rules as its folder's.

#[test]
fn a_servers_password_goes_with_it_and_none_is_left_for_another() {
    let fx = Fixture::new(
        &[
            ("ssh~/lab/web/password", "of-web"),
            ("ssh~/laboratory/other/password", "of-other"),
            // Left by servers that were there once.
            ("ssh~/lab/deep/web/password", "of-another"),
            ("ssh~/db/password", "of-another-too"),
        ],
        false,
    );
    let changed = fx
        .core
        .move_server(&key("lab/web"), &key("lab/deep/web"))
        .unwrap();
    assert!(changed.passwords_lost.is_empty() && changed.passwords_left.is_empty());
    // One with no password is not given the one that was there.
    fx.core.reload(Config::load(fx.personal.path(), &[]));
    fx.core
        .move_server(&key("lab/deep/db"), &key("db"))
        .unwrap();
    assert_eq!(
        fx.entries(),
        [
            entry("ssh~/lab/deep/web/password", "of-web"),
            entry("ssh~/laboratory/other/password", "of-other"),
        ]
    );
    // To where it is, it keeps it.
    fx.core.reload(Config::load(fx.personal.path(), &[]));
    let web = key("lab/deep/web");
    fx.core.move_server(&web, &web).unwrap();
    assert_eq!(fx.entries().len(), 2);
    // Deleted, nothing of it is left.
    assert!(fx.core.delete_server(&web).unwrap().is_empty());
    assert_eq!(
        fx.entries(),
        [entry("ssh~/laboratory/other/password", "of-other")]
    );
}

#[test]
fn a_refused_change_of_a_server_touches_no_password() {
    let entries = [
        ("ssh~/lab/web/password", "of-web"),
        ("ssh~/laboratory/other/password", "of-other"),
    ];
    let fx = Fixture::new(&entries, false);
    write(
        fx.personal.path(),
        "clusters/shop.toml",
        "schema_version = 1\ncontext = \"c\"\nnamespace = \"shop\"\nserver = \"lab/web\"\n",
    );
    fx.core.reload(Config::load(fx.personal.path(), &[]));
    fx.core.delete_server(&key("lab/web")).unwrap_err();
    fx.core
        .move_server(&key("lab/web"), &key("laboratory/other"))
        .unwrap_err();
    assert_eq!(
        fx.entries(),
        entries.map(|(name, value)| entry(name, value))
    );
}

#[test]
fn a_password_the_keychain_keeps_is_said_with_its_place_and_never_its_value() {
    let left = |fx: &Fixture| {
        fx.keychain
            .keeps
            .store(true, std::sync::atomic::Ordering::SeqCst);
    };
    // Written at the new path and not removed at the old one.
    let fx = Fixture::new(&[("ssh~/lab/web/password", "of-web")], false);
    left(&fx);
    let changed = fx.core.move_server(&key("lab/web"), &key("web")).unwrap();
    assert!(changed.passwords_lost.is_empty());
    assert_eq!(changed.passwords_left, [key("lab/web")]);
    assert!(!format!("{changed:?}").contains("of-web"));
    // Neither written nor removed.
    let fx = Fixture::new(
        &[
            ("ssh~/lab/web/password", "of-web"),
            ("ssh~/web/password", "of-another"),
        ],
        true,
    );
    left(&fx);
    let changed = fx.core.move_server(&key("lab/web"), &key("web")).unwrap();
    assert_eq!(changed.passwords_lost, [key("web")]);
    assert_eq!(changed.passwords_left, [key("lab/web"), key("web")]);
    // A deleted server's.
    let fx = Fixture::new(&[("ssh~/lab/web/password", "of-web")], false);
    left(&fx);
    let kept = fx.core.delete_server(&key("lab/web")).unwrap();
    assert_eq!(kept, [key("lab/web")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_with_something_open_is_not_moved_until_it_is_closed() {
    let fx = Fixture::new(&[("ssh~/lab/web/password", "of-web")], false);
    let size = TerminalSize { cols: 80, rows: 24 };
    let session = fx
        .core
        .open(&key("lab/web"), size, Arc::new(NonInteractive))
        .await
        .unwrap();
    match fx.core.move_server(&key("lab/web"), &key("web")) {
        Err(FolderChangeError::InUse { servers }) => assert_eq!(servers, [key("lab/web")]),
        other => panic!("not refused: {other:?}"),
    }
    assert_eq!(fx.entries(), [entry("ssh~/lab/web/password", "of-web")]);
    // Another server of the folder moves all the same.
    fx.core
        .move_server(&key("lab/deep/db"), &key("db"))
        .unwrap();
    fx.core.close(session);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !fx.core.sessions().is_empty() && std::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    fx.core.reload(Config::load(fx.personal.path(), &[]));
    fx.core.move_server(&key("lab/web"), &key("web")).unwrap();
}
