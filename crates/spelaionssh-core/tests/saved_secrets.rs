//! A saved password is only used for the server it was saved for: every way a network profile or a
//! server becomes another, through the core with a keychain in memory. The real one is never asked.
//!
//! What a password is sent to is looked at as a connection does it: the files are loaded, the
//! server resolved and its secrets read.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use spelaionssh_config::{
    AGENTS_FILE, ConnectionId, ConnectionImport, FolderRoot, ImportedProfile, ItemKind, LayerError,
    LeftPassword, PasswordPlace, PasswordRef, ProfileFile, ServerFile, open_team_folder,
    open_team_folders, parse_profile, personal_profile_on_disk, server_password_entry,
};
use spelaionssh_core::agents::{AuditLog, CommandLimits, FileLimits};
use spelaionssh_core::approval::Withdrawal;
use spelaionssh_core::saved_secrets::{ProfileChangeError, ProfileSaved, ServerSaveError};
use spelaionssh_core::secrets::{Keychain, KeychainError, read_secrets};
use spelaionssh_core::transfer::{Cost, ImportOutcome, export, import};
use spelaionssh_core::{
    Config, ConnectionKey, Core, CoreEvent, KnownHosts, NonInteractive, Secret, SessionState,
    TerminalSize,
};
use spelaionssh_store::AuditEntry;
use tokio::io::AsyncReadExt;

const OWN: &str = "password = { secret = \"keychain\" }\n";
const PASS: &str = "correct horse battery staple";
const COST: Cost = Cost {
    memory_kib: 19 * 1024,
    iterations: 1,
    lanes: 1,
};

type Meanwhile = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct MemoryKeychain {
    entries: Mutex<BTreeMap<String, String>>,
    absent: Mutex<bool>,
    /// Does not delete this one.
    keeps: Mutex<Option<String>>,
    /// Takes no value.
    takes_none: Mutex<bool>,
    /// What happens while it is asked to delete: the person may take their time to answer it.
    on_delete: Mutex<Option<Meanwhile>>,
    /// Does not say what this one holds.
    hides: Mutex<Option<String>>,
    /// What happens while it is asked for one.
    on_get: Mutex<Option<Meanwhile>>,
    /// Takes this many values and no more.
    takes: Mutex<Option<usize>>,
    /// Then it deletes none either.
    locks: Mutex<bool>,
}

fn failed(entry: &str) -> KeychainError {
    KeychainError::Failed {
        entry: entry.into(),
        message: "locked".into(),
    }
}

