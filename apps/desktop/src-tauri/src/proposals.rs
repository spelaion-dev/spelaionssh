//! Connections agents propose, reviewed and added by the person (ADR-035 §6 and §8, SSH-276):
//! the waiting proposals the MCP agents page lists, a proposal's review for a destination,
//! adding the ticked connections or refusing the proposal, and the mark of a connection added
//! from one. Every rule is the core's (`spelaionssh_core::proposals`): what is flagged, what is
//! ticked by default, which id a connection gets, what is written. These commands only
//! translate, and tell every window when the proposals or the marks changed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    DestinationProblem, Inherited, ProposalRule, ResolvedEndpoint, ReviewEnvironment, ReviewFlag,
    ReviewedConnection, personal_folder,
};
use spelaionssh_core::proposals::{
    NotAdded, ProposalError, ProposalId, ProposalState, ProposalToReview, Proposals,
    WaitingProposal,
};
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::connections::{ConnectionKeyItem, ConnectionsChanged, EnvironmentNameItem, ToneItem};
use crate::error::{CmdResult, CommandError};
use crate::left::{ClearedItem, cleared_items};
use crate::reasons::ReasonItem;
use crate::refusals::IdProblemItem;
use crate::sessions::Sessions;

/// The app's hold on the proposals; none without a personal folder or a store that opens, and
/// then no proposal is listed. The personal folder is kept to name a folder file inside it from
/// there (`servers/prod/_folder.toml`).
pub struct ProposalsState {
    proposals: Option<Proposals>,
    personal: Option<PathBuf>,
}

impl ProposalsState {
    pub(crate) fn start() -> Self {
        let personal = personal_folder();
        let proposals = personal.clone().and_then(|personal| {
            tauri::async_runtime::block_on(async move { Proposals::open(&personal).await.ok() })
        });
        Self {
            proposals,
            personal,
        }
    }
}

/// The waiting proposals or a connection's mark changed (an agent proposed, the person
/// answered, a mark was cleared): every window reads them again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ProposalsChanged;

/// A proposal waiting for the person's review, as the MCP agents page lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WaitingProposalItem {
    pub id: u32,
    /// The agent's client, as it named itself.
    pub client: String,
    /// When it was received, in milliseconds since the Unix epoch.
    pub received_at_ms: f64,
    /// How many connections it proposes.
    pub connections: u32,
    /// Where its connections go unless the person picks another folder.
    pub default_destination: String,
}

impl From<WaitingProposal> for WaitingProposalItem {
    fn from(proposal: WaitingProposal) -> Self {
        Self {
            id: id_item(proposal.id),
            client: proposal.client,
            received_at_ms: millis(proposal.received_at),
            connections: count(proposal.connections),
            default_destination: proposal.default_destination,
        }
    }
}

/// A proposal and its review for a destination of the personal `servers/`.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProposalReviewItem {
    pub proposal: WaitingProposalItem,
    /// The folder of the personal `servers/` the connections would go to.
    pub destination: String,
    /// In the order of the agent's call.
    pub connections: Vec<ReviewedConnectionItem>,
    /// The numbers of the items stored that no longer pass the rules: left out, never written.
    pub unreadable: Vec<u32>,
}

/// One proposed connection as the person reviews it, as the core built it.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviewedConnectionItem {
    /// Its number in the agent's call, counted from 1.
    pub item: u32,
    /// The id the core chose for it under `servers/`, its folders included.
    pub id: String,
    /// Its name as the tree would show it.
    pub name: String,
    /// The network profile it names, by name; `null` for none.
    pub profile: Option<String>,
    /// What it would reach, resolved there, or why it does not resolve.
    pub reaches: ReachesItem,
    pub environment: ReviewEnvironmentItem,
    pub flags: Vec<ReviewFlagItem>,
    /// Ticked in the review unless something is flagged.
    pub ticked: bool,
}

/// What a proposed connection would reach where it would be written.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReachesItem {
    Ssh {
        host: String,
        port: u16,
        user: String,
        /// The way there, in order: a proxy's `host:port`, then each jump server's
        /// `user@host:port`. Empty for a direct connection.
        route: Vec<String>,
    },
    Telnet {
        host: String,
        port: u16,
        route: Vec<String>,
    },
    /// It does not resolve there: why, as a command's error.
    NotResolved { error: CommandError },
}

