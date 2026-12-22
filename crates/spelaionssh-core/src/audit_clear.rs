//! The person clears the agents' audit, in the app (SSH-317, ADR-038): all of it at once, after
//! the app has said how many calls there are and from when to when, and leaving a record of it.
//! The store does both in one transaction, and its table refuses any other way.
//!
//! Only the app's commands call this. An agent can never clear the audit: neither the MCP server
//! nor the command line has a way to it, and their tests look for one.

use std::time::SystemTime;

use spelaionssh_store::{
    AuditAction, AuditClearable, AuditCleared, AuditEntry, AuditOutcome, StoreError,
};

use crate::Core;
use crate::audit_export::utc;
use crate::proposals::PERSON;

impl Core {
    /// What clearing the audit now would delete, for the person to read before they answer;
    /// `None` when there is nothing to clear.
    pub async fn agent_audit_clearable(&self) -> Result<Option<AuditClearable>, StoreError> {
        self.audit_store().await?.audit_clearable().await
    }

    /// Deletes every entry up to `up_to` (what [`Core::agent_audit_clearable`] counted: a call
    /// recorded since stays) and leaves a record of it, both or neither. The records of earlier
    /// clearings, agents' proposals and the calls waiting for approval are not touched. `None`
    /// when nothing was left to clear.
    pub async fn clear_agent_audit(&self, up_to: u64) -> Result<Option<AuditCleared>, StoreError> {
        self.audit_store().await?.clear_audit(up_to, record).await
    }
}

/// The entry that stays: the person's, about no server and of no agent's session.
fn record(cleared: &AuditCleared) -> AuditEntry {
    AuditEntry {
        at: SystemTime::now(),
        client: PERSON.to_owned(),
        session: None,
        duration: None,
        connection: None,
        cluster: None,
        inside: None,
        proposal: None,
        action: AuditAction::ClearAudit,
        request: String::new(),
        outcome: AuditOutcome::Done,
        message: match cleared.count {
            1 => format!("1 call deleted, of {}", utc(cleared.oldest)),
            count => format!(
                "{count} calls deleted, from {} to {}",
                utc(cleared.oldest),
                utc(cleared.newest)
            ),
        },
    }
}
