//! A team folder's saved passwords under the names its entries had before ADR-042: each is found,
//! moved to its new name and never lost, unless another folder may have written it. The names, and
//! when an old one is certain, are `spelaionssh-config`'s tests. The keychain is in memory: the
//! real one is never asked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use spelaionssh_config::{
    Cleared, ConnectionId, FolderContents, FolderRoot, LeftPassword, PasswordRef, ServerFile,
    TreeFolder, open_team_folder, server_password_entry,
};
use spelaionssh_core::secrets::{
    Keychain, KeychainError, ProgramFailure, Programs, ReadSecrets, read_secrets_with,
};
use spelaionssh_core::{Config, ConnectionKey, Core, KnownHosts, Secret};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Writes {
    #[default]
    Kept,
    Refused,
    /// Answers success and keeps something else.
    Garbled,
}

#[derive(Default)]
struct MemoryKeychain {
    entries: Mutex<BTreeMap<String, String>>,
    writes: Mutex<Writes>,
    /// Another program moves this entry to this name just before it is looked at.
    moved_by_another: Mutex<Option<(String, String)>>,
    /// Refuses to delete this one.
    keeps: Mutex<Option<String>>,
}

impl MemoryKeychain {
    fn failed(entry: &str) -> KeychainError {
        KeychainError::Failed {
            entry: entry.into(),
            message: "locked".into(),
        }
    }

    fn put(&self, entry: &str, value: &str) {
        self.entries
            .lock()
            .unwrap()
            .insert(entry.into(), value.into());
    }

    fn all(&self) -> Vec<(String, String)> {
        self.entries.lock().unwrap().clone().into_iter().collect()
    }
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        let mut entries = self.entries.lock().unwrap();
        let mut moved = self.moved_by_another.lock().unwrap();
        if let Some((from, to)) = moved.take_if(|(from, _)| from == entry) {
            let value = entries.remove(&from).unwrap();
            entries.insert(to, value);
        }
        Ok(entries.get(entry).cloned().map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        match *self.writes.lock().unwrap() {
            Writes::Kept => self.put(entry, secret.expose()),
            Writes::Refused => return Err(Self::failed(entry)),
            Writes::Garbled => self.put(entry, "garbled"),
        }
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        if self.keeps.lock().unwrap().as_deref() == Some(entry) {
            return Err(Self::failed(entry));
        }
        self.entries.lock().unwrap().remove(entry);
        Ok(())
    }
}

/// No reference here names a program.
struct NoPrograms;

impl Programs for NoPrograms {
    fn run(&self, program: &str, _: &[&str]) -> Result<Secret, ProgramFailure> {
        panic!("{program} was run")
    }
    fn run_shell(&self, command: &str) -> Result<Secret, ProgramFailure> {
        panic!("{command} was run")
    }
}

const WEB: &str =
    "schema_version = 1\nhost = \"web.lan\"\nuser = \"u\"\npassword = { secret = \"keychain\" }\n";
/// Its password is a named one; its route has a hop and a proxy with their own.
const ROUTED: &str = "schema_version = 1\nhost = \"db.lan\"\nuser = \"u\"\ntunnel = \"bastion\"\n\
                      password = { secret = \"keychain:directory\" }\n";
const BASTION: &str = "schema_version = 1\n\
                       [proxy]\ntype = \"http\"\nhost = \"proxy\"\nport = 3128\nuser = \"u\"\n\
                       password = { secret = \"keychain\" }\n\
                       [[hops]]\nhost = \"bastion\"\nuser = \"u\"\nauth = [\"password\"]\n\
                       password = { secret = \"keychain\" }\n";