impl Keychain for MemoryKeychain {
    fn available(&self) -> bool {
        !*self.absent.lock().unwrap()
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        assert!(self.available(), "asked with no keychain");
        let meanwhile = self.on_get.lock().unwrap().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        if self.hides.lock().unwrap().as_deref() == Some(entry) {
            return Err(failed(entry));
        }
        let entries = self.entries.lock().unwrap();
        Ok(entries.get(entry).cloned().map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        if *self.takes_none.lock().unwrap() {
            return Err(failed(entry));
        }
        if let Some(left) = &mut *self.takes.lock().unwrap() {
            *left = left.checked_sub(1).ok_or_else(|| failed(entry))?;
        }
        let mut entries = self.entries.lock().unwrap();
        entries.insert(entry.into(), secret.expose().into());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        let meanwhile = self.on_delete.lock().unwrap().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        if self.keeps.lock().unwrap().as_deref() == Some(entry)
            || (*self.locks.lock().unwrap() && *self.takes.lock().unwrap() == Some(0))
        {
            return Err(failed(entry));
        }
        self.entries.lock().unwrap().remove(entry);
        Ok(())
    }
}

fn hop(host: &str, rest: &str) -> String {
    format!("[[hops]]\nhost = \"{host}\"\nuser = \"u\"\nauth = [\"password\"]\n{rest}")
}

fn proxy(kind: &str, host: &str, port: u16, user: &str) -> String {
    format!(
        "[proxy]\ntype = \"{kind}\"\nhost = \"{host}\"\nport = {port}\nuser = \"{user}\"\n{OWN}"
    )
}

fn profile(parts: &[String]) -> ProfileFile {
    let text = format!("schema_version = 1\n{}", parts.concat());
    parse_profile(Path::new("jump.toml"), &text).unwrap()
}

fn at_hop(number: usize) -> String {
    format!("~/tunnel/jump/{number}/password")
}

const THROUGH_JUMP: &str =
    "schema_version = 1\nhost = \"web.lan\"\nuser = \"u\"\ntunnel = \"jump\"\n";
const AT_PROXY: &str = "~/tunnel/jump/proxy/password";

fn put(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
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
            keychain,
            core,
        }
    }

    /// With the profile `jump`, and at each place that reads its entry the password of its server.
    fn with_profile(parts: &[String]) -> Self {
        let fx = Self::new();
        fx.core.save_profile("jump", None, &profile(parts)).unwrap();
        fx.save_passwords();
        fx
    }

    fn save_passwords(&self) {
        for (entry, server) in self.reads() {
            self.hold(&entry, &server);
        }
    }

    fn hold(&self, entry: &str, value: &str) {
        let mut entries = self.keychain.entries.lock().unwrap();
        entries.insert(entry.into(), value.into());
    }

    fn holds(&self) -> BTreeMap<String, String> {
        self.keychain.entries.lock().unwrap().clone()
    }

    fn now(&self) -> Option<ProfileFile> {
        personal_profile_on_disk(self.personal.path(), "jump").unwrap()
    }

    fn save(&self, parts: &[String]) -> Result<ProfileSaved, ProfileChangeError> {
        self.core
            .save_profile("jump", self.now().as_ref(), &profile(parts))
    }

    /// The entry each place of `jump` reads, and who its password would be sent to.
    fn reads(&self) -> Vec<(String, String)> {
        let Some(profile) = self.now() else {
            return Vec::new();
        };
        let own = Some(PasswordRef::new("keychain"));
        let way = profile.way_as_written();
        let proxy = way.proxy.iter().filter(|proxy| proxy.password == own);
        let hops = way.hops.iter().enumerate();
        proxy
            .map(|proxy| {
                let who = format!("{:?} {} {}", proxy.kind, proxy.host, proxy.port);
                (AT_PROXY.to_owned(), format!("{who} {:?}", proxy.user))
            })
            .chain(hops.filter(|(_, hop)| hop.password == own).map(|(n, hop)| {
                let port = hop.port.unwrap_or(22);
                (at_hop(n + 1), format!("{} {} {port}", hop.user, hop.host))
            }))
            .collect()
    }

    /// Of every password a connection through `jump` would send, that it is of who it is sent to.
    fn assert_none_is_anothers(&self) {
        let holds = self.holds();
        for (entry, server) in self.reads() {
            if let Some(password) = holds.get(&entry) {
                assert_eq!(password, &server, "at {entry}");
            }
        }
    }

    fn load(&self) -> Config {
        let open = open_team_folders(self.personal.path()).unwrap();
        Config::load(self.personal.path(), &open)
    }

    fn reload(&self) {
        self.core.reload(self.load());
    }

    /// The password a connection to `key` would send to it.
    fn sends(&self, key: &ConnectionKey) -> Option<String> {
        let connection = self.load().resolve(key).unwrap();
        let read = read_secrets(&connection, self.personal.path(), &*self.keychain).unwrap();
        read.secrets.server.map(|secret| secret.expose().to_owned())
    }

    fn server(
        &self,
        key: &ConnectionKey,
        change: impl FnOnce(&mut ServerFile),
    ) -> Result<LeftPassword, ServerSaveError> {
        self.reload();
        let mut server = self.load().server(key).unwrap().clone();
        change(&mut server);
        let saved = self.core.save_server(key, &server);
        self.reload();
        saved
    }
}

#[test]
fn a_hop_that_is_another_server_does_not_get_the_password_of_the_one_before() {
    for now in [
        hop("other", OWN),
        hop("a", &format!("port = 2222\n{OWN}")),
        hop("a", OWN).replace("\"u\"", "\"root\""),
    ] {
        let fx = Fixture::with_profile(&[hop("a", OWN), hop("b", OWN)]);
        let left = fx.save(&[now, hop("b", OWN)]).unwrap();
        fx.assert_none_is_anothers();
        assert_eq!(left, ProfileSaved::default());
        assert_eq!(fx.holds().into_keys().collect::<Vec<_>>(), [at_hop(2)]);
    }
}

#[test]
fn a_proxy_that_is_another_does_not_get_the_password_of_the_one_before() {
    for now in [
        proxy("socks5", "p", 8080, "u"),
        proxy("http", "q", 8080, "u"),
        proxy("http", "p", 8081, "u"),
        proxy("http", "p", 8080, "v"),
    ] {
        let fx = Fixture::with_profile(&[proxy("http", "p", 8080, "u"), hop("a", OWN)]);
        fx.save(&[now, hop("a", OWN)]).unwrap();
        fx.assert_none_is_anothers();
        assert_eq!(fx.holds().into_keys().collect::<Vec<_>>(), [at_hop(1)]);
    }
}

#[test]
fn a_change_that_is_not_of_a_server_keeps_its_password() {
    let fx = Fixture::with_profile(&[hop("a", OWN)]);
    let before = fx.holds();
    fx.save(&[hop(
        "a",
        &format!("port = 22\nidentity_file = \"~/k\"\n{OWN}"),
    )])
    .unwrap();
    assert_eq!(fx.holds(), before);
    assert_eq!(before.len(), 1);
}

