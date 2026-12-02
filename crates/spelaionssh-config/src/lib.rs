//! The connections' files: model, folders and inheritance, team folders and the personal layer,
//! trust and its snapshots, per-person variables, secret references, validation and `check`,
//! imports and exports. No network.
//!
//! # What is here today
//!
//! Only the crate's contract with the core (`docs/contracts.md`): what identifies a connection
//! ([`ConnectionKey`]), what resolving one gives ([`ResolvedConnection`]) and how it can be
//! refused ([`ResolveError`]). The files' schema, and so the loading and the resolving, arrive
//! with ADR-008's schema.
//!
//! # Rules this crate guarantees
//!
//! - It never holds a secret's value: a password is a [`SecretRef`], read by the core when
//!   connecting. So `spelaionssh check`, which uses only this crate, cannot read one.
//! - Nothing of a team folder is resolved until the folder is trusted and the item is as it was
//!   when trusted ([`ResolveError::Untrusted`], [`ResolveError::NeedsReview`]): no variable is
//!   replaced and no secret reference is given out.
//! - It does not depend on the transport: the core translates a [`ResolvedRoute`] into what the
//!   transport takes.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A connection's id inside its layer: its path there without the extension, with `/` between
/// folders (`prod/web-1`). It never holds the team folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConnectionId(String);

impl ConnectionId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConnectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The canonical path of a team folder's root (the directory that holds `.spelaion/`). A
/// repository's files cannot choose it, so it is safe to name trust and keychain entries by it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FolderRoot(PathBuf);

impl FolderRoot {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self(root.into())
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl fmt::Display for FolderRoot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.display())
    }
}

/// What identifies a connection: its team folder (none for a personal one) and its id. Every
/// call that takes a connection takes this pair; two folders may hold the same id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ConnectionKey {
    pub folder: Option<FolderRoot>,
    pub id: ConnectionId,
}

impl ConnectionKey {
    pub fn personal(id: ConnectionId) -> Self {
        Self { folder: None, id }
    }

    pub fn in_folder(folder: FolderRoot, id: ConnectionId) -> Self {
        Self {
            folder: Some(folder),
            id,
        }
    }
}

impl fmt::Display for ConnectionKey {
    /// `~/id` for a personal connection, `id (in <folder>)` for a team's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.folder {
            None => write!(f, "~/{}", self.id),
            Some(folder) => write!(f, "{} (in {folder})", self.id),
        }
    }
}

/// The fixed palette that tells environments apart. Red is production.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    #[default]
    Neutral,
    Green,
    Blue,
    Amber,
    Red,
}

/// What an agent may do on a connection (ADR-011). Everything is off unless the personal
/// layer turns it on; a team folder cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentAccess {
    pub run_commands: bool,
    pub read_files: bool,
    pub write_files: bool,
}

impl AgentAccess {
    /// Whether agents see the connection at all.
    pub fn any(self) -> bool {
        self.run_commands || self.read_files || self.write_files
    }
}

/// Where a secret's value is, never the value (ADR-008).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SecretRef {
    /// An entry of the system's keychain. `entry` is its full name, already made unique: a
    /// team folder's entries carry that folder's path, so two repositories never share one.
    Keychain { entry: String },
    /// Asked every time, never stored.
    Prompt,
    /// An environment variable of the app's own process.
    Env { variable: String },
    /// A 1Password reference (`op://…`), read with its command.
    OnePassword { reference: String },
    /// A command whose output is the secret. Only from the personal layer or a trusted folder.
    Command { command: String },
}

/// A way to authenticate on a hop. The transport has the same list; the core translates one
/// into the other, so a method added to one fails to compile until the other has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthMethod {
    Agent,
    Key,
    Password,
    KeyboardInteractive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProxyKind {
    Socks5,
    Http,
}

