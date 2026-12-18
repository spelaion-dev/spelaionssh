//! A team folder's snippets (ADR-031, WORK-9): one file per snippet under the team folder's
//! `snippets/`, each one's id its path there without the extension, as for servers.
//!
//! A team snippet has a `name`, a `description` and a `line`, and nothing else: no keys and no
//! button, so a team cannot take over a key the person presses for something else (a field for
//! either is a problem with the file, at its line). Its line is one line with **no control
//! character at all**, not even a tab: at a shell's prompt a tab asks for completion, so what
//! runs could differ from the line that was reviewed. Its variables are a personal snippet's
//! (`${server.…}`, `$$`), and a value someone else wrote goes into it only as
//! [`crate::value_refusal`] allows.
//!
//! Trusting a folder pins every snippet's fields but its description, **its name included**: it
//! is what the person reads when choosing what to send. A snippet is offered, and its line used,
//! only while its folder is open, reachable and trusted and the snippet is as it was trusted;
//! one that is new or changed waits for the person to accept it in the folder's review, and one
//! whose file does not load is shown with its problem. An agent never gets one.

use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::folder;
use crate::model::check_version;
use crate::problem::{FileProblem, ProblemKind, ProblemReason};
use crate::trust::{Snapshot, changes, snapshot_of};
use crate::{FieldChange, FolderRoot};

/// A team folder's snippets, under its `.spelaion/`.
pub const TEAM_SNIPPETS_DIR: &str = "snippets";

/// The address of a team snippet file's JSON Schema.
pub const TEAM_SNIPPET_SCHEMA_URL: &str =
    "https://spelaion.dev/schema/ssh/team-snippet.schema.json";

/// A team folder's snippet: one file under its `snippets/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "SpelaionSSH team snippet")]
pub struct TeamSnippetFile {
    /// The version of this file's format. A file of a newer version is refused.
    #[schemars(range(min = 1, max = 1))]
    pub schema_version: u32,
    /// The name shown to people, and searched; the file's name when absent. Pinned by trust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// For people. Not pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The line sent, followed by Enter: one line with no control character (no tab), with
    /// `${server.name}`, `${server.host}`, `${server.port}`, `${server.user}` and
    /// `${server.tags}` for each session's own server, and `$$` for a `$`.
    pub line: String,
}

/// A team snippet: its folder and its id under the folder's `snippets/`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TeamSnippetKey {
    pub folder: FolderRoot,
    pub id: String,
}

impl fmt::Display for TeamSnippetKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {}", team_snippet_label(&self.id), self.folder)
    }
}

/// A team snippet ready to offer: its folder is trusted and it is as it was trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamSnippet {
    pub key: TeamSnippetKey,
    /// Its `name`, or its id when it has none.
    pub name: String,
    pub description: Option<String>,
    pub line: String,
    pub file: PathBuf,
}

/// Why a team snippet is not offered, and its line not used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TeamSnippetError {
    #[error("there is no snippet {key}")]
    NotFound { key: TeamSnippetKey },
    #[error("the team folder {folder} cannot be reached: its snippets are not used")]
    Unreachable { folder: FolderRoot },
    #[error("the team folder {folder} is not trusted: its snippets are not used until it is")]
    Untrusted { folder: FolderRoot },
    /// It is new or changed since the folder was trusted: each change, field by field.
    #[error("{key} is not as it was trusted: review it first")]
    NeedsReview {
        key: TeamSnippetKey,
        changes: Vec<FieldChange>,
    },
    #[error("{0}")]
    DoesNotLoad(Box<FileProblem>),
}

/// A team snippet's file, read or not.
#[derive(Debug, Clone)]
pub(crate) struct TeamSnippetEntry {
    pub key: TeamSnippetKey,
    pub file: PathBuf,
    pub state: Result<TeamSnippetFile, FileProblem>,
}

/// Its file under `.spelaion/`, as a change names it.
pub(crate) fn team_snippet_label(id: &str) -> String {
    format!("{TEAM_SNIPPETS_DIR}/{id}.toml")
}

/// The snippet's snapshot: every field but its description. Its name is pinned (ADR-031).
pub(crate) fn snapshot_of_team_snippet(snippet: &TeamSnippetFile) -> Snapshot {
    snapshot_of(snippet, &["description"])
}

/// Reads a team snippet file's text, refusing keys, a button and a line that is not a team
/// snippet's (ADR-031): each problem at its place in the file.
pub fn parse_team_snippet(file: &Path, text: &str) -> Result<TeamSnippetFile, FileProblem> {
    #[derive(Deserialize)]
    struct Spans {
        line: Option<toml::Spanned<toml::Value>>,
        keys: Option<toml::Spanned<toml::Value>>,
        button: Option<toml::Spanned<toml::Value>>,
    }
    check_version(file, text)?;
    let spans = toml::from_str::<Spans>(text).ok();
    // Said in the team's terms before serde's "unknown field": what to do instead.
    for (field, span) in [
        ("keys", spans.as_ref().and_then(|s| s.keys.as_ref())),
        ("button", spans.as_ref().and_then(|s| s.button.as_ref())),
    ] {
        if let Some(span) = span {
            return Err(FileProblem::at(
                file,
                text,
                Some(span.span()),
                ProblemKind::Invalid,
                format!(
                    "a team folder's snippet cannot have `{field}`: only a person's own snippets \
                     have keys or a button. Copy the line into your own snippets to put it on one"
                ),
            )
            .because(ProblemReason::UnknownField {
                field: field.to_owned(),
            }));
        }
    }
    let snippet: TeamSnippetFile =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    let line_span = || -> Option<Range<usize>> {
        spans
            .as_ref()
            .and_then(|s| s.line.as_ref())
            .map(toml::Spanned::span)
    };
    if snippet.line.contains('\t') {
        return Err(FileProblem::at(
            file,
            text,
            line_span(),
            ProblemKind::Invalid,
            "a team folder's snippet's `line` has a tab: at a shell's prompt it asks for \
             completion, so what runs could differ from the line reviewed",
        ));
    }
    if let Err(problem) = crate::snippets::check_snippet_line(&snippet.line) {
        return Err(FileProblem::at(
            file,
            text,
            line_span(),
            ProblemKind::Invalid,
            problem.to_string(),
        ));
    }
    Ok(snippet)
}

