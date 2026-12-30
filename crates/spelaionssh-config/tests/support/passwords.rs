//! The passwords saved for servers, in memory: a test never touches the real keychain. Used by
//! the tests of every crate that creates servers or trusts team folders.

use std::collections::BTreeSet;

use spelaionssh_config::{ConnectionKey, LeftPassword, PasswordPlace, SavedPasswords};

#[derive(Debug, Default)]
pub struct Saved {
    /// The paths with one.
    pub at: BTreeSet<ConnectionKey>,
    /// The keychain does not answer.
    pub refuses: bool,
    /// Removed, and not put back.
    pub taken: BTreeSet<ConnectionKey>,
}

impl SavedPasswords for Saved {
    fn remove(&mut self, server: &ConnectionKey) -> LeftPassword {
        if self.refuses {
            return LeftPassword::MayRemain;
        }
        if self.at.remove(server) {
            self.taken.insert(server.clone());
            LeftPassword::Removed
        } else {
            LeftPassword::None
        }
    }

    fn put_back(&mut self, server: &ConnectionKey) {
        if self.taken.remove(server) {
            self.at.insert(server.clone());
        }
    }

    fn remove_from_profile(&mut self, _: &str, _: PasswordPlace) -> bool {
        !self.refuses
    }
}