#[test]
fn a_password_goes_with_its_hop() {
    let (a, b, c) = (hop("a", OWN), hop("b", OWN), hop("c", OWN));
    let was = [a.clone(), b.clone(), c.clone()];
    for now in [
        vec![b.clone(), a.clone(), c.clone()],
        vec![c.clone(), a.clone(), b.clone()],
        vec![b.clone(), c.clone()],
        vec![hop("new", OWN), a.clone(), b.clone(), c.clone()],
        vec![proxy("http", "p", 8080, "u"), c, b, a],
    ] {
        let fx = Fixture::with_profile(&was);
        fx.save(&now).unwrap();
        fx.assert_none_is_anothers();
        // Every server that was there still has its own; what is new has none.
        let holds = fx.holds();
        let without = |server: &str| server.contains(" new ") || server.contains(" p ");
        for (entry, server) in fx.reads() {
            assert_eq!(
                holds.contains_key(&entry),
                !without(&server),
                "{entry} {server}"
            );
        }
        assert_eq!(
            holds.len(),
            now.len() - fx.reads().iter().filter(|(_, s)| without(s)).count()
        );
    }
}

#[test]
fn a_password_that_does_not_go_with_its_hop_is_asked_again_and_said() {
    use PasswordPlace::Hop;
    let changed = [hop("b", OWN), hop("a", OWN)];
    let fx = Fixture::with_profile(&[hop("a", OWN), hop("b", OWN)]);
    *fx.keychain.takes_none.lock().unwrap() = true;
    let saved = fx.save(&changed).unwrap();
    assert_eq!(saved.passwords_lost, [Hop(0), Hop(1)]);
    assert_eq!(fx.holds(), BTreeMap::new());

    // It does not say what one of them holds: the other goes.
    let fx = Fixture::with_profile(&[hop("a", OWN), hop("b", OWN), hop("c", OWN)]);
    *fx.keychain.hides.lock().unwrap() = Some(at_hop(1));
    let shifted = [hop("x", OWN), hop("a", OWN), hop("b", OWN)];
    let saved = fx.save(&shifted).unwrap();
    assert_eq!(saved.passwords_lost, [Hop(1)]);
    assert_eq!(fx.holds().into_keys().collect::<Vec<_>>(), [at_hop(3)]);
    fx.assert_none_is_anothers();

    // None was saved: there is nothing to say.
    let fx = Fixture::with_profile(&[hop("a", OWN), hop("b", OWN)]);
    fx.keychain.entries.lock().unwrap().clear();
    assert_eq!(fx.save(&changed).unwrap(), ProfileSaved::default());
}

#[test]
fn a_place_that_reads_its_entry_again_starts_with_none() {
    // The file was changed by hand meanwhile, or by an earlier version: something is there.
    let fx = Fixture::with_profile(&[hop("a", "")]);
    fx.hold(&at_hop(1), "of who knows");
    fx.save(&[hop("a", OWN)]).unwrap();
    assert_eq!(fx.holds(), BTreeMap::new());
}

#[test]
fn a_named_entry_is_the_persons_and_stays() {
    let named = "password = { secret = \"keychain:shared\" }\n";
    let fx = Fixture::with_profile(&[hop("a", named)]);
    fx.hold("shared", "theirs");
    fx.save(&[hop("b", named)]).unwrap();
    fx.core.delete_profile("jump").unwrap();
    assert_eq!(fx.holds().into_keys().collect::<Vec<_>>(), ["shared"]);
}

#[test]
fn a_deleted_profile_leaves_no_password_and_a_new_one_starts_with_none() {
    let was = [proxy("http", "p", 8080, "u"), hop("a", OWN), hop("b", OWN)];
    let fx = Fixture::with_profile(&was);
    assert_eq!(fx.holds().len(), 3);
    assert_eq!(
        fx.core.delete_profile("jump").unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(fx.holds(), BTreeMap::new());

    // Deleted by another program, or by an earlier version: they are still there.
    for entry in [AT_PROXY, &at_hop(1), &at_hop(2)] {
        fx.hold(entry, "of who knows");
    }
    fx.save(&was).unwrap();
    assert_eq!(fx.holds(), BTreeMap::new());
}

#[test]
fn a_deleted_profile_says_which_password_may_remain_and_a_new_one_never_uses_it() {
    let fx = Fixture::with_profile(&[hop("a", OWN), hop("b", OWN)]);
    *fx.keychain.keeps.lock().unwrap() = Some(at_hop(2));
    assert_eq!(fx.core.delete_profile("jump").unwrap(), [at_hop(2)]);
    assert!(fx.now().is_none());
    let error = fx.save(&[hop("x", OWN), hop("y", OWN)]).unwrap_err();
    assert!(
        matches!(
            &error,
            ProfileChangeError::PasswordLeft {
                place: PasswordPlace::Hop(1),
                ..
            }
        ),
        "{error}"
    );
    assert!(fx.now().is_none(), "it was written");
}

#[test]
fn a_profile_a_server_goes_through_is_not_deleted_nor_are_its_passwords() {
    let fx = Fixture::with_profile(&[hop("a", OWN)]);
    put(fx.personal.path(), "servers/web.toml", THROUGH_JUMP);
    fx.reload();
    fx.core.delete_profile("jump").unwrap_err();
    assert!(fx.now().is_some());
    assert_eq!(fx.holds().len(), 1);
}

#[test]
fn with_a_password_the_keychain_keeps_nothing_is_saved_and_all_are_as_they_were() {
    let fx = Fixture::with_profile(&[hop("a", OWN), hop("b", OWN), hop("c", OWN)]);
    let (file, holds) = (fx.now(), fx.holds());
    *fx.keychain.keeps.lock().unwrap() = Some(at_hop(2));
    let now = [hop("x", OWN), hop("y", OWN), hop("c", OWN)];
    let error = fx.save(&now).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("hop 2 of the network profile `jump`"),
        "{error}"
    );
    assert_eq!(fx.now(), file);
    assert_eq!(fx.holds(), holds);
}

