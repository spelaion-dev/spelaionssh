//! Changing the connection tree's folders (CONN-6, SSH-304), and moving and deleting one server
//! (SSH-314): the configuration changes the files and what agents may do; here, what else names a
//! server by its path follows it. A server's own saved password moves to its new keychain entry,
//! and one left at a path a server takes is removed: it was another server's, and is never sent
//! to this one. Nor is one left at the path a server leaves, for whatever is put there later: when
//! the keychain does not let go of it, the person is told where it is.
//!
//! A server, or a folder, is not moved or renamed while something of it, or of a server inside, is
//! open: a session, a
//! transfer or an edit names its server by the path it was opened with, and connecting again
//! would reach whatever is at that path then. The pinned and recent servers are
//! [`AtHand`](crate::at_hand::AtHand)'s, and the open tabs the page's, from the servers a change
//! returns.

use std::collections::BTreeSet;
use std::path::Path;

use spelaionssh_config::{
    ClearedAt, ConnectionKey, FolderContents, FolderError, FolderMoved, LeftPassword, ServersMoved,
    TreeFolder, server_password_entry,
};

use crate::Core;
use crate::entries;
use crate::forwards::ForwardOwner;
use crate::left::forget;
use crate::secrets::{Keychain, remember};
use crate::transfers::TransferState;

/// Why a folder was not changed, or a server not moved or deleted. Its files are as they were.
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
    /// Where the keychain did not remove a password that is not of the server there, or of none:
    /// it may still hold one, and give it to the server at that path.
    pub passwords_left: Vec<ConnectionKey>,
}

/// A server that moved, and what did not follow it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerChanged {
    pub moved: ServersMoved,
    /// As [`FolderChanged::passwords_lost`].
    pub passwords_lost: Vec<ConnectionKey>,
    /// As [`FolderChanged::passwords_left`].
    pub passwords_left: Vec<ConnectionKey>,
}

/// A folder that was copied, and what was cleared at its copies' paths (ADR-040).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderCopied {
    pub folder: TreeFolder,
    pub cleared: Vec<ClearedAt>,
}

/// A folder that was deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderDeleted {
    pub servers: Vec<ConnectionKey>,
    /// As [`FolderChanged::passwords_left`].
    pub passwords_left: Vec<ConnectionKey>,
}

