//! Recent connections: which connections were opened, when last and how many times.

use std::path::PathBuf;
use std::time::SystemTime;

/// A connection as the store knows it: the same pair as the configuration's `ConnectionKey`
/// (its team folder, none for a personal one, and its id), without depending on it. The core
/// turns one into the other.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnectionRef {
    /// The team folder's root, or `None` for a personal connection.
    pub folder: Option<PathBuf>,
    pub id: String,
}

impl ConnectionRef {
    pub fn personal(id: impl Into<String>) -> Self {
        Self {
            folder: None,
            id: id.into(),
        }
    }

    pub fn in_folder(folder: impl Into<PathBuf>, id: impl Into<String>) -> Self {
        Self {
            folder: Some(folder.into()),
            id: id.into(),
        }
    }
}

/// A connection that was opened on this machine. Only its key and when: never what was typed
/// or shown in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentConnection {
    pub connection: ConnectionRef,
    /// The latest time it was opened, to the millisecond.
    pub last_opened: SystemTime,
    /// How many times it was opened since it first appeared here.
    pub times_opened: u64,
}