#[test]
fn with_no_keychain_no_server_is_changed_that_reads_it() {
    let fx = Fixture::with_profile(&[hop("a", OWN)]);
    *fx.keychain.absent.lock().unwrap() = true;
    let file = fx.now();
    let error = fx.save(&[hop("b", OWN)]).unwrap_err();
    assert!(matches!(
        error,
        ProfileChangeError::PasswordLeft {
            source: KeychainError::Unavailable,
            ..
        }
    ));
    assert_eq!(fx.now(), file);
    // The way out is to read it no more, and what may remain is told.
    let left = fx.save(&[hop("b", "")]).unwrap().passwords_left;
    assert_eq!(left, [at_hop(1)]);
    fx.assert_none_is_anothers();
}

#[test]
fn a_file_that_changes_while_the_keychain_is_asked_is_not_written_over() {
    let fx = Fixture::with_profile(&[hop("a", OWN)]);
    let path = fx.personal.path().join("tunnels/jump.toml");
    let text = format!("schema_version = 1\n{}", hop("third", OWN));
    *fx.keychain.on_delete.lock().unwrap() =
        Some(Box::new(move || std::fs::write(path, text).unwrap()));
    let error = fx.save(&[hop("b", OWN)]).unwrap_err();
    assert!(
        matches!(error, ProfileChangeError::Changed { .. }),
        "{error}"
    );
    // Its own: and what was taken is not put back, for it would be sent there.
    assert_eq!(fx.now(), Some(profile(&[hop("third", OWN)])));
    assert_eq!(fx.holds(), BTreeMap::new());
}

#[test]
fn what_was_read_before_another_change_is_not_saved_over_it() {
    let fx = Fixture::with_profile(&[hop("a", OWN)]);
    let read = fx.now();
    fx.save(&[hop("b", OWN)]).unwrap();
    fx.save_passwords();
    let holds = fx.holds();
    let error = fx
        .core
        .save_profile("jump", read.as_ref(), &profile(&[hop("a", OWN)]))
        .unwrap_err();
    assert!(
        matches!(error, ProfileChangeError::Changed { .. }),
        "{error}"
    );
    let error = fx
        .core
        .save_profile("jump", None, &profile(&[hop("a", OWN)]))
        .unwrap_err();
    assert!(
        matches!(error, ProfileChangeError::Exists { .. }),
        "{error}"
    );
    assert_eq!(fx.now(), Some(profile(&[hop("b", OWN)])));
    assert_eq!(fx.holds(), holds);
}

/// Where the disk takes both for one, a new `JUMP` is not `jump` with other servers.
#[test]
fn a_new_profile_is_not_written_over_one_with_other_capitals() {
    let fx = Fixture::with_profile(&[hop("a", OWN)]);
    if !fx.personal.path().join("tunnels/JUMP.toml").exists() {
        return;
    }
    let error = fx
        .core
        .save_profile("JUMP", None, &profile(&[hop("b", OWN)]))
        .unwrap_err();
    assert!(
        matches!(error, ProfileChangeError::Exists { .. }),
        "{error}"
    );
    assert_eq!(fx.now(), Some(profile(&[hop("a", OWN)])));
}

#[test]
fn a_profile_that_is_refused_keeps_its_passwords() {
    let fx = Fixture::with_profile(&[proxy("http", "p", 8080, "u")]);
    let (file, holds) = (fx.now(), fx.holds());
    let mut now = profile(&[proxy("http", "p", 8080, "u")]);
    let mut way = now.way_as_written();
    way.proxy.as_mut().unwrap().port = 0;
    now.set_way(way);
    let error = fx
        .core
        .save_profile("jump", file.as_ref(), &now)
        .unwrap_err();
    assert!(matches!(error, ProfileChangeError::Profile(_)), "{error}");
    assert_eq!(fx.now(), file);
    assert_eq!(fx.holds(), holds);
}

