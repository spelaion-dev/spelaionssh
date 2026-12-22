//! What an earlier server left at a path, as the page says it (ADR-040, MCP-2): the core removes
//! it before a new one is there, and answers what it did; here it only crosses.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{Cleared, ClearedAt, LeftPassword};

/// What was done about the password saved at a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LeftPasswordItem {
    /// There was none.
    None,
    Removed,
    /// The keychain did not answer: an old password may still be there.
    MayRemain,
}

impl From<LeftPassword> for LeftPasswordItem {
    fn from(password: LeftPassword) -> Self {
        match password {
            LeftPassword::None => Self::None,
            LeftPassword::Removed => Self::Removed,
            LeftPassword::MayRemain => Self::MayRemain,
        }
    }
}

/// What was left at the path of something new, removed before it was there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ClearedItem {
    /// Of the server, or the cluster entry.
    pub id: String,
    /// Agents could do something there.
    pub agents: bool,
    pub password: LeftPasswordItem,
}

impl ClearedItem {
    pub fn of(id: String, cleared: Cleared) -> Self {
        Self {
            id,
            agents: cleared.agents,
            password: cleared.password.into(),
        }
    }
}

/// What was cleared for one new thing: nothing when there is nothing to tell.
pub fn cleared_for(id: &str, cleared: Cleared) -> Vec<ClearedItem> {
    if cleared.is_nothing() {
        Vec::new()
    } else {
        vec![ClearedItem::of(id.to_owned(), cleared)]
    }
}

pub fn cleared_items(cleared: &[ClearedAt]) -> Vec<ClearedItem> {
    cleared
        .iter()
        .map(|at| ClearedItem::of(at.path.id().to_owned(), at.cleared))
        .collect()
}
