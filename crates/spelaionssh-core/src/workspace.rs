//! The workspace to restore (SSH-46, WORK-6): the windows, tabs and panes the person left,
//! kept in the store (ADR-013), and the rule for what a restored tab does at the next start.
//!
//! A restored tab waits for the person, with no session. It connects by itself only when the
//! person asked for that in the settings (`tabs.reopen_sessions`) **and** the previous run
//! ended as the person closed it: after a crash, a kill or a power cut nothing connects by
//! itself, whatever the setting says. Nothing typed in a session is kept, so nothing is ever
//! sent again.

use std::path::Path;

use spelaionssh_config::{ConnectionId, ConnectionKey, FolderRoot};
use spelaionssh_store::{FILE_NAME, Store, StoreError};

pub use spelaionssh_store::{
    ConnectionRef, FilesPanel, PreviousRun, SavedLayout, SavedPane, SavedTab, SavedWindow,
    SharedLayout, SplitDirection, Workspace,
};

/// What the restored tabs do at start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reopen {
    /// They wait for the person to connect each one.
    Wait,
    /// They connect, as when the person opens them.
    Connect,
}

/// The rule: they connect only when the person asked for it and the last run ended as the
/// person closed it. A first run, or one that was cut short, waits.
pub fn reopen(previous: PreviousRun, asked: bool) -> Reopen {
    match (previous, asked) {
        (PreviousRun::Ended, true) => Reopen::Connect,
        (PreviousRun::Ended, false) | (PreviousRun::None | PreviousRun::CutShort, _) => {
            Reopen::Wait
        }
    }
}

/// What the app finds at start: the saved workspace, and what its tabs do.
#[derive(Debug, Clone, PartialEq)]
pub struct Restore {
    pub workspace: Workspace,
    pub reopen: Reopen,
    /// How the previous run ended, for the app to say so where it helps.
    pub previous: PreviousRun,
}

/// The desktop app's hold on the saved workspace: the store's file in the personal folder.
#[derive(Debug, Clone)]
pub struct Workspaces {
    store: Store,
}

impl Workspaces {
    /// Opens `ssh/state.db` in the personal folder `personal`.
    pub async fn open(personal: &Path) -> Result<Self, StoreError> {
        Ok(Self {
            store: Store::open(personal.join("ssh").join(FILE_NAME)).await?,
        })
    }

    /// The app starts: the saved workspace and what its tabs do, given the setting
    /// `reopen_sessions`; this run is marked as running until [`Workspaces::end`].
    pub async fn start(&self, reopen_sessions: bool) -> Result<Restore, StoreError> {
        let previous = self.store.begin_run().await?;
        let workspace = self.store.workspace().await?;
        Ok(Restore {
            workspace,
            reopen: reopen(previous, reopen_sessions),
            previous,
        })
    }

    /// Replaces the saved workspace with `workspace`.
    pub async fn save(&self, workspace: Workspace) -> Result<(), StoreError> {
        self.store.save_workspace(workspace).await
    }

    /// The app ends as the person closed it: the next start may reconnect, if asked to.
    pub async fn end(&self) -> Result<(), StoreError> {
        self.store.end_run().await
    }
}

/// A connection's key as the store keeps it.
pub fn connection_ref(key: &ConnectionKey) -> ConnectionRef {
    ConnectionRef {
        folder: key.folder.as_ref().map(|root| root.as_path().to_path_buf()),
        id: key.id.to_string(),
    }
}

/// The key the store's `connection` names.
pub fn connection_key(connection: &ConnectionRef) -> ConnectionKey {
    ConnectionKey {
        folder: connection.folder.clone().map(FolderRoot::new),
        id: ConnectionId::new(connection.id.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_tabs_connect_only_when_asked_and_the_last_run_ended_cleanly() {
        assert_eq!(reopen(PreviousRun::Ended, true), Reopen::Connect);
        assert_eq!(reopen(PreviousRun::Ended, false), Reopen::Wait);
        // After a crash, nothing connects by itself, whatever the setting says.
        assert_eq!(reopen(PreviousRun::CutShort, true), Reopen::Wait);
        assert_eq!(reopen(PreviousRun::CutShort, false), Reopen::Wait);
        assert_eq!(reopen(PreviousRun::None, true), Reopen::Wait);
    }

    #[test]
    fn a_key_survives_the_store_and_back() {
        let personal = ConnectionKey::personal(ConnectionId::new("web/1"));
        assert_eq!(connection_key(&connection_ref(&personal)), personal);
        let team = ConnectionKey {
            folder: Some(FolderRoot::new("/teams/ops")),
            id: ConnectionId::new("db-1"),
        };
        assert_eq!(connection_key(&connection_ref(&team)), team);
    }
}
