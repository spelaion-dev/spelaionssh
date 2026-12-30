//! A new server never starts with what an earlier one left at its path (ADR-040): the core's side
//! of it, which brings the keychain to the configuration's one way of creating a server. The rules
//! are the configuration's ([`spelaionssh_config::SavedPasswords`] says what it asks for here).
//!
//! [`forget`] is the one place where a password saved for a server's path is removed, under every
//! name it could be read by (`entries.rs`).

use std::path::{Path, PathBuf};

use spelaion_transport::Secret;
use spelaionssh_config::{
    Accepted, Cleared, ClusterFile, ClusterKey, ConnectionImport, ConnectionKey, Created,
    FolderRoot, ImportWritten, ItemReview, LayerError, LeftAccess, LeftAccessError, LeftPassword,
    PasswordPlace, SavedPasswords, ServerFile, TrustError, save_import, server_password_entry,
};

use crate::Core;
use crate::entries;
use crate::secrets::{Keychain, remember};

/// Removes the password saved at `server`'s path, whatever server it was of, and under the older
/// names it could be read by.
pub(crate) fn forget(
    keychain: &dyn Keychain,
    personal: &Path,
    server: &ConnectionKey,
) -> LeftPassword {
    if entries::forget(keychain, personal, &server_password_entry(server)).is_ok() {
        LeftPassword::Removed
    } else {
        LeftPassword::MayRemain
    }
}

/// The passwords saved for servers in a keychain. With no keychain at all there is none.
pub(crate) struct KeychainPasswords<'a> {
    keychain: &'a dyn Keychain,
    /// The person's own folder.
    personal: PathBuf,
    /// Those removed, until it is known that their paths' new servers are there.
    taken: Vec<(ConnectionKey, Secret)>,
}

impl<'a> KeychainPasswords<'a> {
    pub(crate) fn new(keychain: &'a dyn Keychain, personal: PathBuf) -> Self {
        Self {
            keychain,
            personal,
            taken: Vec::new(),
        }
    }
}

impl SavedPasswords for KeychainPasswords<'_> {
    fn remove(&mut self, server: &ConnectionKey) -> LeftPassword {
        if !self.keychain.available() {
            return LeftPassword::None;
        }
        match entries::look(
            self.keychain,
            &self.personal,
            &server_password_entry(server),
        ) {
            Ok(None) => LeftPassword::None,
            Ok(Some(secret)) => {
                self.taken.push((server.clone(), secret));
                forget(self.keychain, &self.personal, server)
            }
            // It cannot be read: it is removed all the same, or said.
            Err(_) => forget(self.keychain, &self.personal, server),
        }
    }

    fn put_back(&mut self, server: &ConnectionKey) {
        if let Some(index) = self.taken.iter().position(|(key, _)| key == server) {
            let (key, secret) = self.taken.swap_remove(index);
            // One that is not kept is asked for again, as any the keychain loses.
            let _ = remember(self.keychain, &server_password_entry(&key), &secret);
        }
    }

    fn remove_from_profile(&mut self, profile: &str, place: PasswordPlace) -> bool {
        entries::forget(self.keychain, &self.personal, &place.entry(profile)).is_ok()
    }
}

/// Writes what an import from another program gives into the personal folder, each new server with
/// nothing left at its path: the command line's way, which has no [`Core`].
pub fn import_connections(
    personal: &Path,
    import: &ConnectionImport,
    keychain: &dyn Keychain,
) -> ImportWritten {
    let mut passwords = KeychainPasswords::new(keychain, personal.to_path_buf());
    save_import(personal, import, &mut passwords)
}

/// Everything that puts a server or a cluster where there was none, on the configuration last
/// loaded; the caller loads it again afterwards.
impl Core {
    /// The passwords saved for this person's servers.
    pub(crate) fn passwords(&self) -> KeychainPasswords<'_> {
        KeychainPasswords::new(self.keychain(), self.personal())
    }

    /// Saves `server` as the new server `key` ([`spelaionssh_config::Config::create_server`]).
    pub fn create_server(
        &self,
        key: &ConnectionKey,
        server: &ServerFile,
    ) -> Result<Created, LayerError> {
        let mut passwords = self.passwords();
        self.with_config(|config| config.create_server(key, server, &mut passwords))
    }

    /// Saves `cluster` as the new cluster entry `key`.
    pub fn create_cluster(
        &self,
        key: &ClusterKey,
        cluster: &ClusterFile,
    ) -> Result<Created, LayerError> {
        self.with_config(|config| config.create_cluster(key, cluster))
    }

    /// [`import_connections`], into this person's folder.
    pub fn import_connections(&self, import: &ConnectionImport) -> ImportWritten {
        import_connections(&self.personal(), import, self.keychain())
    }

    /// Trusts the open team folder `root` as it is now
    /// ([`spelaionssh_config::Config::trust_folder`]).
    pub fn trust_folder(&self, root: &FolderRoot) -> Result<Accepted, TrustError> {
        let mut passwords = self.passwords();
        self.with_config(|config| config.trust_folder(root, &mut passwords))
    }

    /// Accepts the items of a team folder's review the person was `shown`
    /// ([`spelaionssh_config::Config::accept_items`]).
    pub fn accept_items(
        &self,
        root: &FolderRoot,
        shown: &[ItemReview],
    ) -> Result<Accepted, TrustError> {
        let mut passwords = self.passwords();
        self.with_config(|config| config.accept_items(root, shown, &mut passwords))
    }

    /// The agent access given where there is no server
    /// ([`spelaionssh_config::Config::access_left`]).
    pub fn access_left(&self) -> Vec<LeftAccess> {
        self.with_config(spelaionssh_config::Config::access_left)
    }

    /// Removes, as the person asked, what [`access_left`](Self::access_left) showed as `shown`,
    /// and the password saved at its path.
    pub fn remove_left_access(&self, shown: &LeftAccess) -> Result<Cleared, LeftAccessError> {
        let mut passwords = self.passwords();
        self.with_config(|config| config.remove_left_access(shown, &mut passwords))
    }
}