fn import_of(name: &str, parts: &[String]) -> ConnectionImport {
    ConnectionImport {
        servers: Vec::new(),
        profiles: vec![ImportedProfile {
            name: name.into(),
            profile: profile(parts),
        }],
        notes: Vec::new(),
    }
}

#[test]
fn an_imported_profile_starts_with_no_password_or_asks_for_its_own() {
    let found = import_of("jump", &[proxy("http", "p", 8080, "u"), hop("a", OWN)]);
    let fx = Fixture::new();
    fx.hold(AT_PROXY, "of who knows");
    fx.hold(&at_hop(1), "of who knows");
    let done = fx.core.import_connections(&found);
    assert_eq!(done.written.len(), 1);
    assert_eq!(done.passwords_left, Vec::<String>::new());
    assert_eq!(fx.holds(), BTreeMap::new());
    assert_eq!(fx.reads().len(), 2);

    // One that is not removed is told, and nothing reads it: its place asks.
    for absent in [false, true] {
        let fx = Fixture::new();
        fx.hold(AT_PROXY, "of who knows");
        *fx.keychain.keeps.lock().unwrap() = Some(AT_PROXY.into());
        *fx.keychain.absent.lock().unwrap() = absent;
        let done = fx.core.import_connections(&found);
        assert_eq!(done.written.len(), 1);
        let (left, reads) = match absent {
            true => (vec![AT_PROXY.to_owned(), at_hop(1)], vec![]),
            false => (vec![AT_PROXY.to_owned()], vec![at_hop(1)]),
        };
        assert_eq!(done.passwords_left, left);
        let read: Vec<String> = fx.reads().into_iter().map(|(entry, _)| entry).collect();
        assert_eq!(read, reads);
    }
}

/// The person's encrypted file of `fx`, with a server that goes through its profile, and no password.
fn exported(fx: &Fixture) -> Vec<u8> {
    fx.keychain.entries.lock().unwrap().clear();
    exported_whole(fx)
}

/// The same, with the passwords its keychain has.
fn exported_whole(fx: &Fixture) -> Vec<u8> {
    put(fx.personal.path(), "servers/web.toml", THROUGH_JUMP);
    let pass = Secret::new(PASS);
    let config = fx.load();
    export(&config, &*fx.keychain, &[], &pass, &pass, COST)
        .unwrap()
        .0
}

#[test]
fn a_profile_an_encrypted_file_replaces_leaves_no_password() {
    let file = exported(&Fixture::with_profile(&[hop("x", OWN)]));
    let fx = Fixture::with_profile(&[proxy("http", "p", 8080, "u"), hop("a", OWN), hop("b", OWN)]);
    assert_eq!(fx.holds().len(), 3);
    let replace = [(ItemKind::Profile, "jump".to_owned())];
    let report = import(
        &file,
        &Secret::new(PASS),
        fx.personal.path(),
        &*fx.keychain,
        &replace,
    )
    .unwrap();
    let profile_item = report.iter().find(|item| item.name == "jump").unwrap();
    assert_eq!(profile_item.outcome, ImportOutcome::Replaced);
    assert_eq!(fx.now(), Some(profile(&[hop("x", OWN)])));
    assert_eq!(fx.holds(), BTreeMap::new());
}

/// Imports `file` over the profile `jump` of `fx`; how that went, and what may remain.
fn import_over(fx: &Fixture, file: &[u8]) -> (ImportOutcome, Vec<String>) {
    let replace = [(ItemKind::Profile, "jump".to_owned())];
    let pass = Secret::new(PASS);
    let report = import(file, &pass, fx.personal.path(), &*fx.keychain, &replace).unwrap();
    let item = report.into_iter().find(|item| item.name == "jump").unwrap();
    (item.outcome, item.passwords_left)
}

