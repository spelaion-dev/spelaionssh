//! Agents propose new connections; only the person adds them (ADR-035, MCP-9). Every adapter
//! goes through here, so the rules hold whoever calls:
//!
//! - **Off until the person turns it on** in their own `ssh/agents.toml`: a call while it is
//!   off is refused with what to do, and audited.
//! - **Each item is checked alone**, against ADR-035's rules and nothing else
//!   ([`spelaionssh_config::check_proposal`]). Nothing of the person's configuration is looked
//!   at in the call, so its result reads the same whatever the person has.
//! - **Bounded**: a call of more than [`MAX_PROPOSED_PER_CALL`] items is refused whole, and one
//!   that would leave more than [`MAX_WAITING`] connections waiting is refused, saying that
//!   proposals wait for review in the app.
//! - **Nothing is written** but the proposal in the local store, with the call's audit entry
//!   in the same transaction: no proposal without its entry, and no result without it.
//! - **Only the person answers**, in the app: [`Core::accept_proposal`] writes the ticked
//!   connections through the importers' path, new files only, and [`Core::refuse_proposal`]
//!   drops it. Neither `spelaionssh mcp` nor the command line calls them. Each answer is audited
//!   against the proposal, and each connection added is marked with it.
//! - **An added connection is invisible to agents** until the person turns access on: access
//!   is never in a server's file.

use std::collections::BTreeSet;
use std::time::{Instant, SystemTime};

use spelaionssh_config::{
    ClearedAt, ConnectionKey, DestinationProblem, ImportWriteError, ItemRefusal,
    MAX_PROPOSED_PER_CALL, MAX_WAITING, ProposalReview, ProposedConnection, check_proposal,
    check_proposed, default_destination,
};
use spelaionssh_store::{
    AuditAction, AuditEntry, AuditOutcome, NewProposal, ProposalAdded, ProposalAnswer,
    ProposalAnswered, Store, StoreError,
};
pub use spelaionssh_store::{ProposalId, ProposalOrigin, ProposalState};

use crate::Core;
use crate::agents::{AgentError, connection_ref};

/// The most bytes of one item the audit keeps as the agent sent it; the rest is cut, saying so.
pub const AUDITED_ITEM_BYTES: usize = 8 * 1024;

/// Who answers a proposal, as the audit names them: the person, in the app.
pub const PERSON: &str = "the person, in SpelaionSSH";

/// What an agent's proposal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalReceipt {
    /// The proposal waiting for the person; `None` when no item could be proposed.
    pub proposal: Option<ProposalId>,
    /// How many connections it proposes.
    pub proposed: usize,
    /// The items not proposed, with why: about the agent's own input only.
    pub refused: Vec<ItemRefusal>,
}

/// A proposal waiting for the person's review, as the app lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingProposal {
    pub id: ProposalId,
    /// The agent's client, as it named itself.
    pub client: String,
    pub received_at: SystemTime,
    /// How many connections it proposes.
    pub connections: usize,
    /// Where its connections go unless the person picks another folder.
    pub default_destination: String,
}

/// A proposal and its review for a destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalToReview {
    pub proposal: WaitingProposal,
    pub review: ProposalReview,
    /// Items stored that no longer pass the rules (a file of the store changed by hand): left
    /// out of the review, never written.
    pub unreadable: Vec<ItemRefusal>,
}

/// What accepting a proposal did.
#[derive(Debug)]
pub struct ProposalAccepted {
    /// The connections written, each marked as added from the proposal.
    pub added: Vec<ConnectionKey>,
    /// The ticked items not written, by their number in the agent's call, with why.
    pub not_added: Vec<(usize, NotAdded)>,
    /// What an earlier server left at the path of one added, removed before writing it.
    pub cleared: Vec<ClearedAt>,
}

/// Why a connection the person ticked was not added. A type, so the app words it in each of
/// its languages; its `Display` is the audit's English.
#[derive(Debug, thiserror::Error)]
pub enum NotAdded {
    /// A file of the id the review chose appeared meanwhile: it is kept, never replaced.
    #[error("a file of that id appeared meanwhile, and is kept")]
    Kept,
    /// Writing its file failed.
    #[error(transparent)]
    NotWritten(ImportWriteError),
    /// Writing the import reported nothing of its file: counted as not added.
    #[error("it was not written")]
    Missing,
}

