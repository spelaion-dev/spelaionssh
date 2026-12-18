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
//!
//! A value someone else wrote (a team folder's server's, a container's or a pod's name) goes in
//! only as [`spelaionssh_config::value_refusal`] allows (SSH-238, SSH-245). When any chosen
//! session's value is refused, no session gets the snippet: every refused one is named, with the
//! variable and why, before anything is sent. A personal server's values, a quick connection's
//! and a local shell's own name are the person's.
//!
//! A team folder's snippet (ADR-031) is sent by its key, never by a line the window gives: its
//! line is read from the configuration, and used only while its folder is trusted and the
//! snippet is as it was trusted. Then it goes as any snippet does, its values checked the same.

use spelaionssh_config::{
    Config, ConnectionKey, Listing, ResolvedConnection, ResolvedEndpoint, ServerField,
    ServerValues, SnippetError, ValueRefusal, ValuesFrom,
};

use crate::session::SessionId;

/// What one session's server makes of a snippet's line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SnippetFor {
    /// The line, its variables replaced.
    Line(String),
    /// None: a value of its server that someone else wrote cannot go into a line.
    Refused {
        field: ServerField,
        reason: ValueRefusal,
    },
}

/// The line one session would get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetLine {
    pub session: SessionId,
    /// The session's name, as the window shows it.
    pub name: String,
    /// The line, its variables replaced; Enter follows it.
    pub line: String,
    /// It is not connected: it would be skipped.
    pub connected: bool,
}

/// A chosen session whose server's value cannot go into a line (SSH-238, SSH-245).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedValue {
    pub session: SessionId,
    pub name: String,
    pub field: ServerField,
    pub reason: ValueRefusal,
}

/// Why a snippet was sent to none of the chosen sessions.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnippetSendError {
    /// The line is not a snippet's line.
    #[error("{0}")]
    Invalid(spelaionssh_config::SnippetProblem),
    /// A value of a chosen session's server would put a control character in the line.
    #[error("a value of {session} would put a control character in the line")]
    ControlCharacter { session: String },
    /// A chosen session's server has no value for a variable the line uses.
    #[error("{session} has no `{field}`: the snippet cannot be sent to it")]
    NoValue { session: String, field: ServerField },
    #[error("there is no session {0}")]
    NoSession(u64),
    /// Values someone else wrote cannot go into a line: every chosen session whose value is
    /// refused, in the order chosen. No session gets the snippet.
    #[error(
        "{}: the snippet goes to no session",
        refused
            .iter()
            .map(|one| format!("the `{}` of {} cannot go into a line ({})", one.field, one.name, one.reason))
            .collect::<Vec<_>>()
            .join("; ")
    )]
    Refused { refused: Vec<RefusedValue> },
    /// Sessions whose connections ask first were chosen, and the call did not say the person
    /// agreed: their names, in the order they were chosen.
    #[error("{} ask before a line is sent to them: the person must agree first", names.join(", "))]
    MustAsk { names: Vec<String> },
    /// A team folder's snippet that may not be used (ADR-031): its folder is not trusted or
    /// cannot be reached, it is new or changed since it was trusted, or its file does not load.
    #[error("{0}")]
    Team(spelaionssh_config::TeamSnippetError),
}

/// What one session gets of `line`, or why no session gets it.
pub(crate) fn snippet_for(
    line: &str,
    values: &ServerValues,
) -> Result<SnippetFor, SnippetSendError> {
    match spelaionssh_config::expand_snippet(line, values) {
        Ok(line) => Ok(SnippetFor::Line(line)),
        Err(SnippetError::Refused { field, reason, .. }) => {
            Ok(SnippetFor::Refused { field, reason })
        }
        Err(SnippetError::Invalid(problem)) => Err(SnippetSendError::Invalid(problem)),
        Err(SnippetError::ControlCharacter { session }) => {
            Err(SnippetSendError::ControlCharacter { session })
        }
        Err(SnippetError::NoValue { session, field }) => {
            Err(SnippetSendError::NoValue { session, field })
        }
    }
}

/// Who wrote what a saved connection gives: the person, unless a team folder holds it.
fn written_by(key: Option<&ConnectionKey>) -> ValuesFrom {
    match key.and_then(|key| key.folder.as_ref()) {
        None => ValuesFrom::Person,
        Some(_) => ValuesFrom::Elsewhere,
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
/// tags only: its host is not where its shell runs, and its name is the container's or the
/// pod's, which the person did not write. A team folder's server's values are checked before
/// they go into a line; a personal server's (and a quick connection's) are the person's.
pub(crate) fn server_values(
    config: &Config,
    connection: &ResolvedConnection,
    in_container: bool,
) -> ServerValues {
    let from = written_by(Some(&connection.key));
    let mut values = ServerValues {
        name: connection.name.clone(),
        tags: tags(config, Some(&connection.key)),
        name_from: if in_container {
            ValuesFrom::Elsewhere
        } else {
            from
        },
        server_from: from,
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

/// What a local session gives a snippet: its name (written by `name_from`), and its tags when
/// it is a saved local shell.
pub(crate) fn local_values(
    config: &Config,
    name: &str,
    name_from: ValuesFrom,
    key: Option<&ConnectionKey>,
) -> ServerValues {
    ServerValues {
        name: name.to_owned(),
        tags: tags(config, key),
        name_from,
        server_from: written_by(key),
        ..ServerValues::default()
    }
}

/// Who wrote a saved local shell's name: the person, unless a team folder holds it.
pub(crate) fn shell_name_from(key: Option<&ConnectionKey>) -> ValuesFrom {
    written_by(key)
}