/// [`WEB`], as the form gives it.
fn web_file() -> ServerFile {
    ServerFile {
        user: Some("u".into()),
        password: Some(PasswordRef::new("keychain")),
        ..ServerFile::new("web.lan")
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

struct Fixture {
    personal: spelaionssh_testing::Folder,
    base: spelaionssh_testing::Folder,
    keychain: Arc<MemoryKeychain>,
    core: Core,
}

impl Fixture {
    fn new() -> Self {
        let personal = spelaionssh_testing::folder();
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
        Self {
            personal,
            base: spelaionssh_testing::folder(),
            keychain,
            core,
        }
    }

    /// The team folder at `relative`, open and trusted, with these files.
    fn team(&self, relative: &str, files: &[(&str, &str)]) -> FolderRoot {
        let path = self.base.path().join(relative);
        std::fs::create_dir_all(path.join(".spelaion")).unwrap();
        for (file, text) in files {
            write(&path.join(".spelaion"), file, text);
        }
        let root = open_team_folder(self.personal.path(), &path).unwrap();
        self.reload();
        self.core.trust_folder(&root).unwrap();
        self.reload();
        root
    }

    fn load(&self) -> Config {
        let open = spelaionssh_config::open_team_folders(self.personal.path()).unwrap();
        Config::load(self.personal.path(), &open)
    }

    fn reload(&self) {
        self.core.reload(self.load());
    }

    fn read(&self, key: &ConnectionKey) -> ReadSecrets {
        let connection = self.load().resolve(key).unwrap();
        read_secrets_with(
            &connection,
            self.personal.path(),
            &*self.keychain,
            &|_| None,
            &NoPrograms,
        )
        .unwrap()
    }

    /// The server's own password, as a connection reads it.
    fn password(&self, key: &ConnectionKey) -> Option<String> {
        let secret = self.read(key).secrets.server;
        secret.map(|secret| secret.expose().to_owned())
    }

    fn assert_holds(&self, expected: &[(String, &str)]) {
        let mut expected: Vec<(String, String)> = expected
            .iter()
            .map(|(entry, value)| (entry.clone(), (*value).to_owned()))
            .collect();
        expected.sort();
        assert_eq!(self.keychain.all(), expected);
    }
}

fn of(root: &FolderRoot, id: &str) -> ConnectionKey {
    ConnectionKey::in_folder(root.clone(), ConnectionId::new(id))
}

/// The folder in the system's full form, as SpelaionDB writes it.
fn full(root: &FolderRoot) -> PathBuf {
    std::fs::canonicalize(root.as_path()).unwrap()
}

fn new_name(root: &FolderRoot, own: &str) -> String {
    format!("repo:{}//{own}", full(root).display())
}

fn spelaiondbs_old(root: &FolderRoot, own: &str) -> String {
    format!("repo:{}/{own}", full(root).display())
}

fn our_old(root: &FolderRoot, own: &str) -> String {
    format!("repo:{root}/{own}")
}

fn servers_old(key: &ConnectionKey) -> String {
    let root = key.folder.as_ref().unwrap();
    format!("ssh-repo:{root}/{}/password", key.id)
}

const HOP: &str = "tunnel/bastion/1/password";
const PROXY: &str = "tunnel/bastion/proxy/password";

fn exposed(secret: Option<&Secret>) -> Option<&str> {
    secret.map(Secret::expose)
}

#[test]
fn every_kind_of_password_is_found_under_its_old_name_and_moved() {
    for old in [spelaiondbs_old, our_old] {
        let fx = Fixture::new();
        let root = fx.team(
            "a",
            &[
                ("servers/web.toml", WEB),
                ("servers/db.toml", ROUTED),
                ("tunnels/bastion.toml", BASTION),
            ],
        );
        let web = of(&root, "web");
        fx.keychain.put(&old(&root, HOP), "of-hop");
        fx.keychain.put(&old(&root, PROXY), "of-proxy");
        fx.keychain.put(&old(&root, "directory"), "of-directory");
        fx.keychain.put(&servers_old(&web), "of-web");

        // The second time, from where it was moved to.
        for _ in 0..2 {
            let read = fx.read(&of(&root, "db"));
            assert_eq!(exposed(read.secrets.proxy.as_ref()), Some("of-proxy"));
            assert_eq!(exposed(read.secrets.hops[0].as_ref()), Some("of-hop"));
            assert_eq!(exposed(read.secrets.server.as_ref()), Some("of-directory"));
            assert_eq!(read.remember_in, [None, None]);
            assert_eq!(fx.password(&web).as_deref(), Some("of-web"));
            fx.assert_holds(&[
                (new_name(&root, HOP), "of-hop"),
                (new_name(&root, PROXY), "of-proxy"),
                (new_name(&root, "directory"), "of-directory"),
                (server_password_entry(&web), "of-web"),
            ]);
        }
    }
}

#[test]
fn the_new_name_is_read_first_and_an_old_one_is_then_left_alone() {
    let fx = Fixture::new();
    let web = of(&fx.team("a", &[("servers/web.toml", WEB)]), "web");
    fx.keychain.put(&server_password_entry(&web), "now");
    fx.keychain.put(&servers_old(&web), "before");
    assert_eq!(fx.password(&web).as_deref(), Some("now"));
    fx.assert_holds(&[
        (server_password_entry(&web), "now"),
        (servers_old(&web), "before"),
    ]);
}

/// Only there are the two products' old names different.
#[test]
#[cfg(windows)]
fn of_two_old_names_spelaiondbs_is_used() {
    let fx = Fixture::new();
    let root = fx.team("a", &[("servers/db.toml", &ROUTED.replace("tunnel", "#"))]);
    fx.keychain.put(&our_old(&root, "directory"), "ours");
    fx.keychain.put(&spelaiondbs_old(&root, "directory"), "its");
    assert_eq!(fx.password(&of(&root, "db")).as_deref(), Some("its"));
}

#[test]
fn a_password_that_cannot_be_moved_stays_and_is_used_every_time() {
    for writes in [Writes::Refused, Writes::Garbled] {
        let fx = Fixture::new();
        let web = of(&fx.team("a", &[("servers/web.toml", WEB)]), "web");
        fx.keychain.put(&servers_old(&web), "of-web");
        *fx.keychain.writes.lock().unwrap() = writes;
        for _ in 0..2 {
            assert_eq!(fx.password(&web).as_deref(), Some("of-web"));
            fx.assert_holds(&[(servers_old(&web), "of-web")]);
        }
    }
}

#[test]
fn a_password_another_program_has_just_moved_is_found() {
    let fx = Fixture::new();
    let web = of(&fx.team("a", &[("servers/web.toml", WEB)]), "web");
    fx.keychain.put(&servers_old(&web), "of-web");
    *fx.keychain.moved_by_another.lock().unwrap() =
        Some((servers_old(&web), server_password_entry(&web)));
    assert_eq!(fx.password(&web).as_deref(), Some("of-web"));
}

#[test]
fn whether_a_named_password_is_saved_is_said_without_moving_it() {
    let fx = Fixture::new();
    let root = fx.team("a", &[("servers/db.toml", &ROUTED.replace("tunnel", "#"))]);
    let db = of(&root, "db");
    assert_eq!(fx.core.missing_values(&db).unwrap().secrets.len(), 1);
    for old in [spelaiondbs_old, our_old] {
        let old = old(&root, "directory");
        fx.keychain.put(&old, "of-directory");
        assert!(fx.core.missing_values(&db).unwrap().is_empty());
        let listed = fx.core.named_secrets();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].stored, Some(true));
        fx.assert_holds(&[(old.clone(), "of-directory")]);
        // Forgotten, it is under neither.
        fx.keychain.put(&listed[0].secret.entry, "of-directory");
        fx.core
            .forget_named_secret(&listed[0].secret.entry)
            .unwrap();
        fx.assert_holds(&[]);
        assert_eq!(fx.core.named_secrets()[0].stored, Some(false));
    }
}

