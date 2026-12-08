//! Passwords typed at a hop's prompt, kept while a connection they logged in is up (ADR-025,
//! SSH-186).
//!
//! A password the person typed at a password prompt, once the server accepted it, is kept here
//! as a [`Secret`] for one hop of one saved connection: its [`ConnectionKey`], the hop, and the
//! user and host it logs in as. It answers that hop's password prompt on another connection of
//! the same entry that the person opens (the files on another port, ADR-021's second
//! connection), and nothing else: never another entry, a quick connection, the app's own work
//! or an agent's call. The route actor decides who it serves (`routes.rs`); this module only
//! keeps it, and forgets it:
//!
//! - when the last connection it logged in ends (each such connection holds a [`Login`]);
//! - when a server refuses it;
//! - on "Lock keys" ([`TypedPasswords::forget_all`]).
//!
//! It lives in this process's memory alone: never in a file, a log, an event, an audit entry or
//! the page. `spelaionssh mcp` is another process and never sees it. Nothing here is `Debug`
//! with its value, nor serializable.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, Weak};

use spelaion_transport::{PasswordHop, Secret};
use spelaionssh_config::ConnectionKey;

/// The passwords typed and kept now, for the whole core. Cloning it shares them.
#[derive(Clone, Default)]
pub struct TypedPasswords {
    shared: Arc<Mutex<Kept>>,
}

impl fmt::Debug for TypedPasswords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TypedPasswords")
            .field("kept", &self.count())
            .finish()
    }
}

#[derive(Default)]
struct Kept {
    by_hop: HashMap<Slot, Password>,
    /// The logins still up: a password is kept only for one of them.
    live: BTreeSet<u64>,
    next: u64,
}

/// Which password: one hop of one saved connection.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Slot {
    entry: ConnectionKey,
    hop: PasswordHop,
}

struct Password {
    value: Secret,
    /// The connection's name, for the keys page's count: never the password.
    name: String,
    /// The logins it served that are still up. Empty, it is forgotten.
    logins: BTreeSet<u64>,
}

/// How many passwords are kept for one saved connection, for the keys page (ADR-025): its name
/// and the count, never a password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptForServer {
    pub connection: ConnectionKey,
    pub name: String,
    pub passwords: usize,
}

impl TypedPasswords {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A login about to open a connection: what it keeps lives while the [`Login`] does. The
    /// route actor drops it when the connection ends, or when it does not open.
    pub(crate) fn login(&self) -> Login {
        let mut kept = self.lock();
        let id = kept.next;
        kept.next += 1;
        kept.live.insert(id);
        Login {
            id,
            shared: Arc::downgrade(&self.shared),
        }
    }

    /// The password kept for `hop` of `entry`, if any.
    pub(crate) fn password(&self, entry: &ConnectionKey, hop: &PasswordHop) -> Option<Secret> {
        let slot = Slot {
            entry: entry.clone(),
            hop: hop.clone(),
        };
        self.lock()
            .by_hop
            .get(&slot)
            .map(|password| password.value.clone())
    }

    /// Keeps `value` for `hop` of `entry`, once its server accepted it on `login`'s connection:
    /// it lives at least as long as that connection. A login that already ended keeps nothing.
    pub(crate) fn keep(
        &self,
        entry: &ConnectionKey,
        name: &str,
        hop: &PasswordHop,
        value: &Secret,
        login: u64,
    ) {
        let mut kept = self.lock();
        if !kept.live.contains(&login) {
            return;
        }
        let slot = Slot {
            entry: entry.clone(),
            hop: hop.clone(),
        };
        let password = kept.by_hop.entry(slot).or_insert_with(|| Password {
            value: value.clone(),
            name: name.to_owned(),
            logins: BTreeSet::new(),
        });
        // The one the server accepted last is the one kept.
        if password.value.expose() != value.expose() {
            password.value = value.clone();
        }
        password.name = name.to_owned();
        password.logins.insert(login);
    }

    /// Forgets the password kept for `hop` of `entry` (a server refused it), whatever
    /// connections it logged in.
    pub(crate) fn forget(&self, entry: &ConnectionKey, hop: &PasswordHop) {
        let slot = Slot {
            entry: entry.clone(),
            hop: hop.clone(),
        };
        self.lock().by_hop.remove(&slot);
    }

    /// "Lock keys": forgets every typed password at once. Returns how many were kept.
    pub fn forget_all(&self) -> usize {
        let mut kept = self.lock();
        let count = kept.by_hop.len();
        kept.by_hop.clear();
        count
    }

    /// How many passwords are kept now.
    pub fn count(&self) -> usize {
        self.lock().by_hop.len()
    }

    /// How many passwords are kept for each saved connection, by name: the keys page's count,
    /// with no password in it.
    pub fn by_server(&self) -> Vec<KeptForServer> {
        let kept = self.lock();
        let mut servers: Vec<KeptForServer> = Vec::new();
        for (slot, password) in &kept.by_hop {
            match servers
                .iter_mut()
                .find(|server| server.connection == slot.entry)
            {
                Some(server) => server.passwords += 1,
                None => servers.push(KeptForServer {
                    connection: slot.entry.clone(),
                    name: password.name.clone(),
                    passwords: 1,
                }),
            }
        }
        servers.sort_by(|one, other| one.name.cmp(&other.name));
        servers
    }
}

