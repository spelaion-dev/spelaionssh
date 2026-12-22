//! The known hosts page (SSH-132, AUTH-7, ADR-007): every line of every `known_hosts` the core
//! checks servers against, and the two changes a person makes, both made by the core in the
//! app's own file. These commands only translate: no path comes from the page, so nothing it
//! sends can name the person's own `known_hosts` or a team folder's.

use serde::Serialize;
use specta::Type;
use spelaionssh_core::{
    HostPatterns, HostsFile, KnownHostLine, KnownHostsListing, LineKind, SessionId,
};
use spelaionssh_desktop_macros::command;
use tauri::State;

use crate::error::{CmdResult, CommandError};
use crate::sessions::{SessionIdItem, Sessions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LineKindItem {
    Key,
    Revoked,
    CertAuthority,
    Unknown,
}

/// One line of a `known_hosts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct HostLineItem {
    /// Counted from 1, as every message names it.
    pub line: u32,
    /// The line as written: what removing it sends back, so the core removes only that line.
    pub text: String,
    pub kind: LineKindItem,
    /// Its host patterns; `null` when hashed (OpenSSH's `|1|…`), which cannot be read back.
    pub hosts: Option<String>,
    pub algorithm: Option<String>,
    pub fingerprint: Option<String>,
    pub problem: Option<String>,
}

/// One file's lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct HostsFileItem {
    pub file: String,
    pub lines: Vec<HostLineItem>,
    pub problem: Option<String>,
}

/// Every file: the app's own (the only one the page changes), the person's, each team folder's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct KnownHostsItem {
    pub app: HostsFileItem,
    pub user: Option<HostsFileItem>,
    pub teams: Vec<HostsFileItem>,
}

fn line_of(line: KnownHostLine) -> HostLineItem {
    HostLineItem {
        line: u32::try_from(line.line).unwrap_or(u32::MAX),
        text: line.text,
        kind: match line.kind {
            LineKind::Key => LineKindItem::Key,
            LineKind::Revoked => LineKindItem::Revoked,
            LineKind::CertAuthority => LineKindItem::CertAuthority,
            LineKind::Unknown => LineKindItem::Unknown,
        },
        hosts: match line.hosts {
            HostPatterns::Written(patterns) => Some(patterns),
            HostPatterns::Hashed => None,
        },
        algorithm: line.algorithm,
        fingerprint: line.fingerprint,
        problem: line.problem,
    }
}

fn file_of(file: HostsFile) -> HostsFileItem {
    HostsFileItem {
        file: file.file.display().to_string(),
        lines: file.lines.into_iter().map(line_of).collect(),
        problem: file.problem,
    }
}

impl From<KnownHostsListing> for KnownHostsItem {
    fn from(listing: KnownHostsListing) -> Self {
        Self {
            app: file_of(listing.app),
            user: listing.user.map(file_of),
            teams: listing.teams.into_iter().map(file_of).collect(),
        }
    }
}

fn core(state: &State<'_, Option<Sessions>>) -> CmdResult<spelaionssh_core::Core> {
    state
        .as_ref()
        .map(Sessions::core)
        .ok_or(CommandError::NoPersonalFolder)
}

/// Every `known_hosts`, line by line, read now.
#[command]
pub async fn known_hosts(state: State<'_, Option<Sessions>>) -> CmdResult<KnownHostsItem> {
    Ok(core(&state)?.known_hosts().into())
}

/// Removes line `line` of the app's own `known_hosts`, only if it still says `text`. Nothing
/// is connected to: the next connection to that host asks for its key as a first-time one.
#[command]
pub async fn forget_known_host(
    line: u32,
    text: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let line = usize::try_from(line).unwrap_or(usize::MAX);
    core(&state)?
        .forget_host_key(line, &text)
        .map_err(|error| crate::reasons::not_deleted(crate::reasons::known_hosts(error)))
}

/// Trusts the host certificates `key` signs for `hosts`, in the app's own `known_hosts`.
#[command]
pub async fn trust_host_authority(
    hosts: String,
    key: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    core(&state)?
        .trust_host_authority(&hosts, &key)
        .map_err(|error| crate::reasons::not_saved(crate::reasons::known_hosts(error)))
}

/// Adds the post-quantum host key that hop `hop` of `session` proved and the session offers
/// (ADR-029), in the app's own `known_hosts`. The page names the offer, never a key: the core
/// has the key it saw proved.
#[command]
pub async fn add_host_key(
    session: SessionIdItem,
    hop: u32,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    core(&state)?
        .add_host_key(SessionId(session.0), hop)
        .map_err(|error| crate::reasons::not_saved(crate::reasons::known_hosts(error)))
}