/// Why the person's review or answer could not be done.
#[derive(Debug, thiserror::Error)]
pub enum ProposalError {
    #[error("there is no proposal {0}")]
    NotFound(ProposalId),
    #[error("proposal {id} was {} already", answered(*state))]
    AlreadyAnswered {
        id: ProposalId,
        state: ProposalState,
    },
    #[error(transparent)]
    Destination(#[from] DestinationProblem),
    #[error("the state file could not be read or written: {0}")]
    Store(#[from] StoreError),
}

fn answered(state: ProposalState) -> &'static str {
    match state {
        ProposalState::Waiting => "waiting",
        ProposalState::Accepted => "accepted",
        ProposalState::Refused => "refused",
    }
}

/// The audit's copy of an agent's items: each as it was sent, but a `password`'s value (which
/// an agent may have written as text) replaced by `***`, each cut at [`AUDITED_ITEM_BYTES`], and
/// at most [`MAX_PROPOSED_PER_CALL`] of them, saying how many more there were.
pub fn audited_items(items: &[serde_json::Value]) -> String {
    let mut parts = Vec::with_capacity(items.len().min(MAX_PROPOSED_PER_CALL));
    for item in items.iter().take(MAX_PROPOSED_PER_CALL) {
        let mut item = item.clone();
        if let serde_json::Value::Object(fields) = &mut item {
            for (name, value) in fields.iter_mut() {
                if name.to_ascii_lowercase().contains("password")
                    || name.to_ascii_lowercase().contains("secret")
                    || name.to_ascii_lowercase().contains("passphrase")
                {
                    *value = serde_json::Value::from("***");
                }
            }
        }
        let mut text = item.to_string();
        if text.len() > AUDITED_ITEM_BYTES {
            let mut cut = AUDITED_ITEM_BYTES;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push_str("…(cut)");
        }
        parts.push(text);
    }
    let mut request = format!("[{}]", parts.join(","));
    if items.len() > MAX_PROPOSED_PER_CALL {
        request.push_str(&format!(
            " and {} more items",
            items.len() - MAX_PROPOSED_PER_CALL
        ));
    }
    request
}

fn refusals_text(refused: &[ItemRefusal]) -> String {
    refused
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// The date of `at` on this computer, as `YYYY-MM-DD`.
fn local_date(at: SystemTime) -> String {
    jiff::Timestamp::try_from(at)
        .map(|at| {
            at.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_else(|_| "unknown-date".to_owned())
}

impl Core {
    /// Agents may propose new connections: the person's `propose_connections`, as the
    /// configuration last loaded says.
    pub fn agents_may_propose(&self) -> bool {
        self.with_config(spelaionssh_config::Config::agents_may_propose)
    }

    /// Turns on or off whether agents may propose new connections (MCP agents → Security), in
    /// the person's `ssh/agents.toml`. It asks nothing: turning it on writes nothing else, and
    /// every proposal is reviewed. The caller reloads the configuration afterwards.
    pub fn set_propose_connections(
        &self,
        on: bool,
    ) -> Result<(), spelaionssh_config::AgentsWriteError> {
        let personal = self.with_config(|config| config.personal_folder().to_path_buf());
        spelaionssh_config::set_propose_connections(&personal, on)
    }

    /// An agent proposes `items`, new connections for the person's personal folder (MCP-9). It
    /// is refused while the person has not turned proposing on, and whole when it has more than
    /// [`MAX_PROPOSED_PER_CALL`] items. Each item is checked alone, never against the person's
    /// configuration; those that pass are stored as one proposal waiting for the person, unless
    /// that would leave more than [`MAX_WAITING`] connections waiting. The call is audited
    /// before its result, in the same transaction as the proposal: the items as sent, and what
    /// was refused and why.
    pub async fn agent_propose_connections(
        &self,
        store: &Store,
        client: &str,
        items: &[serde_json::Value],
    ) -> Result<ProposalReceipt, AgentError> {
        let started = Instant::now();
        let request = audited_items(items);
        let entry = |outcome: AuditOutcome, message: String| AuditEntry {
            request: request.clone(),
            message,
            ..self.audit_entry(started, client, AuditAction::ProposeConnections, outcome)
        };
        // Under way until it is stored.
        let mut _at_work = None;
        let refused_whole = if !self.agents_may_propose() {
            Some(AgentError::ProposingOff)
        } else if items.len() > MAX_PROPOSED_PER_CALL {
            Some(AgentError::TooManyProposed { count: items.len() })
        } else {
            match self.agent_starts().await {
                Ok(at_work) => {
                    _at_work = at_work;
                    None
                }
                Err(refusal) => Some(refusal),
            }
        };
        if let Some(refusal) = refused_whole {
            store
                .append_audit(entry(AuditOutcome::Refused, refusal.to_string()))
                .await
                .map_err(|error| AgentError::NotAudited {
                    message: error.to_string(),
                })?;
            return Err(refusal);
        }
        let checked = check_proposal(items);
        let proposed = checked.proposed.len();
        let new = NewProposal {
            received_at: SystemTime::now(),
            client: client.to_owned(),
            items: checked
                .proposed
                .iter()
                .map(|(item, connection)| (*item, connection.to_item().to_string()))
                .collect(),
        };
        let refused_text = refusals_text(&checked.refused);
        let audit = {
            let base = entry(AuditOutcome::Done, String::new());
            let refused_text = refused_text.clone();
            move |added: &ProposalAdded| {
                let (outcome, message) = match added {
                    ProposalAdded::Added(id) => (
                        AuditOutcome::Done,
                        format!("proposal {id}: {proposed} connections proposed"),
                    ),
                    ProposalAdded::Nothing => {
                        (AuditOutcome::Refused, "no connection proposed".to_owned())
                    }
                    ProposalAdded::TooManyWaiting { waiting } => (
                        AuditOutcome::Refused,
                        format!("{}; {waiting} were waiting", AgentError::TooManyWaiting),
                    ),
                };
                let message = if refused_text.is_empty() {
                    message
                } else {
                    format!("{message}; refused: {refused_text}")
                };
                AuditEntry {
                    at: SystemTime::now(),
                    duration: Some(started.elapsed()),
                    outcome,
                    message,
                    ..base
                }
            }
        };
        let (added, _) = store
            .add_proposal(new, MAX_WAITING, audit)
            .await
            .map_err(|error| AgentError::NotAudited {
                message: error.to_string(),
            })?;
        match added {
            ProposalAdded::Added(id) => Ok(ProposalReceipt {
                proposal: Some(id),
                proposed,
                refused: checked.refused,
            }),
            ProposalAdded::Nothing => Ok(ProposalReceipt {
                proposal: None,
                proposed: 0,
                refused: checked.refused,
            }),
            ProposalAdded::TooManyWaiting { .. } => Err(AgentError::TooManyWaiting),
        }
    }

    /// The proposals waiting for the person's review, the oldest first.
    pub async fn waiting_proposals(
        &self,
        store: &Store,
    ) -> Result<Vec<WaitingProposal>, ProposalError> {
        Ok(store
            .proposals(ProposalState::Waiting)
            .await?
            .into_iter()
            .map(|proposal| WaitingProposal {
                id: proposal.id,
                client: proposal.client,
                default_destination: default_destination(&local_date(proposal.received_at)),
                received_at: proposal.received_at,
                connections: proposal.items.len(),
            })
            .collect())
    }

    /// A waiting proposal's review for `destination`, a folder of the personal `servers/` (its
    /// default one when `None`): each connection with the id it would get there, what it would
    /// reach, and every flag (ADR-035 §6). Every stored item is checked again first. Nothing is
    /// written.
    pub async fn proposal_review(
        &self,
        store: &Store,
        id: ProposalId,
        destination: Option<&str>,
    ) -> Result<ProposalToReview, ProposalError> {
        let (proposal, proposed, unreadable) = self.waiting_proposal(store, id).await?;
        let destination = destination
            .map(str::to_owned)
            .unwrap_or_else(|| proposal.default_destination.clone());
        let review = self.with_config(|config| {
            config.review_proposal(&destination, &proposed, &|name| std::env::var(name).ok())
        })?;
        Ok(ProposalToReview {
            proposal,
            review,
            unreadable,
        })
    }

    /// The person accepts a waiting proposal into `destination`, adding the items whose
    /// numbers are in `ticked` (ADR-035 §6): written through the importers' path into the
    /// personal `servers/`, each file atomically, new files only, with ids the core chose; a
    /// file there is kept, never replaced. Agent access stays off: it is never in a server's
    /// file. The answer is audited against the proposal, and each connection written is
    /// marked with it. The caller reloads the configuration afterwards.
    ///
    /// Only the app calls this, for the person: `spelaionssh mcp` and the command line never do.
    pub async fn accept_proposal(
        &self,
        store: &Store,
        id: ProposalId,
        destination: &str,
        ticked: &BTreeSet<usize>,
    ) -> Result<ProposalAccepted, ProposalError> {
        let (_, proposed, _) = self.waiting_proposal(store, id).await?;
        let (personal, review) = self.with_config(|config| {
            config
                .review_proposal(destination, &proposed, &|name| std::env::var(name).ok())
                .map(|review| (config.personal_folder().to_path_buf(), review))
        })?;
        let import = review.import(ticked);
        let mut written = self.import_connections(&import);
        let servers = personal.join(spelaionssh_config::SERVERS_DIR);
        let mut added = Vec::new();
        let mut not_added = Vec::new();
        for connection in review
            .connections
            .iter()
            .filter(|connection| ticked.contains(&connection.item))
        {
            let file = server_file(&servers, &connection.key);
            if written.written.contains(&file) {
                added.push(connection.key.clone());
            } else if written.kept.contains(&file) {
                not_added.push((connection.item, NotAdded::Kept));
            } else {
                let why = match written
                    .failed
                    .iter()
                    .position(|(failed, _)| *failed == file)
                {
                    Some(index) => NotAdded::NotWritten(written.failed.swap_remove(index).1),
                    None => NotAdded::Missing,
                };
                not_added.push((connection.item, why));
            }
        }
        let request = format!(
            "accepted into {destination}: items {}",
            ticked
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
        let mut message = format!(
            "added {} connections: {}",
            added.len(),
            added
                .iter()
                .map(|key| key.id.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        if !not_added.is_empty() {
            message.push_str("; not added: ");
            message.push_str(
                &not_added
                    .iter()
                    .map(|(item, why)| format!("item {item}: {why}"))
                    .collect::<Vec<_>>()
                    .join("; "),
            );
        }
        let answer = ProposalAnswer::Accepted {
            added: added.iter().map(connection_ref).collect(),
        };
        self.answer(store, id, answer, request, message).await?;
        Ok(ProposalAccepted {
            added,
            not_added,
            cleared: written.cleared,
        })
    }

    /// The person refuses a waiting proposal whole: nothing is written, and the answer is
    /// audited against it.
    ///
    /// Only the app calls this, for the person: `spelaionssh mcp` and the command line never do.
    pub async fn refuse_proposal(
        &self,
        store: &Store,
        id: ProposalId,
    ) -> Result<(), ProposalError> {
        let (proposal, _, _) = self.waiting_proposal(store, id).await?;
        self.answer(
            store,
            id,
            ProposalAnswer::Refused,
            "refused".to_owned(),
            format!("refused {} connections", proposal.connections),
        )
        .await
    }

    /// The proposal a connection was added from, unless the person cleared the mark
    /// (ADR-035 §8). It follows the connection's moves and renames made in the app.
    pub async fn proposal_origin(
        &self,
        store: &Store,
        key: &ConnectionKey,
    ) -> Result<Option<ProposalOrigin>, StoreError> {
        store.proposal_origin(connection_ref(key)).await
    }

    /// Clears the mark of the proposal a connection was added from.
    pub async fn clear_proposal_origin(
        &self,
        store: &Store,
        key: &ConnectionKey,
    ) -> Result<(), StoreError> {
        store.clear_proposal_origin(connection_ref(key)).await
    }

    async fn answer(
        &self,
        store: &Store,
        id: ProposalId,
        answer: ProposalAnswer,
        request: String,
        message: String,
    ) -> Result<(), ProposalError> {
        let at = SystemTime::now();
        let entry = AuditEntry {
            at,
            client: PERSON.to_owned(),
            // The person's, in the app: no call of an agent's.
            session: None,
            duration: None,
            connection: None,
            cluster: None,
            inside: None,
            proposal: Some(id),
            action: AuditAction::AnswerProposal,
            request,
            outcome: AuditOutcome::Done,
            message,
        };
        match store.answer_proposal(id, answer, at, entry).await? {
            ProposalAnswered::Answered { .. } => Ok(()),
            ProposalAnswered::AlreadyAnswered(state) => {
                Err(ProposalError::AlreadyAnswered { id, state })
            }
            ProposalAnswered::NotFound => Err(ProposalError::NotFound(id)),
        }
    }

    /// A waiting proposal, its items checked again, and those that no longer pass.
    async fn waiting_proposal(
        &self,
        store: &Store,
        id: ProposalId,
    ) -> Result<
        (
            WaitingProposal,
            Vec<(usize, ProposedConnection)>,
            Vec<ItemRefusal>,
        ),
        ProposalError,
    > {
        let stored = store
            .proposal(id)
            .await?
            .ok_or(ProposalError::NotFound(id))?;
        match stored.state {
            ProposalState::Waiting => {}
            state @ (ProposalState::Accepted | ProposalState::Refused) => {
                return Err(ProposalError::AlreadyAnswered { id, state });
            }
        }
        let mut proposed = Vec::with_capacity(stored.items.len());
        let mut unreadable = Vec::new();
        for (item, body) in &stored.items {
            let checked = serde_json::from_str::<serde_json::Value>(body)
                .map_err(|_| {
                    vec![spelaionssh_config::ItemProblem {
                        field: None,
                        rule: spelaionssh_config::ProposalRule::NotAnObject,
                    }]
                })
                .and_then(|value| check_proposed(&value));
            match checked {
                Ok(connection) => proposed.push((*item, connection)),
                Err(problems) => unreadable.push(ItemRefusal {
                    item: *item,
                    problems,
                }),
            }
        }
        let proposal = WaitingProposal {
            id: stored.id,
            client: stored.client,
            default_destination: default_destination(&local_date(stored.received_at)),
            received_at: stored.received_at,
            connections: stored.items.len(),
        };
        Ok((proposal, proposed, unreadable))
    }
}

/// The file a personal connection is written to, as `save_import` names it.
fn server_file(servers: &std::path::Path, key: &ConnectionKey) -> std::path::PathBuf {
    let mut path = servers.to_path_buf();
    let mut parts = key.id.as_str().split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_some() {
            path.push(part);
        } else {
            path.push(format!("{part}.toml"));
        }
    }
    path
}

/// The app's hold on the proposals (ADR-035 §6, §8): the store's file in the personal folder,
/// so the app reaches the proposals and the marks without depending on the store. Every rule is
/// the [`Core`]'s methods above; this only carries the store to them.
#[derive(Debug, Clone)]
pub struct Proposals {
    store: Store,
}

impl Proposals {
    /// Opens `ssh/state.db` in the personal folder `personal`.
    pub async fn open(personal: &std::path::Path) -> Result<Self, StoreError> {
        Ok(Self {
            store: Store::open(personal.join("ssh").join(spelaionssh_store::FILE_NAME)).await?,
        })
    }

    /// The proposals waiting for the person's review, the oldest first.
    pub async fn waiting(&self, core: &Core) -> Result<Vec<WaitingProposal>, ProposalError> {
        core.waiting_proposals(&self.store).await
    }

    /// A waiting proposal's review for `destination` (its default one when `None`).
    pub async fn review(
        &self,
        core: &Core,
        id: ProposalId,
        destination: Option<&str>,
    ) -> Result<ProposalToReview, ProposalError> {
        core.proposal_review(&self.store, id, destination).await
    }

    /// The person accepts a waiting proposal into `destination`, adding the items `ticked`.
    pub async fn accept(
        &self,
        core: &Core,
        id: ProposalId,
        destination: &str,
        ticked: &BTreeSet<usize>,
    ) -> Result<ProposalAccepted, ProposalError> {
        core.accept_proposal(&self.store, id, destination, ticked)
            .await
    }

    /// The person refuses a waiting proposal whole.
    pub async fn refuse(&self, core: &Core, id: ProposalId) -> Result<(), ProposalError> {
        core.refuse_proposal(&self.store, id).await
    }

    /// Every connection marked as added from a proposal, with its mark (ADR-035 §8).
    pub async fn marks(&self) -> Result<Vec<(ConnectionKey, ProposalOrigin)>, StoreError> {
        Ok(self
            .store
            .proposal_origins()
            .await?
            .iter()
            .map(|(connection, origin)| (crate::workspace::connection_key(connection), *origin))
            .collect())
    }

    /// The proposal a connection was added from, unless the person cleared the mark.
    pub async fn mark(
        &self,
        core: &Core,
        key: &ConnectionKey,
    ) -> Result<Option<ProposalOrigin>, StoreError> {
        core.proposal_origin(&self.store, key).await
    }

    /// Clears the mark of the proposal a connection was added from.
    pub async fn clear_mark(&self, core: &Core, key: &ConnectionKey) -> Result<(), StoreError> {
        core.clear_proposal_origin(&self.store, key).await
    }
}