/// It is undone; and where the keychain does not take what it had, it is emptied or told.
#[test]
fn an_encrypted_file_that_fails_halfway_leaves_no_password_of_its_own_or_says_where() {
    let (theirs, mine) = (
        [hop("x", OWN), hop("y", OWN)],
        [hop("a", OWN), hop("b", OWN)],
    );
    let file = exported_whole(&Fixture::with_profile(&theirs));
    let fx = Fixture::with_profile(&mine);
    assert_eq!(import_over(&fx, &file).0, ImportOutcome::Replaced);
    assert_eq!(fx.now(), Some(profile(&theirs)));
    assert_eq!(fx.holds().len(), 2);
    fx.assert_none_is_anothers();

    let failed_with = |takes, locks| {
        let fx = Fixture::with_profile(&mine);
        *fx.keychain.takes.lock().unwrap() = Some(takes);
        *fx.keychain.locks.lock().unwrap() = locks;
        let ImportOutcome::Failed {
            why,
            passwords_left,
        } = import_over(&fx, &file).0
        else {
            panic!("imported");
        };
        assert_eq!(fx.now(), Some(profile(&mine)));
        // No password is in what is said.
        assert!(!why.contains("u x 22"), "{why}");
        (fx, passwords_left)
    };
    // Nothing was changed, and nothing is said to remain.
    for locks in [false, true] {
        let (fx, left) = failed_with(0, locks);
        assert_eq!(fx.holds().len(), 2);
        fx.assert_none_is_anothers();
        assert_eq!(left, Vec::<String>::new());
    }
    // The first was changed, and does not go back: it is asked.
    let (fx, left) = failed_with(1, false);
    assert_eq!(fx.holds().into_keys().collect::<Vec<_>>(), [at_hop(2)]);
    fx.assert_none_is_anothers();
    assert_eq!(left, Vec::<String>::new());
    // Nor can it be deleted: it is named.
    assert_eq!(failed_with(1, true).1, [at_hop(1)]);
}

#[test]
fn what_an_encrypted_file_leaves_unused_is_told_and_does_not_stop_it() {
    let file = exported(&Fixture::with_profile(&[hop("x", "")]));
    let fx = Fixture::with_profile(&[hop("a", OWN)]);
    *fx.keychain.absent.lock().unwrap() = true;
    let left = vec![at_hop(1)];
    assert_eq!(import_over(&fx, &file), (ImportOutcome::Replaced, left));
    assert_eq!(fx.now(), Some(profile(&[hop("x", "")])));

    // A server too.
    let text = "schema_version = 1\nhost = \"other.lan\"\nuser = \"u\"\n";
    let from = Fixture::new();
    put(from.personal.path(), "servers/web.toml", text);
    let pass = Secret::new(PASS);
    let (config, keychain) = (from.load(), &*from.keychain);
    let file = export(&config, keychain, &[], &pass, &pass, COST)
        .unwrap()
        .0;
    let replace = [(ItemKind::Server, "web".to_owned())];
    for keeps in [false, true] {
        let (fx, key) = with_server();
        let entry = server_password_entry(&key);
        *fx.keychain.keeps.lock().unwrap() = keeps.then(|| entry.clone());
        let report = import(&file, &pass, fx.personal.path(), &*fx.keychain, &replace).unwrap();
        assert_eq!(report[0].outcome, ImportOutcome::Replaced);
        assert_eq!(report[0].passwords_left.contains(&entry), keeps);
        assert_eq!(fx.holds().contains_key(&entry), keeps);
        assert_eq!(fx.sends(&key), None);
    }
}

const WEB: &str = "schema_version = 1\nhost = \"web.lan\"\nuser = \"u\"\nauth = [\"password\"]\n\
                   password = { secret = \"keychain\" }\n";

fn with_server() -> (Fixture, ConnectionKey) {
    let fx = Fixture::new();
    put(fx.personal.path(), "servers/web.toml", WEB);
    let key = mine("web");
    fx.hold(&server_password_entry(&key), "web's");
    assert_eq!(fx.sends(&key).as_deref(), Some("web's"));
    (fx, key)
}

#[test]
fn a_server_that_is_another_does_not_get_the_password_of_the_one_before() {
    type Change = fn(&mut ServerFile);
    let changes: [Change; 3] = [
        |server| server.host = "other.lan".into(),
        |server| server.port = Some(2222),
        |server| server.user = Some("root".into()),
    ];
    for change in changes {
        let (fx, key) = with_server();
        assert_eq!(fx.server(&key, change).unwrap(), LeftPassword::Removed);
        assert_eq!(fx.sends(&key), None);
        assert_eq!(fx.holds(), BTreeMap::new());
    }
    let (fx, key) = with_server();
    let same = fx.server(&key, |server| {
        server.port = Some(22);
        server.name = Some("Web".into());
    });
    assert_eq!(same.unwrap(), LeftPassword::None);
    assert_eq!(fx.sends(&key).as_deref(), Some("web's"));
}

#[test]
fn a_server_that_changes_while_the_keychain_is_asked_is_not_written_over() {
    let (fx, key) = with_server();
    let path = fx.personal.path().join("servers/web.toml");
    let third = WEB.replace("web.lan", "third.lan");
    let text = third.clone();
    *fx.keychain.on_delete.lock().unwrap() =
        Some(Box::new(move || std::fs::write(path, text).unwrap()));
    let saved = fx.server(&key, |server| server.host = "other.lan".into());
    assert!(matches!(saved, Err(ServerSaveError::Changed { .. })));
    let now = std::fs::read_to_string(fx.personal.path().join("servers/web.toml")).unwrap();
    assert_eq!(now, third);
    assert_eq!(fx.sends(&key), None);
}

