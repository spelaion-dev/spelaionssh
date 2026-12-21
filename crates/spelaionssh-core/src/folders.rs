//! Changing the connection tree's folders (CONN-6, SSH-304): the configuration changes the files
//! and what agents may do; here, what else names a server by its path follows it. A server's own
//! saved password moves to its new keychain entry, and one left at a path a server takes is
//! removed: it was another server's, and is never sent to this one.
//!
//! A folder is not moved or renamed while something of a server inside is open: a session, a
//! transfer or an edit names its server by the path it was opened with, and connecting again
//! would reach whatever is at that path then. The pinned and recent servers are
//! [`AtHand`](crate::at_hand::AtHand)'s, and the open tabs the page's, from the servers a change
//! returns.

use std::collections::BTreeSet;

use spelaionssh_config::{
    ConnectionKey, FolderContents, FolderError, FolderMoved, TreeFolder, server_password_entry,
};

use crate::Core;
use crate::forwards::ForwardOwner;
use crate::secrets::{Keychain, KeychainError, remember};
use crate::transfers::TransferState;

/// Why a folder was not changed. Its files are as they were.
#[derive(Debug, thiserror::Error)]
pub enum FolderChangeError {
    #[error(transparent)]
    Folder(#[from] FolderError),
    /// Something of these servers is open: a session, a transfer, a forward or an edit.
    #[error("close what is open of these servers first: {}", names(servers))]
    InUse { servers: Vec<ConnectionKey> },
}

fn names(servers: &[ConnectionKey]) -> String {
    servers
        .iter()
        .map(|key| key.id.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A folder that moved, and the saved passwords that did not follow their servers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderChanged {
    pub moved: FolderMoved,
    /// The servers (by their new keys) whose saved password the keychain did not move: it is
    /// asked again. Never the reason: no password, and nothing of one, is in it.
    pub passwords_lost: Vec<ConnectionKey>,
}

/// Changes of the tree's folders, on the configuration last loaded; the caller loads it again
/// afterwards.
impl Core {
    /// Renames `folder` to `name`, in the same place.
    pub fn rename_folder(
        &self,
        folder: &TreeFolder,
        name: &str,
    ) -> Result<FolderChanged, FolderChangeError> {
        self.nothing_open(folder)?;
        let moved = self.with_config(|config| config.rename_folder(folder, name))?;
        Ok(self.passwords_follow(moved))
    }

    /// Moves `folder` into `parent`, of the same layer or another.
    pub fn move_folder(
        &self,
        folder: &TreeFolder,
        parent: &TreeFolder,
    ) -> Result<FolderChanged, FolderChangeError> {
        self.nothing_open(folder)?;
        let moved = self.with_config(|config| config.move_folder(folder, parent))?;
        Ok(self.passwords_follow(moved))
    }

    /// Copies `folder` beside it. The copies have no saved password, as they have no agents.
    pub fn duplicate_folder(
        &self,
        folder: &TreeFolder,
        name: &str,
    ) -> Result<TreeFolder, FolderChangeError> {
        let (copy, servers) = self.with_config(|config| config.duplicate_folder(folder, name))?;
        self.forget_passwords(&servers);
        Ok(copy)
    }

    /// Deletes `folder` and what the person was `shown` goes with it; the servers deleted.
    pub fn delete_folder(
        &self,
        folder: &TreeFolder,
        shown: FolderContents,
    ) -> Result<Vec<ConnectionKey>, FolderChangeError> {
        let gone = self.with_config(|config| config.delete_folder(folder, shown))?;
        self.forget_passwords(&gone);
        Ok(gone)
    }

    fn nothing_open(&self, folder: &TreeFolder) -> Result<(), FolderChangeError> {
        let inside = |key: &ConnectionKey| {
            key.folder == folder.layer
                && key
                    .id
                    .as_str()
                    .strip_prefix(folder.path.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        };
        let sessions = self
            .sessions()
            .into_iter()
            .filter_map(|session| session.connection);
        // A transfer that failed can be tried again, on its server; one that is over cannot.
        let transfers = self
            .transfers()
            .list()
            .into_iter()
            .filter(|transfer| match transfer.state {
                TransferState::Done { .. } | TransferState::Cancelled => false,
                TransferState::Queued { .. }
                | TransferState::Running { .. }
                | TransferState::Paused { .. }
                | TransferState::Failed { .. } => true,
            })
            .map(|transfer| transfer.connection);
        let forwards = self
            .forwards()
            .list()
            .into_iter()
            .filter(|forward| forward.state.is_live())
            .filter_map(|forward| match forward.owner {
                ForwardOwner::Connection(key) => Some(key),
                ForwardOwner::Cluster { .. } => None,
            });
        let edits = self.edits().list().into_iter().map(|edit| edit.connection);
        let servers: BTreeSet<ConnectionKey> = sessions
            .chain(transfers)
            .chain(forwards)
            .chain(edits)
            .filter(inside)
            .collect();
        if servers.is_empty() {
            Ok(())
        } else {
            Err(FolderChangeError::InUse {
                servers: servers.into_iter().collect(),
            })
        }
    }

    fn passwords_follow(&self, moved: FolderMoved) -> FolderChanged {
        let keychain = self.keychain();
        let passwords_lost = if keychain.available() {
            moved
                .servers
                .iter()
                .filter(|(from, to)| {
                    from != to
                        && move_password(
                            keychain,
                            &server_password_entry(from),
                            &server_password_entry(to),
                        )
                        .is_err()
                })
                .map(|(_, to)| to.clone())
                .collect()
        } else {
            Vec::new()
        };
        FolderChanged {
            moved,
            passwords_lost,
        }
    }

    fn forget_passwords(&self, servers: &[ConnectionKey]) {
        let keychain = self.keychain();
        if keychain.available() {
            for key in servers {
                // An entry that stays is one no server names now.
                let _ = keychain.delete(&server_password_entry(key));
            }
        }
    }
}

/// Moves what `from` holds to `to`. Whatever happens, `to` never keeps what it held before: with
/// nothing to move, or when moving fails, it is removed.
fn move_password(keychain: &dyn Keychain, from: &str, to: &str) -> Result<(), KeychainError> {
    let moved = match keychain.get(from) {
        Ok(Some(secret)) => remember(keychain, to, &secret),
        Ok(None) => return keychain.delete(to),
        Err(error) => Err(error),
    };
    match moved {
        Ok(()) => keychain.delete(from),
        Err(error) => {
            let _ = keychain.delete(to);
            Err(error)
        }
    }
}
