//! What a command answers when it fails, generated to TypeScript like everything else that
//! crosses to the page. What the page must tell apart is a variant, never a message to search
//! in (`docs/contracts.md`, "Errors"); its text comes from the page's translations.

use serde::Serialize;

/// What every command returns.
pub type CmdResult<T> = Result<T, CommandError>;

/// Why a command failed. `kind` tells the variants apart on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type, thiserror::Error)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CommandError {
    /// The command panicked: a bug. The page shows it as an internal error, and the app goes on
    /// answering every command, this one included.
    #[error("internal error in the command {command}")]
    Internal {
        /// The command's name, as the page invoked it (`list_connections`).
        command: String,
    },
}