/// The JSON Schema of a team snippet file, with its address as `$id`.
pub fn team_snippet_schema() -> schemars::Schema {
    let mut schema = schemars::schema_for!(TeamSnippetFile);
    schema.insert("$id".into(), TEAM_SNIPPET_SCHEMA_URL.into());
    schema
}

/// Every snippet file under a team folder's `snippets/`, read or not, and what could not be
/// read. A folder with no `snippets/` has none.
pub(crate) fn find_team_snippets(
    root: &FolderRoot,
    snippets: &Path,
) -> (Vec<TeamSnippetEntry>, Vec<FileProblem>) {
    // The same walk as `servers/`: ids are paths, checked by the same rules.
    let found = folder::find_servers(snippets);
    let mut problems = found.problems;
    for folder_file in found.folders {
        problems.push(FileProblem::new(
            &folder_file.file,
            ProblemKind::Invalid,
            "`snippets/` has no folder files: each snippet says all it means",
        ));
    }
    let entries = found
        .servers
        .into_iter()
        .map(|found| TeamSnippetEntry {
            key: TeamSnippetKey {
                folder: root.clone(),
                id: found.id.to_string(),
            },
            state: found
                .text
                .and_then(|text| parse_team_snippet(&found.file, &text)),
            file: found.file,
        })
        .collect();
    (entries, problems)
}

impl Config {
    /// The team snippets to offer, sorted by folder and id: those of every open, reachable and
    /// trusted team folder that are as they were trusted. And a problem for each snippet file
    /// of an open team folder that does not load. A snippet that is new or changed is in
    /// neither: its folder's review shows it, field by field.
    pub fn team_snippets(&self) -> (Vec<TeamSnippet>, Vec<FileProblem>) {
        let mut offered = Vec::new();
        let mut problems = Vec::new();
        for entry in self.team_snippet_entries() {
            match self.team_snippet_of(entry) {
                Ok(snippet) => offered.push(snippet),
                Err(TeamSnippetError::DoesNotLoad(problem)) => problems.push(*problem),
                Err(
                    TeamSnippetError::NotFound { .. }
                    | TeamSnippetError::Unreachable { .. }
                    | TeamSnippetError::Untrusted { .. }
                    | TeamSnippetError::NeedsReview { .. },
                ) => {}
            }
        }
        (offered, problems)
    }

    /// The team snippet `key`, only when it may be used: it exists, its folder is open,
    /// reachable and trusted, it is as it was trusted, and its file loads. Its line is the
    /// one that was reviewed: what is sent.
    pub fn team_snippet(&self, key: &TeamSnippetKey) -> Result<TeamSnippet, TeamSnippetError> {
        let entry = self
            .team_snippet_entries()
            .iter()
            .find(|entry| entry.key == *key)
            .ok_or_else(|| TeamSnippetError::NotFound { key: key.clone() })?;
        self.team_snippet_of(entry)
    }

    fn team_snippet_of(&self, entry: &TeamSnippetEntry) -> Result<TeamSnippet, TeamSnippetError> {
        let folder = &entry.key.folder;
        if self.is_unreachable(folder) {
            return Err(TeamSnippetError::Unreachable {
                folder: folder.clone(),
            });
        }
        let snippet = match &entry.state {
            Ok(snippet) => snippet,
            Err(problem) => return Err(TeamSnippetError::DoesNotLoad(Box::new(problem.clone()))),
        };
        let Some(trusted) = self.trust_state().folder(folder) else {
            return Err(TeamSnippetError::Untrusted {
                folder: folder.clone(),
            });
        };
        let found = changes(
            &team_snippet_label(&entry.key.id),
            trusted.snippets.get(&entry.key.id),
            Some(&snapshot_of_team_snippet(snippet)),
        );
        if !found.is_empty() {
            return Err(TeamSnippetError::NeedsReview {
                key: entry.key.clone(),
                changes: found,
            });
        }
        Ok(TeamSnippet {
            key: entry.key.clone(),
            name: snippet
                .name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| entry.key.id.clone()),
            description: snippet.description.clone(),
            line: snippet.line.clone(),
            file: entry.file.clone(),
        })
    }

    /// The snapshots of every snippet of `root` that loads, by id: what trusting records.
    pub(crate) fn team_snippet_snapshots(
        &self,
        root: &FolderRoot,
    ) -> std::collections::BTreeMap<String, Snapshot> {
        self.team_snippet_entries()
            .iter()
            .filter(|entry| entry.key.folder == *root)
            .filter_map(|entry| {
                entry
                    .state
                    .as_ref()
                    .ok()
                    .map(|snippet| (entry.key.id.clone(), snapshot_of_team_snippet(snippet)))
            })
            .collect()
    }

    /// The ids of every snippet file of `root` that does not load: shown with its problem, not
    /// reviewed, until it loads.
    pub(crate) fn broken_team_snippet_ids(&self, root: &FolderRoot) -> Vec<String> {
        self.team_snippet_entries()
            .iter()
            .filter(|entry| entry.key.folder == *root && entry.state.is_err())
            .map(|entry| entry.key.id.clone())
            .collect()
    }
}