/// A proposed connection's environment type where it would be written.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReviewEnvironmentItem {
    Type {
        id: String,
        name: EnvironmentNameItem,
        tone: ToneItem,
        guarded: bool,
    },
    /// Neither it nor a folder above names one.
    None,
    /// It names a type the person does not have: guarded, as everywhere.
    Unknown { id: String },
    /// A file of types does not load: guarded, as everywhere.
    CannotBeTold,
}

impl From<ReviewEnvironment> for ReviewEnvironmentItem {
    fn from(environment: ReviewEnvironment) -> Self {
        match environment {
            ReviewEnvironment::Type(environment) => Self::Type {
                id: environment.id,
                name: environment.name.into(),
                tone: environment.tone.into(),
                guarded: environment.guarded,
            },
            ReviewEnvironment::None => Self::None,
            ReviewEnvironment::Unknown { id } => Self::Unknown { id },
            ReviewEnvironment::CannotBeTold => Self::CannotBeTold,
        }
    }
}

/// What the review flags on a connection (ADR-035 §6), each with what the page needs to word
/// it. `from` is the folder file a value is inherited from; `null` when the core could not tell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ReviewFlagItem {
    /// It would send the password this reference names (`keychain:directory`): the reference
    /// only, never a value.
    Password {
        reference: String,
        from: Option<String>,
    },
    AgentForwarding {
        from: Option<String>,
    },
    X11 {
        from: Option<String>,
    },
    LoginCommands {
        count: u32,
        from: Option<String>,
    },
    Command {
        from: Option<String>,
    },
    /// One of the person's tools runs before it connects.
    BeforeConnect {
        tool: String,
        from: Option<String>,
    },
    /// The person's network profile it goes through runs a program before its route opens.
    RunsProfileProgram {
        profile: String,
        program: String,
    },
    /// Forwards that start with its sessions, by the port each listens on.
    ForwardsWithSession {
        ports: Vec<u16>,
        from: Option<String>,
    },
    /// A tool that opens when it is opened.
    ToolOpens {
        tool: String,
        from: Option<String>,
    },
    /// The same host and port as one of the person's connections.
    SameHostAndPort {
        connection: ConnectionKeyItem,
    },
    /// The same name as one of the person's connections, on another host.
    SameName {
        connection: ConnectionKeyItem,
    },
    UnknownProfile {
        name: String,
    },
    UnknownType {
        id: String,
    },
    NoType,
    TypeCannotBeTold,
    /// A `${user.…}` variable the person has not given a value.
    MissingVariable {
        name: String,
    },
}

/// The folder file a value comes from: from the personal folder when it is inside it, with `/`
/// between its parts; whole otherwise; nothing when the core could not tell.
fn from_text(from: &Path, personal: Option<&Path>) -> Option<String> {
    if from.as_os_str().is_empty() {
        return None;
    }
    Some(
        match personal.and_then(|personal| from.strip_prefix(personal).ok()) {
            Some(inside) => inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/"),
            None => from.display().to_string(),
        },
    )
}