#[test]
fn an_old_name_the_keychain_keeps_is_a_password_not_forgotten() {
    let fx = Fixture::new();
    let root = fx.team("a", &[("servers/web.toml", WEB)]);
    let web = of(&root, "web");
    fx.keychain.put(&servers_old(&web), "of-web");
    *fx.keychain.keeps.lock().unwrap() = Some(servers_old(&web));
    assert_eq!(fx.core.delete_server(&web).unwrap(), [web]);
}

#[test]
fn a_deleted_server_leaves_no_old_entry_of_its_own() {
    let fx = Fixture::new();
    let root = fx.team(
        "a",
        &[("servers/web.toml", WEB), ("servers/lab/db.toml", WEB)],
    );
    let (web, db) = (of(&root, "web"), of(&root, "lab/db"));
    for key in [&web, &db] {
        fx.keychain.put(&server_password_entry(key), "now");
        fx.keychain.put(&servers_old(key), "before");
    }
    assert!(fx.core.delete_server(&web).unwrap().is_empty());
    fx.assert_holds(&[
        (server_password_entry(&db), "now"),
        (servers_old(&db), "before"),
    ]);
    fx.reload();
    let folder = TreeFolder {
        layer: Some(root),
        path: "lab".into(),
    };
    let shown = FolderContents {
        servers: 1,
        folders: 0,
    };
    fx.core.delete_folder(&folder, shown).unwrap();
    fx.assert_holds(&[]);
}

#[test]
fn a_moved_server_takes_its_old_entry_and_never_the_one_left_where_it_goes() {
    let fx = Fixture::new();
    let root = fx.team(
        "a",
        &[("servers/web.toml", WEB), ("servers/none.toml", WEB)],
    );
    let (web, to) = (of(&root, "web"), of(&root, "lab/web"));
    fx.keychain.put(&servers_old(&web), "of-web");
    fx.keychain.put(&servers_old(&to), "of-another");
    let changed = fx.core.move_server(&web, &to).unwrap();
    assert!(changed.passwords_lost.is_empty() && changed.passwords_left.is_empty());
    fx.assert_holds(&[(server_password_entry(&to), "of-web")]);
    // One with no password is not given the one that was there.
    fx.reload();
    let (none, free) = (of(&root, "none"), of(&root, "lab/none"));
    fx.keychain.put(&servers_old(&free), "of-another");
    fx.core.move_server(&none, &free).unwrap();
    fx.assert_holds(&[(server_password_entry(&to), "of-web")]);
}

