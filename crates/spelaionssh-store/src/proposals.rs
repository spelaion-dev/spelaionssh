//! Connections agents propose (ADR-035): each proposal waits for the person, who accepts or
//! refuses it once in the app; and the mark of a connection added from one. A proposal's items
//! are kept as the core checked them, and never changed: the tables refuse it themselves.

use std::time::SystemTime;

use crate::recent::ConnectionRef;

/// A proposal's number, given by the store: never given again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProposalId(pub u64);

impl std::fmt::Display for ProposalId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A proposal's lifecycle: it waits, then is answered once. Its transitions are
/// [`crate::Store::answer_proposal`]'s alone, and the table refuses any other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProposalState {
    /// Not reviewed yet: it counts towards the connections waiting.
    Waiting,
    /// The person added the connections they ticked.
    Accepted,
    /// The person dropped it whole.
    Refused,
}

impl ProposalState {
    pub(crate) fn as_text(self) -> &'static str {
        match self {
            ProposalState::Waiting => "waiting",
            ProposalState::Accepted => "accepted",
            ProposalState::Refused => "refused",
        }
    }

    pub(crate) fn from_text(text: &str) -> Option<Self> {
        [
            ProposalState::Waiting,
            ProposalState::Accepted,
            ProposalState::Refused,
        ]
        .into_iter()
        .find(|state| state.as_text() == text)
    }
}

/// A proposal to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProposal {
    pub received_at: SystemTime,
    /// The agent's client, as it named itself.
    pub client: String,
    /// Each proposed connection with its number in the agent's call (counted from 1), as the
    /// core checked it.
    pub items: Vec<(usize, String)>,
}

/// What recording a proposal did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalAdded {
    /// Stored, waiting for the person.
    Added(ProposalId),
    /// It had no connection to keep: only its audit entry was written.
    Nothing,
    /// The connections waiting, with these, would be more than allowed: nothing stored.
    TooManyWaiting { waiting: usize },
}

/// A proposal as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProposal {
    pub id: ProposalId,
    pub received_at: SystemTime,
    pub client: String,
    pub state: ProposalState,
    /// When the person answered; `None` while it waits.
    pub answered_at: Option<SystemTime>,
    /// Its items, in the order of the agent's call, each with its number there.
    pub items: Vec<(usize, String)>,
}

/// The person's answer to a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposalAnswer {
    /// Accepted: the connections written, each marked as added from it.
    Accepted { added: Vec<ConnectionRef> },
    /// Refused whole.
    Refused,
}

/// What answering did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalAnswered {
    /// Recorded, with its audit entry's sequence.
    Answered { sequence: u64 },
    /// It was answered before: nothing changed.
    AlreadyAnswered(ProposalState),
    /// There is no such proposal.
    NotFound,
}

/// Where a connection came from: the proposal it was added from, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProposalOrigin {
    pub proposal: ProposalId,
    pub added_at: SystemTime,
}