impl ReviewFlagItem {
    fn of(flag: &ReviewFlag, personal: Option<&Path>) -> Self {
        let from_text = |from: &Path| from_text(from, personal);
        match flag {
            ReviewFlag::Inherits(inherited) => match inherited {
                Inherited::Password { reference, from } => Self::Password {
                    reference: reference.clone(),
                    from: from_text(from),
                },
                Inherited::AgentForwarding { from } => Self::AgentForwarding {
                    from: from_text(from),
                },
                Inherited::X11 { from } => Self::X11 {
                    from: from_text(from),
                },
                Inherited::LoginCommands { count: n, from } => Self::LoginCommands {
                    count: count(*n),
                    from: from_text(from),
                },
                Inherited::Command { from } => Self::Command {
                    from: from_text(from),
                },
                Inherited::BeforeConnect { tool, from } => Self::BeforeConnect {
                    tool: tool.clone(),
                    from: from_text(from),
                },
                Inherited::ForwardsWithSession { ports, from } => Self::ForwardsWithSession {
                    ports: ports.clone(),
                    from: from_text(from),
                },
                Inherited::ToolOpens { tool, from } => Self::ToolOpens {
                    tool: tool.clone(),
                    from: from_text(from),
                },
            },
            ReviewFlag::RunsProfileProgram { profile, program } => Self::RunsProfileProgram {
                profile: profile.clone(),
                program: program.clone(),
            },
            ReviewFlag::SameHostAndPort(key) => Self::SameHostAndPort {
                connection: key.into(),
            },
            ReviewFlag::SameName(key) => Self::SameName {
                connection: key.into(),
            },
            ReviewFlag::UnknownProfile(name) => Self::UnknownProfile { name: name.clone() },
            ReviewFlag::UnknownType(id) => Self::UnknownType { id: id.clone() },
            ReviewFlag::NoType => Self::NoType,
            ReviewFlag::TypeCannotBeTold => Self::TypeCannotBeTold,
            ReviewFlag::MissingVariable(name) => Self::MissingVariable { name: name.clone() },
        }
    }
}

fn reviewed(connection: ReviewedConnection, personal: Option<&Path>) -> ReviewedConnectionItem {
    let ticked = connection.ticked_by_default();
    let name = connection.server.name.clone().unwrap_or_else(|| {
        connection
            .key
            .id
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned()
    });
    let reaches = match connection.resolved {
        Ok(resolved) => {
            let route: Vec<String> = resolved
                .route
                .proxy
                .iter()
                .map(|proxy| format!("{}:{}", proxy.host, proxy.port))
                .chain(
                    resolved
                        .route
                        .hops
                        .iter()
                        .map(|hop| format!("{}@{}:{}", hop.user, hop.host, hop.port)),
                )
                .collect();
            match resolved.endpoint {
                ResolvedEndpoint::Ssh { server } => ReachesItem::Ssh {
                    host: server.host,
                    port: server.port,
                    user: server.user,
                    route,
                },
                ResolvedEndpoint::Telnet { host, port } => {
                    ReachesItem::Telnet { host, port, route }
                }
            }
        }
        Err(error) => ReachesItem::NotResolved {
            error: crate::reasons::resolve(error)
                .into_error(|reason| CommandError::NotOpened { reason }),
        },
    };
    ReviewedConnectionItem {
        item: count(connection.item),
        id: connection.key.id.to_string(),
        name,
        profile: connection
            .server
            .tunnel
            .clone()
            .filter(|profile| !profile.trim().is_empty()),
        reaches,
        environment: connection.environment.into(),
        flags: connection
            .flags
            .iter()
            .map(|flag| ReviewFlagItem::of(flag, personal))
            .collect(),
        ticked,
    }
}

impl ProposalReviewItem {
    fn of(review: ProposalToReview, personal: Option<&Path>) -> Self {
        Self {
            proposal: review.proposal.into(),
            destination: review.review.destination,
            connections: review
                .review
                .connections
                .into_iter()
                .map(|connection| reviewed(connection, personal))
                .collect(),
            unreadable: review
                .unreadable
                .iter()
                .map(|refusal| count(refusal.item))
                .collect(),
        }
    }
}

/// What adding the ticked connections did.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProposalAcceptedItem {
    /// The connections written, each marked as added from the proposal.
    pub added: Vec<ConnectionKeyItem>,
    /// The ticked items not written, with why.
    pub not_added: Vec<NotAddedEntryItem>,
    /// What earlier servers left at the paths of those added, removed before writing them.
    pub cleared: Vec<ClearedItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NotAddedEntryItem {
    /// Its number in the agent's call.
    pub item: u32,
    pub why: NotAddedItem,
}

/// Why a connection the person ticked was not added, for the page to word in its language.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotAddedItem {
    /// A file of the id the review chose appeared meanwhile: it is kept, never replaced.
    Kept,
    /// Writing its file failed: why, as a command's error.
    NotWritten { error: CommandError },
    /// Writing reported nothing of its file: counted as not added.
    Missing,
}

