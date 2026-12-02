//! Everything that happens with a connection: terminal sessions, input groups, the file client
//! and the transfer queue, port forwards, agent access and the audit. It does not depend on
//! Tauri.
//!
//! # What is here today
//!
//! Only the crate's contract with its adapters, the desktop app and the MCP server
//! (`docs/contracts.md`): a session's identity and lifecycle ([`session`]), how its output
//! reaches a view and how a view holds it back ([`view`]), what the core announces
//! ([`event`]), and the translation of a resolved route into what the transport takes
//! ([`route`]). The session manager itself arrives with its own items.
//!
//! # Rules this crate guarantees
//!
//! - All security is here or below: no adapter decides whether a host key, a team folder's
//!   change or an agent's call is acceptable.
//! - A session belongs to no window. Views attach and detach; the session goes on.
//! - A lifecycle is one enum with its transitions in one place
//!   ([`SessionState::may_become`]).
//! - Nothing the person typed or ran is ever sent again by the core.

pub mod event;
pub mod route;
pub mod session;
pub mod view;

pub use event::CoreEvent;
pub use session::{
    ConnectStage, DisconnectReason, Failure, FailureKind, GroupId, SessionId, SessionKind,
    SessionState, TerminalSize, ViewId,
};
pub use view::{
    BATCH_MAX_BYTES, HIGH_WATER_BYTES, InputOrigin, OutputBatch, RECENT_OUTPUT_DEFAULT_BYTES,
    ViewGone, ViewSink, over_high_water,
};

/// What an adapter needs of the crates below, so it depends on the core alone for them.
pub use spelaion_transport::{
    HostInfo, Interaction, KeyPassphraseAnswer, NonInteractive, Secret, SecretRequest,
};
pub use spelaionssh_config::{ConnectionKey, FieldChange, ResolveError};