/// ADR-040, for a password left under an older name.
#[test]
fn a_new_server_is_not_offered_a_password_left_under_an_old_name() {
    let fx = Fixture::new();
    let root = fx.team("a", &[]);
    let web = of(&root, "web");
    fx.keychain.put(&servers_old(&web), "of-an-earlier-one");
    let created = fx.core.create_server(&web, &web_file()).unwrap();
    assert_eq!(
        created.cleared,
        Cleared {
            agents: false,
            password: LeftPassword::Removed
        }
    );
    fx.assert_holds(&[]);
    fx.reload();
    assert_eq!(fx.password(&web), None);
}

/// Two team folders, one inside the other. On Windows their names never met.
#[cfg(not(windows))]
mod one_inside_the_other {
    use super::*;

    /// `a` with `sub/web`, and `a/sub` with `web`: `ssh-repo:<a>/sub/web/password` was both's.
    fn nested(fx: &Fixture) -> (ConnectionKey, ConnectionKey) {
        let outer = fx.team("a", &[("servers/sub/web.toml", WEB)]);
        let inner = fx.team("a/sub", &[("servers/web.toml", WEB)]);
        let (outer, inner) = (of(&outer, "sub/web"), of(&inner, "web"));
        assert_eq!(servers_old(&outer), servers_old(&inner));
        (outer, inner)
    }

    #[test]
    fn neither_reads_the_others_password_under_the_new_names() {
        let fx = Fixture::new();
        let (outer, inner) = nested(&fx);
        fx.keychain.put(&server_password_entry(&inner), "of-inner");
        assert_eq!(fx.password(&outer), None);
        fx.keychain.put(&server_password_entry(&outer), "of-outer");
        assert_eq!(fx.password(&inner).as_deref(), Some("of-inner"));
        assert_eq!(fx.password(&outer).as_deref(), Some("of-outer"));
    }

    #[test]
    fn an_entry_that_may_be_anothers_is_not_read_moved_or_deleted() {
        let fx = Fixture::new();
        let (outer, inner) = nested(&fx);
        let shared = (servers_old(&outer), "of-one-of-them");
        fx.keychain.put(&shared.0, shared.1);
        for key in [&outer, &inner] {
            let read = fx.read(key);
            assert!(read.secrets.server.is_none(), "{key}");
            // Asked, and "Remember" keeps it under the new name.
            assert_eq!(read.remember_in, [Some(server_password_entry(key))]);
        }
        fx.assert_holds(std::slice::from_ref(&shared));
        // Moved, deleted and put there again, neither touches it nor is given it.
        let to = of(outer.folder.as_ref().unwrap(), "web");
        fx.core.move_server(&outer, &to).unwrap();
        fx.reload();
        fx.core.move_server(&to, &outer).unwrap();
        fx.reload();
        for key in [&outer, &inner] {
            assert!(fx.core.delete_server(key).unwrap().is_empty());
            fx.reload();
            let created = fx.core.create_server(key, &web_file()).unwrap();
            assert_eq!(created.cleared, Cleared::default());
            fx.reload();
            assert_eq!(fx.password(key), None);
        }
        fx.assert_holds(&[shared]);
    }

    #[test]
    fn a_named_password_does_not_reach_the_inner_folders() {
        let fx = Fixture::new();
        let named = WEB.replace("\"keychain\"", "\"keychain:sub/directory\"");
        let outer = fx.team("a", &[("servers/web.toml", &named)]);
        let inner = fx.team("a/sub", &[]);
        fx.keychain.put(&our_old(&inner, "directory"), "of-inner");
        fx.keychain.put(&new_name(&inner, "directory"), "of-inner");
        let web = of(&outer, "web");
        assert_eq!(fx.password(&web), None);
        assert_eq!(fx.core.missing_values(&web).unwrap().secrets.len(), 1);
        let entry = fx.core.named_secrets()[0].secret.entry.clone();
        fx.core.forget_named_secret(&entry).unwrap();
        assert_eq!(fx.keychain.all().len(), 2);
    }

    /// Its disk is not connected, and only SpelaionDB knows it.
    #[test]
    fn a_folder_that_only_spelaiondbs_list_names_keeps_its_entry() {
        let fx = Fixture::new();
        let root = fx.team("a", &[("servers/sub/web.toml", WEB)]);
        let web = of(&root, "sub/web");
        fx.keychain.put(&servers_old(&web), "of-another-or-not");
        write(
            fx.personal.path(),
            "trusted-workspaces.toml",
            &format!("version = 2\ntrusted = [\"{root}/sub\"]\n"),
        );
        assert_eq!(fx.password(&web), None);
        fx.assert_holds(&[(servers_old(&web), "of-another-or-not")]);
        // Its trust revoked there, nothing says it was another's.
        std::fs::remove_file(fx.personal.path().join("trusted-workspaces.toml")).unwrap();
        assert_eq!(fx.password(&web).as_deref(), Some("of-another-or-not"));
    }
}