impl From<NotAdded> for NotAddedItem {
    fn from(why: NotAdded) -> Self {
        match why {
            NotAdded::Kept => Self::Kept,
            NotAdded::NotWritten(error) => Self::NotWritten {
                error: crate::import_from::not_written(error),
            },
            NotAdded::Missing => Self::Missing,
        }
    }
}

/// A connection marked as added from a proposal (ADR-035 §8).
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProposalMarkItem {
    pub key: ConnectionKeyItem,
    /// When it was added, in milliseconds since the Unix epoch.
    pub added_at_ms: f64,
}

/// A proposal's state, as a refusal to answer it again says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProposalStateItem {
    Waiting,
    Accepted,
    Refused,
}

impl From<ProposalState> for ProposalStateItem {
    fn from(state: ProposalState) -> Self {
        match state {
            ProposalState::Waiting => Self::Waiting,
            ProposalState::Accepted => Self::Accepted,
            ProposalState::Refused => Self::Refused,
        }
    }
}

/// Why a destination typed in the review cannot hold the proposal's connections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DestinationRuleItem {
    /// It starts with `/`: a folder of `servers/` is written relative to it.
    Absolute,
    /// It is not a folder's path: why, as an id's problem.
    NotAFolder { problem: IdProblemItem },
    /// A part starts with `_`, which is a folder's own file.
    Underscore,
    /// It is more than 8 folders deep.
    TooDeep,
    /// Another of the configuration's rules, in its words.
    Other { rule: String },
}

impl From<ProposalRule> for DestinationRuleItem {
    fn from(rule: ProposalRule) -> Self {
        match rule {
            ProposalRule::FolderAbsolute => Self::Absolute,
            ProposalRule::NotAFolder(problem) => Self::NotAFolder {
                problem: problem.into(),
            },
            ProposalRule::FolderUnderscore => Self::Underscore,
            ProposalRule::FolderTooDeep => Self::TooDeep,
            // A destination is only checked as a folder path: these are an item's.
            rule @ (ProposalRule::NotAnObject
            | ProposalRule::NotAllowed
            | ProposalRule::RunsOrActs
            | ProposalRule::Secret
            | ProposalRule::Weakens
            | ProposalRule::AgentAccess
            | ProposalRule::LocalShell
            | ProposalRule::Missing
            | ProposalRule::NotText
            | ProposalRule::Empty
            | ProposalRule::ControlCharacter
            | ProposalRule::TooLong { .. }
            | ProposalRule::TooMany { .. }
            | ProposalRule::NotAList
            | ProposalRule::NotAHost
            | ProposalRule::NotAPort
            | ProposalRule::NotAProtocol
            | ProposalRule::NotAUser
            | ProposalRule::NotAMethod
            | ProposalRule::NotAKeyVariable
            | ProposalRule::NotAProfileName
            | ProposalRule::NotATypeName
            | ProposalRule::NotForTelnet
            | ProposalRule::Duplicate { .. }) => Self::Other {
                rule: rule.to_string(),
            },
        }
    }
}

/// Why the review or an answer could not be done, as a command's error.
fn proposal_error(error: ProposalError, wrap: fn(ReasonItem) -> CommandError) -> CommandError {
    match error {
        ProposalError::NotFound(_) => wrap(ReasonItem::NoProposal),
        ProposalError::AlreadyAnswered { state, .. } => wrap(ReasonItem::ProposalAnswered {
            state: state.into(),
        }),
        ProposalError::Destination(DestinationProblem::NotAFolder { destination, rule }) => {
            wrap(ReasonItem::ProposalDestination {
                destination,
                rule: rule.into(),
            })
        }
        ProposalError::Store(error) => wrap(crate::reasons::store(error)),
    }
}

fn held<'a>(state: &'a State<'_, ProposalsState>) -> CmdResult<&'a Proposals> {
    state
        .proposals
        .as_ref()
        .ok_or(CommandError::NoPersonalFolder)
}

fn sessions<'a>(state: &'a State<'_, Option<Sessions>>) -> CmdResult<&'a Sessions> {
    state.as_ref().ok_or(CommandError::NoPersonalFolder)
}

fn id_item(id: ProposalId) -> u32 {
    u32::try_from(id.0).unwrap_or(u32::MAX)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn millis(at: SystemTime) -> f64 {
    at.duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as f64)
        .unwrap_or(0.0)
}

