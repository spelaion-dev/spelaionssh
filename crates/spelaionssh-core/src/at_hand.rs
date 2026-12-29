//! The servers at hand (SSH-137, CONN-9): the ones the person pinned and the ones opened
//! lately, kept in the store (ADR-013). They are the person's own: they live in the personal
//! folder's state file and are never written to a server's file or a team folder.
//!
//! Only keys are kept. Whether a key still names a server, and whether a team folder's server
//! may be used, is the configuration's to say when it is opened, exactly as from the tree: a
//! place that lists it opens nothing by itself.

use std::path::Path;
use std::time::SystemTime;

use spelaionssh_config::ConnectionKey;
use spelaionssh_store::{FILE_NAME, Store, StoreError};

use crate::workspace::{connection_key, connection_ref};

/// How many recent servers are shown, besides the pinned ones.
pub const RECENT_SHOWN: usize = 8;

/// The servers at hand: the pinned ones in the order they were pinned, then the recent ones
/// that are not pinned, the latest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AtHandList {
    pub pinned: Vec<ConnectionKey>,
    pub recent: Vec<ConnectionKey>,
}

impl AtHandList {
    /// The list from what the store holds: `recent` the latest first, as many as there are.
    /// A recent server that is pinned is shown once, among the pinned ones.
    pub fn of(pinned: Vec<ConnectionKey>, recent: Vec<ConnectionKey>) -> Self {
        let recent = recent
            .into_iter()
            .filter(|key| !pinned.contains(key))
            .take(RECENT_SHOWN)
            .collect();
        Self { pinned, recent }
    }
}

/// The app's hold on the servers at hand: the store's file in the personal folder.
#[derive(Debug, Clone)]
pub struct AtHand {
    store: Store,
}

impl AtHand {
    /// Opens `ssh/state.db` in the personal folder `personal`.
    pub async fn open(personal: &Path) -> Result<Self, StoreError> {
        Ok(Self {
            store: Store::open(personal.join("ssh").join(FILE_NAME)).await?,
        })
    }

    /// The pinned and recent servers.
    pub async fn list(&self) -> Result<AtHandList, StoreError> {
        let pinned: Vec<ConnectionKey> = self
            .store
            .pinned()
            .await?
            .iter()
            .map(connection_key)
            .collect();
        let recent = self
            .store
            .recent(RECENT_SHOWN + pinned.len())
            .await?
            .iter()
            .map(|recent| connection_key(&recent.connection))
            .collect();
        Ok(AtHandList::of(pinned, recent))
    }

    /// The person opened a session to `key`: it is the latest of the recent ones.
    pub async fn opened(&self, key: &ConnectionKey) -> Result<(), StoreError> {
        self.store
            .record_opened(connection_ref(key), SystemTime::now())
            .await
    }

    /// Pins `key`, after the ones pinned before it.
    pub async fn pin(&self, key: &ConnectionKey) -> Result<(), StoreError> {
        self.store.pin(connection_ref(key), SystemTime::now()).await
    }

    /// Unpins `key`.
    pub async fn unpin(&self, key: &ConnectionKey) -> Result<(), StoreError> {
        self.store.unpin(connection_ref(key)).await
    }

    /// Each pair's first server is now the second, its file moved: its pin and its place follow
    /// it. One server, or all of a folder's at once.
    pub async fn moved(
        &self,
        servers: &[(ConnectionKey, ConnectionKey)],
    ) -> Result<(), StoreError> {
        let servers = servers
            .iter()
            .map(|(from, to)| (connection_ref(from), connection_ref(to)))
            .collect();
        self.store.all_moved(servers).await
    }

    /// The files of `servers` were deleted: none is pinned or recent any more.
    pub async fn forget(&self, servers: &[ConnectionKey]) -> Result<(), StoreError> {
        self.store
            .forget_all(servers.iter().map(connection_ref).collect())
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spelaionssh_config::{ConnectionId, FolderRoot};

    fn personal(id: &str) -> ConnectionKey {
        ConnectionKey::personal(ConnectionId::new(id))
    }

    #[test]
    fn a_pinned_server_is_not_repeated_among_the_recent_ones() {
        let list = AtHandList::of(
            vec![personal("db")],
            vec![personal("web"), personal("db"), personal("cache")],
        );
        assert_eq!(list.pinned, vec![personal("db")]);
        assert_eq!(list.recent, vec![personal("web"), personal("cache")]);
    }

    #[test]
    fn only_so_many_recent_servers_are_shown() {
        let many: Vec<_> = (0..20).map(|n| personal(&format!("web-{n}"))).collect();
        let list = AtHandList::of(vec![], many.clone());
        assert_eq!(list.recent, many[..RECENT_SHOWN].to_vec());
    }

    #[tokio::test]
    async fn pins_and_recents_live_in_the_personal_state_file_and_follow_a_move() {
        let dir = spelaionssh_testing::folder();
        let at_hand = AtHand::open(dir.path()).await.unwrap();
        let team = ConnectionKey {
            folder: Some(FolderRoot::new(dir.path().join("team"))),
            id: ConnectionId::new("db-1"),
        };
        at_hand.opened(&personal("web")).await.unwrap();
        at_hand.opened(&team).await.unwrap();
        at_hand.pin(&team).await.unwrap();
        assert_eq!(
            at_hand.list().await.unwrap(),
            AtHandList {
                pinned: vec![team.clone()],
                recent: vec![personal("web")],
            }
        );
        // Nothing of it is written anywhere but the personal folder's state file.
        assert!(!dir.path().join("team").exists());
        assert!(dir.path().join("ssh").join(FILE_NAME).is_file());

        at_hand
            .moved(&[(personal("web"), personal("prod/web"))])
            .await
            .unwrap();
        at_hand.forget(std::slice::from_ref(&team)).await.unwrap();
        assert_eq!(
            at_hand.list().await.unwrap(),
            AtHandList {
                pinned: vec![],
                recent: vec![personal("prod/web")],
            }
        );
        at_hand.pin(&personal("prod/web")).await.unwrap();
        at_hand.unpin(&personal("prod/web")).await.unwrap();
        assert!(at_hand.list().await.unwrap().pinned.is_empty());
    }
}
