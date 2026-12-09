//! Snippets (WORK-9, SSH-73): a saved line sent to the sessions the person chose, as the
//! command bar sends one, with `${server.…}` replaced by each session's own server's values.
//!
//! The values are those of the connection the session last opened with (opening, or a
//! reconnect the person asked for): its name, the last hop's host, port and user, and the
//! server's tags. A local shell or a container's session has its name and tags only; a snippet
//! that uses another value is refused for it, naming it. No value is a secret. Every session is
//! checked, and every line made, before anything is sent: one that cannot be made, a session
//! that is not there, or one whose connection asks first without the person's agreement, and no
//! session gets the snippet.

use serde::{Deserialize, Serialize};
use spelaionssh_config::{
    Config, ConnectionKey, Listing, ResolvedConnection, ResolvedEndpoint, ServerField,
    ServerValues, SnippetError,
};

use crate::session::SessionId;

/// The line one session would get.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnippetLine {
    pub session: SessionId,
    /// The session's name, as the window shows it.
    pub name: String,
    /// The line, its variables replaced; Enter follows it.
    pub line: String,
    /// It is not connected: it would be skipped.
    pub connected: bool,
}

/// Why a snippet was sent to none of the chosen sessions.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnippetSendError {
    /// The line is not a snippet's line.
    #[error("{0}")]
    Invalid(String),
    /// A chosen session's server has no value for a variable the line uses.
    #[error("{session} has no `{field}`: the snippet cannot be sent to it")]
    NoValue { session: String, field: ServerField },
    #[error("there is no session {0}")]
    NoSession(u64),
    /// Sessions whose connections ask first were chosen, and the call did not say the person
    /// agreed: their names, in the order they were chosen.
    #[error("{} ask before a line is sent to them: the person must agree first", names.join(", "))]
    MustAsk { names: Vec<String> },
}

impl From<SnippetError> for SnippetSendError {
    fn from(error: SnippetError) -> Self {
        match error {
            SnippetError::Invalid(message) => SnippetSendError::Invalid(message),
            SnippetError::NoValue { session, field } => {
                SnippetSendError::NoValue { session, field }
            }
        }
    }
}

/// The server's tags, as the tree lists them; none for a connection no file holds.
fn tags(config: &Config, key: Option<&ConnectionKey>) -> Vec<String> {
    let Some(key) = key else {
        return Vec::new();
    };
    config
        .list()
        .into_iter()
        .find(|summary| &summary.key == key)
        .map(|summary| match summary.listing {
            Listing::Server(overview) => overview.tags,
            Listing::Broken(_) | Listing::Unreachable { .. } => Vec::new(),
        })
        .unwrap_or_default()
}

/// What `connection` gives a snippet. A container's session (`in_container`) has its name and
/// tags only: its host is not where its shell runs.
pub(crate) fn server_values(
    config: &Config,
    connection: &ResolvedConnection,
    in_container: bool,
) -> ServerValues {
    let mut values = ServerValues {
        name: connection.name.clone(),
        tags: tags(config, Some(&connection.key)),
        ..ServerValues::default()
    };
    if in_container {
        return values;
    }
    match &connection.endpoint {
        ResolvedEndpoint::Ssh { server } => {
            values.host = Some(server.host.clone());
            values.port = Some(server.port);
            values.user = Some(server.user.clone());
        }
        ResolvedEndpoint::Telnet { host, port } => {
            values.host = Some(host.clone());
            values.port = Some(*port);
        }
    }
    values
}

/// What a local shell gives a snippet: its name, and its tags when it is a saved one.
pub(crate) fn local_values(
    config: &Config,
    name: &str,
    key: Option<&ConnectionKey>,
) -> ServerValues {
    ServerValues {
        name: name.to_owned(),
        tags: tags(config, key),
        ..ServerValues::default()
    }
}