/// The proposals waiting for the person's review, the oldest first.
#[command]
pub async fn waiting_proposals(
    proposals: State<'_, ProposalsState>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<WaitingProposalItem>> {
    let core = sessions(&state)?.core();
    let waiting = held(&proposals)?
        .waiting(&core)
        .await
        .map_err(|error| proposal_error(error, crate::reasons::unreadable))?;
    Ok(waiting.into_iter().map(Into::into).collect())
}

/// A waiting proposal's review for `destination`, a folder of the personal `servers/` (its
/// default one when `null`), with the files read again first. Nothing is written.
#[command]
pub async fn proposal_review(
    id: u32,
    destination: Option<String>,
    proposals: State<'_, ProposalsState>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ProposalReviewItem> {
    let core = sessions(&state)?.reloaded_core()?;
    let review = held(&proposals)?
        .review(&core, ProposalId(u64::from(id)), destination.as_deref())
        .await
        .map_err(|error| proposal_error(error, crate::reasons::unreadable))?;
    Ok(ProposalReviewItem::of(
        review,
        proposals.personal.as_deref(),
    ))
}

/// Adds the items `ticked` of a waiting proposal into `destination`, as the core decides: new
/// files only, agent access off, each marked as added from it. The proposal is answered.
#[command]
pub async fn accept_proposal(
    id: u32,
    destination: String,
    ticked: Vec<u32>,
    app: AppHandle,
    proposals: State<'_, ProposalsState>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ProposalAcceptedItem> {
    let sessions = sessions(&state)?;
    let core = sessions.reloaded_core()?;
    let ticked: BTreeSet<usize> = ticked
        .into_iter()
        .filter_map(|item| usize::try_from(item).ok())
        .collect();
    let accepted = held(&proposals)?
        .accept(&core, ProposalId(u64::from(id)), &destination, &ticked)
        .await;
    sessions.reloaded_core()?;
    let accepted = accepted.map_err(|error| proposal_error(error, crate::reasons::not_saved))?;
    let _ = ProposalsChanged.emit(&app);
    let _ = ConnectionsChanged.emit(&app);
    Ok(ProposalAcceptedItem {
        cleared: cleared_items(&accepted.cleared),
        added: accepted.added.iter().map(ConnectionKeyItem::from).collect(),
        not_added: accepted
            .not_added
            .into_iter()
            .map(|(item, why)| NotAddedEntryItem {
                item: count(item),
                why: why.into(),
            })
            .collect(),
    })
}

/// Refuses a waiting proposal whole: nothing is written.
#[command]
pub async fn refuse_proposal(
    id: u32,
    app: AppHandle,
    proposals: State<'_, ProposalsState>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let core = sessions(&state)?.core();
    held(&proposals)?
        .refuse(&core, ProposalId(u64::from(id)))
        .await
        .map_err(|error| proposal_error(error, crate::reasons::not_saved))?;
    let _ = ProposalsChanged.emit(&app);
    Ok(())
}

/// Every connection marked as added from a proposal.
#[command]
pub async fn proposal_marks(
    proposals: State<'_, ProposalsState>,
) -> CmdResult<Vec<ProposalMarkItem>> {
    let marks = held(&proposals)?
        .marks()
        .await
        .map_err(|error| crate::reasons::unreadable(crate::reasons::store(error)))?;
    Ok(marks
        .iter()
        .map(|(key, origin)| ProposalMarkItem {
            key: key.into(),
            added_at_ms: millis(origin.added_at),
        })
        .collect())
}

/// Clears a connection's mark of the proposal it was added from.
#[command]
pub async fn clear_proposal_mark(
    key: ConnectionKeyItem,
    app: AppHandle,
    proposals: State<'_, ProposalsState>,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let core = sessions(&state)?.core();
    held(&proposals)?
        .clear_mark(&core, &key.into())
        .await
        .map_err(|error| crate::reasons::not_saved(crate::reasons::store(error)))?;
    let _ = ProposalsChanged.emit(&app);
    Ok(())
}

/// How often the waiting proposals are read for a change another program made.
const WATCH_INTERVAL: Duration = Duration::from_secs(2);