/// One connection's login: while it lives, what the connection logged in with stays kept.
/// Dropping it (the connection ended, or never opened) forgets every password no other live
/// connection logged in with.
pub(crate) struct Login {
    id: u64,
    shared: Weak<Mutex<Kept>>,
}

impl Login {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let mut kept = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.live.remove(&self.id);
        kept.by_hop.retain(|_, password| {
            password.logins.remove(&self.id);
            !password.logins.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use spelaionssh_config::ConnectionId;

    use super::*;

    fn entry(id: &str) -> ConnectionKey {
        ConnectionKey::personal(ConnectionId::new(id))
    }

    fn hop(index: usize, user: &str, host: &str) -> PasswordHop {
        PasswordHop {
            hop: index,
            user: user.into(),
            host: host.into(),
        }
    }

    #[test]
    fn a_password_serves_only_its_entry_hop_user_and_host() {
        let typed = TypedPasswords::new();
        let login = typed.login();
        let web = entry("web");
        let at = hop(0, "me", "web.example");
        typed.keep(&web, "web", &at, &Secret::new("typed-once"), login.id());
        assert_eq!(typed.password(&web, &at).unwrap().expose(), "typed-once");

        // Another entry with the same host and user, a team folder's entry with the same id,
        // another hop, user or host of the same entry: none of them.
        assert!(typed.password(&entry("web-2"), &at).is_none());
        let folder = ConnectionKey::in_folder(
            spelaionssh_config::FolderRoot::new(std::path::PathBuf::from("/team")),
            ConnectionId::new("web"),
        );
        assert!(typed.password(&folder, &at).is_none());
        assert!(typed.password(&web, &hop(1, "me", "web.example")).is_none());
        assert!(
            typed
                .password(&web, &hop(0, "root", "web.example"))
                .is_none()
        );
        assert!(typed.password(&web, &hop(0, "me", "db.example")).is_none());
    }

    #[test]
    fn it_lives_while_a_connection_it_logged_in_does() {
        let typed = TypedPasswords::new();
        let web = entry("web");
        let at = hop(0, "me", "web.example");
        let first = typed.login();
        typed.keep(&web, "web", &at, &Secret::new("typed-once"), first.id());
        // It answered for a second connection: that one holds it too.
        let second = typed.login();
        typed.keep(&web, "web", &at, &Secret::new("typed-once"), second.id());
        drop(first);
        assert!(
            typed.password(&web, &at).is_some(),
            "the second is still up"
        );
        drop(second);
        assert!(typed.password(&web, &at).is_none(), "the last one ended");
        assert_eq!(typed.count(), 0);
    }

    #[test]
    fn a_login_that_ended_or_never_served_keeps_nothing() {
        let typed = TypedPasswords::new();
        let web = entry("web");
        let at = hop(0, "me", "web.example");
        let gone = typed.login();
        let id = gone.id();
        drop(gone);
        typed.keep(&web, "web", &at, &Secret::new("late"), id);
        assert!(typed.password(&web, &at).is_none());
        // A login that kept nothing does not keep another's password alive.
        let kept_by = typed.login();
        let idle = typed.login();
        typed.keep(&web, "web", &at, &Secret::new("typed"), kept_by.id());
        drop(kept_by);
        assert!(typed.password(&web, &at).is_none());
        drop(idle);
    }

    #[test]
    fn refused_or_locked_it_is_forgotten_though_its_connection_is_up() {
        let typed = TypedPasswords::new();
        let web = entry("web");
        let db = entry("db");
        let at = hop(0, "me", "host");
        let login = typed.login();
        typed.keep(&web, "web", &at, &Secret::new("one"), login.id());
        typed.forget(&web, &at);
        assert!(typed.password(&web, &at).is_none(), "refused");

        typed.keep(&web, "web", &at, &Secret::new("one"), login.id());
        typed.keep(&db, "db", &at, &Secret::new("two"), login.id());
        typed.keep(
            &db,
            "db",
            &hop(1, "me", "inner"),
            &Secret::new("three"),
            login.id(),
        );
        assert_eq!(
            typed.by_server(),
            vec![
                KeptForServer {
                    connection: db.clone(),
                    name: "db".into(),
                    passwords: 2
                },
                KeptForServer {
                    connection: web.clone(),
                    name: "web".into(),
                    passwords: 1
                },
            ]
        );
        assert_eq!(typed.forget_all(), 3);
        assert!(typed.password(&web, &at).is_none(), "locked");
        assert!(typed.password(&db, &at).is_none(), "locked");
        drop(login);
    }

    #[test]
    fn nothing_of_it_prints() {
        let typed = TypedPasswords::new();
        let login = typed.login();
        let web = entry("web");
        typed.keep(
            &web,
            "web",
            &hop(0, "me", "host"),
            &Secret::new("never-printed"),
            login.id(),
        );
        let printed = format!("{typed:?} {:?}", typed.by_server());
        assert!(!printed.contains("never-printed"), "{printed}");
    }
}