/// What the keychain did not do of a move.
#[derive(Default)]
struct Passwords {
    lost: Vec<ConnectionKey>,
    left: Vec<ConnectionKey>,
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
        self.nothing_open(&|key| inside(folder, key))?;
        let moved = self.with_config(|config| config.rename_folder(folder, name))?;
        Ok(self.folder_changed(moved))
    }

    /// Moves `folder` into `parent`, of the same layer or another.
    pub fn move_folder(
        &self,
        folder: &TreeFolder,
        parent: &TreeFolder,
    ) -> Result<FolderChanged, FolderChangeError> {
        self.nothing_open(&|key| inside(folder, key))?;
        let moved = self.with_config(|config| config.move_folder(folder, parent))?;
        Ok(self.folder_changed(moved))
    }

    /// Moves the server `from` to `to`, in the same layer or another.
    pub fn move_server(
        &self,
        from: &ConnectionKey,
        to: &ConnectionKey,
    ) -> Result<ServerChanged, FolderChangeError> {
        self.nothing_open(&|key| key == from)?;
        let moved = self.with_config(|config| config.move_server(from, to))?;
        let passwords = self.passwords_follow(&moved.servers);
        Ok(ServerChanged {
            moved,
            passwords_lost: passwords.lost,
            passwords_left: passwords.left,
        })
    }

    /// Deletes the server `key`. Answers it when the keychain did not remove its saved password.
    pub fn delete_server(
        &self,
        key: &ConnectionKey,
    ) -> Result<Vec<ConnectionKey>, FolderChangeError> {
        self.with_config(|config| config.delete_server(key))?;
        Ok(self.forget_passwords(std::slice::from_ref(key)))
    }

    /// Copies `folder` beside it. The copies have no saved password, as they have no agents.
    pub fn duplicate_folder(
        &self,
        folder: &TreeFolder,
        name: &str,
    ) -> Result<FolderCopied, FolderChangeError> {
        let mut passwords = self.passwords();
        let (folder, cleared) =
            self.with_config(|config| config.duplicate_folder(folder, name, &mut passwords))?;
        Ok(FolderCopied { folder, cleared })
    }

    /// Deletes `folder` and what the person was `shown` goes with it; the servers deleted, and
    /// those whose saved password the keychain did not remove.
    pub fn delete_folder(
        &self,
        folder: &TreeFolder,
        shown: FolderContents,
    ) -> Result<FolderDeleted, FolderChangeError> {
        let servers = self.with_config(|config| config.delete_folder(folder, shown))?;
        let passwords_left = self.forget_passwords(&servers);
        Ok(FolderDeleted {
            servers,
            passwords_left,
        })
    }

    /// Nothing is open of the servers `theirs` says are about to move.
    fn nothing_open(
        &self,
        theirs: &dyn Fn(&ConnectionKey) -> bool,
    ) -> Result<(), FolderChangeError> {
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
            .filter(|key| theirs(key))
            .collect();
        if servers.is_empty() {
            Ok(())
        } else {
            Err(FolderChangeError::InUse {
                servers: servers.into_iter().collect(),
            })
        }
    }

    fn folder_changed(&self, moved: FolderMoved) -> FolderChanged {
        let passwords = self.passwords_follow(&moved.servers);
        FolderChanged {
            moved,
            passwords_lost: passwords.lost,
            passwords_left: passwords.left,
        }
    }

    /// Takes the saved password of each server that moved to its new path.
    fn passwords_follow(&self, moves: &[(ConnectionKey, ConnectionKey)]) -> Passwords {
        let (keychain, personal) = (self.keychain(), self.personal());
        let mut passwords = Passwords::default();
        if keychain.available() {
            for (from, to) in moves.iter().filter(|(from, to)| from != to) {
                move_password(keychain, &personal, from, to, &mut passwords);
            }
        }
        passwords
    }

    /// Removes the saved passwords of `servers`; those the keychain did not remove.
    fn forget_passwords(&self, servers: &[ConnectionKey]) -> Vec<ConnectionKey> {
        let (keychain, personal) = (self.keychain(), self.personal());
        if !keychain.available() {
            return Vec::new();
        }
        servers
            .iter()
            .filter(|key| forget(keychain, &personal, key) == LeftPassword::MayRemain)
            .cloned()
            .collect()
    }
}

fn inside(folder: &TreeFolder, key: &ConnectionKey) -> bool {
    key.folder == folder.layer
        && key
            .id
            .as_str()
            .strip_prefix(folder.path.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Moves the password saved for `from` to `to`. Whatever happens, neither path keeps one that is
/// not of the server there now, if the keychain can help it: the password that did not move is
/// removed too, and asked again, for another server may be put at `from`.
fn move_password(
    keychain: &dyn Keychain,
    personal: &Path,
    from: &ConnectionKey,
    to: &ConnectionKey,
    passwords: &mut Passwords,
) {
    let entry = server_password_entry;
    let to_remove: &[&ConnectionKey] = match entries::look(keychain, personal, &entry(from)) {
        Ok(Some(secret)) if remember(keychain, &entry(to), &secret).is_ok() => {
            // The one left there went with that, but for what it was under an older name.
            if entries::forget_old(keychain, personal, &entry(to)).is_err() {
                passwords.left.push(to.clone());
            }
            &[from]
        }
        Ok(None) => &[to],
        Ok(Some(_)) | Err(_) => {
            passwords.lost.push(to.clone());
            &[from, to]
        }
    };
    for key in to_remove {
        if forget(keychain, personal, key) == LeftPassword::MayRemain {
            passwords.left.push((*key).clone());
        }
    }
}