/// Whether it is another server depends on a file that does not load: its password is not lost, nor
/// given to whoever it may be. What does not say who it is can be changed.
#[test]
fn a_server_below_a_folder_file_that_does_not_load_keeps_its_password() {
    let fx = Fixture::new();
    let folder = "servers/lab/_folder.toml";
    put(
        fx.personal.path(),
        folder,
        "schema_version = 1\nuser = \"u\"\n",
    );
    let text = "schema_version = 1\nhost = \"web.lan\"\npassword = { secret = \"keychain\" }\n";
    put(fx.personal.path(), "servers/lab/web.toml", text);
    let key = mine("lab/web");
    let entry = server_password_entry(&key);
    fx.hold(&entry, "web's");
    put(fx.personal.path(), folder, "schema_version = 1\nuser = ");

    let renamed = fx.server(&key, |server| server.name = Some("Web".into()));
    assert_eq!(renamed.unwrap(), LeftPassword::None);
    assert_eq!(fx.holds()[&entry], "web's");
    let changes: [fn(&mut ServerFile); 3] = [
        |server| server.host = "other.lan".into(),
        |server| server.user = Some("root".into()),
        |server| server.password = None,
    ];
    for change in changes {
        let refused = fx.server(&key, change);
        assert!(matches!(refused, Err(ServerSaveError::Unknown { .. })));
        assert_eq!(fx.holds()[&entry], "web's");
    }
    let now = fx.load().server(&key).unwrap().clone();
    assert_eq!((now.host.as_str(), now.user), ("web.lan", None));
    assert_eq!(now.name.as_deref(), Some("Web"));
}

/// What a server takes from the folders above it is part of who it is.
#[test]
fn a_server_is_compared_with_what_it_takes_from_its_folders() {
    let fx = Fixture::new();
    put(
        fx.personal.path(),
        "servers/lab/_folder.toml",
        "schema_version = 1\nuser = \"admin\"\nport = 2222\npassword = { secret = \"keychain\" }\n",
    );
    put(
        fx.personal.path(),
        "servers/lab/web.toml",
        "schema_version = 1\nhost = \"web.lan\"\n",
    );
    let key = mine("lab/web");
    let entry = server_password_entry(&key);
    fx.hold(&entry, "web's");
    // The same, said by itself.
    let same = fx.server(&key, |server| {
        server.user = Some("admin".into());
        server.port = Some(2222);
    });
    assert_eq!(same.unwrap(), LeftPassword::None);
    assert_eq!(fx.holds().len(), 1);
    // Another, with its password still the folder's to say.
    let other = fx.server(&key, |server| server.host = "other.lan".into());
    assert_eq!(other.unwrap(), LeftPassword::Removed);
    assert_eq!(fx.holds(), BTreeMap::new());
}

#[test]
fn a_server_whose_password_the_keychain_keeps_is_not_changed() {
    let (fx, key) = with_server();
    *fx.keychain.keeps.lock().unwrap() = Some(server_password_entry(&key));
    let error = fx
        .server(&key, |server| server.host = "other.lan".into())
        .unwrap_err();
    assert!(
        matches!(error, ServerSaveError::PasswordLeft { .. }),
        "{error}"
    );
    assert_eq!(fx.load().server(&key).unwrap().host, "web.lan");
    assert_eq!(fx.sends(&key).as_deref(), Some("web's"));

    // Asked each time, it can be another: and what may remain is told.
    let left = fx.server(&key, |server| {
        server.host = "other.lan".into();
        server.password = None;
    });
    assert_eq!(left.unwrap(), LeftPassword::MayRemain);
    assert_eq!(fx.load().server(&key).unwrap().host, "other.lan");
}

#[test]
fn a_server_that_is_refused_keeps_its_password() {
    let (fx, key) = with_server();
    let error = fx
        .server(&key, |server| server.host = String::new())
        .unwrap_err();
    assert!(
        matches!(error, ServerSaveError::Layer(LayerError::Save(_))),
        "{error}"
    );
    assert_eq!(fx.sends(&key).as_deref(), Some("web's"));
}

