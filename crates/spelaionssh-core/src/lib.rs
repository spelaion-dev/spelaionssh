//! Everything that happens with a connection: terminal sessions, input groups, the file client
//! and the transfer queue, port forwards, agent access and the audit. It does not depend on
//! Tauri.
//!
//! # What is here today
//!
//! The [`Core`] the adapters drive, the desktop app and the MCP server (`docs/contracts.md`):
//! SSH sessions with a shell and a PTY, each an actor of its own, and the views attached to
//! them. Around it, the crate's contract: a session's identity and lifecycle ([`session`]),
//! how its output reaches a view and how a view holds it back ([`view`]), what the core
//! announces ([`event`]), and the translation of a resolved route into what the transport
//! takes ([`route`]); input groups ([`groups`], ADR-009). Files, forwards and the rest arrive
//! with their own items.
//!
//! # Rules this crate guarantees
//!
//! - All security is here or below: no adapter decides whether a host key, a team folder's
//!   change or an agent's call is acceptable.
//! - A session belongs to no window. Views attach and detach; the session goes on.
//! - A lifecycle is one enum with its transitions in one place
//!   ([`SessionState::may_become`]).
//! - Nothing the person typed or ran is ever sent again by the core.

mod actor;
pub mod agent_shells;
pub mod agents;
mod agents_inside;
pub mod agents_work;
mod answers;
pub mod approval;
pub mod at_hand;
mod audit_clear;
pub mod audit_export;
mod before_connect;
mod charset;
pub mod check;
pub mod command_bar;
pub mod compare;
mod connection_log;
mod container_shell;
pub mod containers;
mod core;
pub mod edits;
mod entries;
pub mod event;
mod failures;
mod file_times;
pub mod files;
mod first_size;
pub mod folders;
pub mod forwards;
pub mod groups;
mod held;
pub mod keys;
pub mod kube;
mod left;
pub mod local;
pub mod local_files;
mod login_commands;
pub mod onboarding;
mod output;
mod pacing;
pub mod prompt;
pub mod proposals;
pub mod route;
mod routes;
pub mod runner;
pub mod running;
mod said;
pub mod saved_secrets;
mod screen;
pub mod secrets;
mod server_figures;
pub mod session;
mod session_forwards;
mod session_log;
mod settle;
pub mod snippets;
#[cfg(test)]
mod stand_in;
pub mod start_directory;
pub mod sync;
mod telnet;
pub mod tools;
pub mod transfer;
pub mod transfers;
pub mod typed;
pub mod under_way;
pub mod unlocked;
pub mod view;
mod views;
pub mod workspace;
pub mod x_server;

pub use crate::core::{CheckError, Core, HeldWork, PersonAction, Subscription};
pub use check::{CheckOutcome, CheckPart, CheckStep, ConnectionCheck};
pub use command_bar::{LineError, LineSent, Sending};
pub use connection_log::LogLine;
pub use event::{CoreEvent, SessionNotice, StartDirectoryProblem};
pub use failures::{Unreached, key_failure};
pub use groups::{GroupError, InputGroup, Joining};
pub use held::HereFile;
pub use left::import_connections;
pub use prompt::{Answer, AnswerError, Asker, AskerGone, Prompt, PromptId, Prompts, Question};
pub use said::Said;
pub use server_figures::{Figures, MemoryFigures, NoFigures, ServerFigures};
pub use session::{
    AlgorithmFailure, BeforeConnectProblem, CertificateFailure, ChannelAsked, ChannelStepFailure,
    ConnectFailure, ConnectStage, DisconnectReason, FailedHop, FailedPlace, Failure, FailureKind,
    GroupId, HopCommandFailure, HopFailure, HopKeyExchange, HostKeyOffer, HostKeyOfferPlace,
    HostKeyPart, HostLineFailure, KeyFailure, KeychainFailure, LegacySwitchFailure, LifeId,
    LoginPart, LoginTried, ProgramHow, ProxyProblem, RouteFailure, SavedContainerBy,
    SavedContainerProblem, SecretFailure, SecretProgram, SecretWhose, SessionId, SessionKind,
    SessionState, SessionSummary, StoredKey, TerminalSize, ViewId,
};
pub use typed::{KeptForServer, TypedPasswords};
pub use unlocked::UnlockedKeys;
pub use view::{
    BATCH_MAX_BYTES, HIGH_WATER_BYTES, InputOrigin, OutputBatch, RECENT_OUTPUT_DEFAULT_BYTES,
    ViewGone, ViewSink, over_high_water,
};

/// What an adapter needs of the crates below, so it depends on the core alone for them.
pub use spelaion_transport::{
    AgentError, AgentKey, AgentKind, AgentState, AnotherConnection, AuthorityKeyProblem, HostInfo,
    HostPatterns, HostsFile, HostsProblem, Interaction, KdfSetting, KeyCurve, KeyDescription,
    KeyFile, KeyFileError, KeyFileFormat, KeyFormats, KeyKind, KeyPassphraseAnswer, KeyProblem,
    KeyType, KnownHostLine, KnownHosts, KnownHostsError, KnownHostsListing, LineKind, LoadedKey,
    MadeKey, NewKey, NonInteractive, OpensshKdf, PasswordHop, PpkKdf, PublicFormat, RSA_SIZES,
    Secret, SecretRequest, ToolBeforeConnecting, add_key_file, agent_state, change_comment,
    change_passphrase, default_comment, generate, load_key, public_line, save_as_openssh,
    save_as_ppk, save_public_key,
};
pub use spelaionssh_config::{Config, ConnectionKey, FieldChange, ResolveError};
pub use spelaionssh_store::StoreError;