/// One SSH login of a route, with everything inherited and every variable replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedHop {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Methods to try, in order.
    pub auth: Vec<AuthMethod>,
    /// A specific private key; with an agent, the only key of it to offer.
    pub identity_file: Option<PathBuf>,
    pub password: Option<SecretRef>,
    /// An external command whose input and output are the connection to this hop. First hop
    /// only, and only from the personal layer or a trusted folder.
    pub command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub password: Option<SecretRef>,
}

/// How to get near a connection's server: an optional proxy, then the jump servers in order
/// (ADR-006). The server itself is not here: it is the [`ResolvedEndpoint`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedRoute {
    pub proxy: Option<ResolvedProxy>,
    pub hops: Vec<ResolvedHop>,
}

/// What is at the end of the route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedEndpoint {
    /// An SSH server: the login there is one more hop for the transport, the last.
    Ssh { server: ResolvedHop },
    /// A Telnet server: a byte stream to it from the last jump server.
    Telnet {
        host: String,
        port: u16,
        /// The name of the character encoding, `utf-8` by default.
        encoding: String,
    },
}

/// A connection ready to open: what the core gets for a [`ConnectionKey`].
///
/// The schema (ADR-008) adds the terminal's options and the session's options here; what is
/// below is what the crates already agree on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConnection {
    pub key: ConnectionKey,
    /// The name shown to the person.
    pub name: String,
    pub endpoint: ResolvedEndpoint,
    pub route: ResolvedRoute,
    pub tone: Tone,
    pub agent_access: AgentAccess,
}

/// One field of a team folder's item that is not as it was when the folder was trusted
/// (ADR-014). `before` is `None` for a new field or item, `after` for a removed one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// Why a connection was not resolved. None of these is a failure of the program: each is
/// something the person, or the agent's user, has to do first.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("there is no connection {key}")]
    NotFound { key: ConnectionKey },

    /// The folder has never been trusted: its connections are listed, and cannot be used.
    #[error("the folder {folder} is not trusted yet")]
    Untrusted { folder: FolderRoot },

    /// The item changed, or is new, since the folder was trusted: nothing of it was resolved.
    #[error("{key} changed since its folder was trusted: review the change before using it")]
    NeedsReview {
        key: ConnectionKey,
        changes: Vec<FieldChange>,
    },

    /// Per-person values this person has not given yet, all of them together: `${user.*}`
    /// variables by name. Nothing else was resolved before finding them.
    #[error("these values are missing: {}", names.join(", "))]
    MissingVariables { names: Vec<String> },

    /// The files do not make a usable connection (a route that names something missing, a
    /// value that cannot be…). `message` names the file and the item.
    #[error("{key}: {message}")]
    Invalid { key: ConnectionKey, message: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_reads_as_personal_or_as_its_folder() {
        let personal = ConnectionKey::personal(ConnectionId::new("lab/router"));
        assert_eq!(personal.to_string(), "~/lab/router");

        let team = ConnectionKey::in_folder(
            FolderRoot::new("/work/infra"),
            ConnectionId::new("prod/web-1"),
        );
        assert_eq!(
            team.to_string(),
            format!("prod/web-1 (in {})", Path::new("/work/infra").display())
        );
    }

    #[test]
    fn two_folders_may_hold_the_same_id() {
        let id = ConnectionId::new("prod/web-1");
        let one = ConnectionKey::in_folder(FolderRoot::new("/work/a"), id.clone());
        let other = ConnectionKey::in_folder(FolderRoot::new("/work/b"), id.clone());
        assert_ne!(one, other);
        assert_ne!(one, ConnectionKey::personal(id));
    }

    #[test]
    fn agents_see_nothing_by_default() {
        assert!(!AgentAccess::default().any());
        let read_only = AgentAccess {
            read_files: true,
            ..AgentAccess::default()
        };
        assert!(read_only.any());
    }

    #[test]
    fn missing_values_are_named_together() {
        let error = ResolveError::MissingVariables {
            names: vec!["user.name".into(), "user.kube_context".into()],
        };
        assert_eq!(
            error.to_string(),
            "these values are missing: user.name, user.kube_context"
        );
    }
}