/// A team folder's entries had other names (ADR-042): the password is not found by one either.
#[test]
fn a_team_server_that_is_another_loses_the_password_under_the_older_names_too() {
    let fx = Fixture::new();
    let team = spelaionssh_testing::folder();
    put(team.path(), ".spelaion/servers/web.toml", WEB);
    let root: FolderRoot = open_team_folder(fx.personal.path(), team.path()).unwrap();
    fx.reload();
    fx.core.trust_folder(&root).unwrap();
    let key = ConnectionKey {
        folder: Some(root),
        id: ConnectionId::new("web"),
    };
    let old = spelaionssh_config::old_entries(fx.personal.path(), &server_password_entry(&key));
    assert!(!old.is_empty());
    for entry in &old {
        fx.hold(entry, "web's");
    }
    assert_eq!(fx.sends(&key).as_deref(), Some("web's"));
    // Under both, and an older one the keychain keeps: nothing is changed, and it is still there.
    for entry in &old {
        fx.hold(entry, "web's");
    }
    let holds = fx.holds();
    *fx.keychain.keeps.lock().unwrap() = Some(old[0].clone());
    let kept = fx.server(&key, |server| server.host = "other.lan".into());
    assert!(matches!(kept, Err(ServerSaveError::PasswordLeft { .. })));
    assert_eq!(fx.holds(), holds);
    *fx.keychain.keeps.lock().unwrap() = None;
    let saved = fx.server(&key, |server| server.host = "other.lan".into());
    assert_eq!(saved.unwrap(), LeftPassword::Removed);
    assert_eq!(fx.sends(&key), None);
    assert_eq!(fx.holds(), BTreeMap::new());
}

/// What an HTTP proxy hears: the user and password of each connection, as they are sent.
struct Proxy {
    port: u16,
    heard: Arc<Mutex<Vec<String>>>,
}

impl Proxy {
    /// One that hangs up on whoever greets it.
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hears = heard.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut said = Vec::new();
                while !said.ends_with(b"\r\n\r\n") {
                    match socket.read_u8().await {
                        Ok(byte) => said.push(byte),
                        Err(_) => break,
                    }
                }
                hears.lock().unwrap().push(String::from_utf8(said).unwrap());
            }
        });
        Self { port, heard }
    }

    /// Whether anyone sent it `u` and the password that was saved.
    fn got_the_saved_one(&self) -> bool {
        // `u:saved`, in base64.
        let heard = self.heard.lock().unwrap();
        heard.iter().any(|said| said.contains("Basic dTpzYXZlZA=="))
    }
}

struct NoAudit;

#[async_trait]
impl AuditLog for NoAudit {
    async fn append(&self, _entry: AuditEntry) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
enum Opens {
    Session,
    AgentsCommand,
    AgentsFiles,
}

/// Whether the password saved for the proxy of `web` is sent when `opens` is, and the profile's
/// files are changed by `meanwhile` while the keychain is asked for it.
async fn sends_the_proxys(opens: Opens, meanwhile: Option<&str>) -> bool {
    let listens = Proxy::start().await;
    let parts = |user: &str| [proxy("http", "127.0.0.1", listens.port, user)];
    let fx = Fixture::with_profile(&parts("u"));
    fx.hold(AT_PROXY, "saved");
    put(fx.personal.path(), "servers/web.toml", THROUGH_JUMP);
    put(
        fx.personal.path(),
        AGENTS_FILE,
        "schema_version = 1\n\n[[access]]\nserver = \"web\"\nrun_commands = true\nread_files = true\n",
    );
    fx.reload();
    if let Some(user) = meanwhile {
        let path = fx.personal.path().join("tunnels/jump.toml");
        let text = format!("schema_version = 1\n{}", parts(user).concat());
        *fx.keychain.on_get.lock().unwrap() =
            Some(Box::new(move || std::fs::write(path, text).unwrap()));
    }
    let web = mine("web");
    match opens {
        Opens::Session => {
            let mut events = fx.core.subscribe();
            let size = TerminalSize { cols: 80, rows: 24 };
            let person = Arc::new(NonInteractive);
            let session = fx.core.open(&web, size, person).await.unwrap();
            let over = async {
                loop {
                    if let CoreEvent::SessionChanged { session: id, state } =
                        events.recv().await.unwrap()
                        && id == session
                        && matches!(state, SessionState::Failed { .. })
                    {
                        break;
                    }
                }
            };
            tokio::time::timeout(Duration::from_secs(20), over)
                .await
                .unwrap();
        }
        Opens::AgentsCommand => {
            let limits = CommandLimits::default();
            let ran =
                fx.core
                    .agent_run_command(&NoAudit, "a", web, "id", limits, Withdrawal::never());
            assert!(ran.await.is_err());
        }
        Opens::AgentsFiles => {
            let limits = FileLimits::default();
            let listed = fx
                .core
                .agent_list_directory(&NoAudit, "a", web, "/", limits);
            assert!(listed.await.is_err());
        }
    }
    listens.got_the_saved_one()
}

/// Sessions and agents, each by its own way to the keychain.
#[tokio::test]
async fn nobody_connects_with_the_password_of_a_server_that_is_another_by_then() {
    for opens in [Opens::Session, Opens::AgentsCommand, Opens::AgentsFiles] {
        assert!(sends_the_proxys(opens, None).await, "{opens:?}");
        assert!(sends_the_proxys(opens, Some("u")).await, "{opens:?}");
        assert!(!sends_the_proxys(opens, Some("other")).await, "{opens:?}");
    }
}