/// Every few seconds, tells every window when the waiting proposals changed: `spelaionssh
/// mcp`, another program, writes them while the app runs, and the app says so with no dialog
/// of its own. Only their ids are compared.
pub fn watch(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("proposals-watch".into())
        .spawn(move || {
            let mut last: Option<Vec<ProposalId>> = None;
            loop {
                let now = tauri::async_runtime::block_on(waiting_ids(&app));
                if now.is_some() && now != last {
                    if last.is_some() {
                        let _ = ProposalsChanged.emit(&app);
                    }
                    last = now;
                }
                std::thread::sleep(WATCH_INTERVAL);
            }
        });
    if let Err(error) = spawned {
        eprintln!("could not watch the proposals: {error}");
    }
}

async fn waiting_ids(app: &AppHandle) -> Option<Vec<ProposalId>> {
    let proposals = app.try_state::<ProposalsState>()?.proposals.clone()?;
    let core = app
        .try_state::<Option<Sessions>>()?
        .inner()
        .as_ref()
        .map(Sessions::core)?;
    proposals
        .waiting(&core)
        .await
        .ok()
        .map(|waiting| waiting.iter().map(|proposal| proposal.id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flag_names_the_folder_file_it_comes_from_or_nothing() {
        let flag = ReviewFlag::Inherits(Inherited::Password {
            reference: "keychain:directory".into(),
            from: "/home/ana/ssh/servers/prod/_folder.toml".into(),
        });
        assert_eq!(
            ReviewFlagItem::of(&flag, Some(Path::new("/home/ana/ssh"))),
            ReviewFlagItem::Password {
                reference: "keychain:directory".into(),
                from: Some("servers/prod/_folder.toml".into()),
            }
        );
        // Outside the personal folder, or with none, the whole path.
        assert_eq!(
            ReviewFlagItem::of(&flag, Some(Path::new("/home/bob"))),
            ReviewFlagItem::Password {
                reference: "keychain:directory".into(),
                from: Some(
                    Path::new("/home/ana/ssh/servers/prod/_folder.toml")
                        .display()
                        .to_string()
                ),
            }
        );
        let unknown = ReviewFlag::Inherits(Inherited::X11 {
            from: Default::default(),
        });
        assert_eq!(
            ReviewFlagItem::of(&unknown, Some(Path::new("/home/ana/ssh"))),
            ReviewFlagItem::X11 { from: None }
        );
    }

    #[test]
    fn a_destination_that_is_no_folder_says_why_as_a_value() {
        let problem = spelaionssh_config::check_destination("/etc").unwrap_err();
        let DestinationProblem::NotAFolder { destination, rule } = problem;
        assert_eq!(destination, "/etc");
        assert_eq!(
            DestinationRuleItem::from(rule),
            DestinationRuleItem::Absolute
        );
        // A folder inside it that starts with `_`: the proposals' own rule.
        let DestinationProblem::NotAFolder { rule, .. } =
            spelaionssh_config::check_destination("_x/agents").unwrap_err();
        assert_eq!(
            DestinationRuleItem::from(rule),
            DestinationRuleItem::Underscore
        );
        // The last folder starting with `_` breaks the rules of an id first, and says which.
        let DestinationProblem::NotAFolder { rule, .. } =
            spelaionssh_config::check_destination("agents/_x").unwrap_err();
        assert_eq!(
            DestinationRuleItem::from(rule),
            DestinationRuleItem::NotAFolder {
                problem: IdProblemItem::Underscore
            }
        );
    }

    #[test]
    fn an_answer_to_a_proposal_answered_before_says_how_it_was_answered() {
        assert_eq!(
            proposal_error(
                ProposalError::AlreadyAnswered {
                    id: ProposalId(3),
                    state: ProposalState::Refused,
                },
                crate::reasons::not_saved,
            ),
            CommandError::NotSaved {
                reason: ReasonItem::ProposalAnswered {
                    state: ProposalStateItem::Refused
                }
            }
        );
        assert_eq!(
            proposal_error(
                ProposalError::NotFound(ProposalId(9)),
                crate::reasons::unreadable
            ),
            CommandError::Unreadable {
                reason: ReasonItem::NoProposal
            }
        );
    }
}
