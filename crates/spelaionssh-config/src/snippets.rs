//! The person's snippets (WORK-9, SSH-73): saved lines, one file per snippet under the personal
//! folder's `ssh/snippets/`, each one's id its path there without the extension.
//!
//! A snippet's line is one line, with no control character but a tab. In it,
//! `${server.name}`, `${server.host}`, `${server.port}`, `${server.user}` and `${server.tags}`
//! stand for each session's own server's values, given when it is sent; `$$` writes a `$`; any
//! other `${…}` is refused when the file is read, so a shell's own `${VAR}` is written
//! `$${VAR}`. No variable gives a secret. A snippet may have keys and a button above the
//! terminal; it is sent only when the person sends it.
//!
//! A team folder's snippets wait for ADR-031.

use std::fmt;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::atomic;
use crate::folder::{self, invalid_id_reason};
use crate::model::{SCHEMA_VERSION, check_version};
use crate::naming::id_from_name;
use crate::problem::{FileProblem, ProblemKind};

/// The person's snippets, under the personal folder.
pub const SNIPPETS_DIR: &str = "ssh/snippets";

/// The address of a snippet file's JSON Schema.
pub const SNIPPET_SCHEMA_URL: &str = "https://spelaion.dev/schema/ssh/snippet.schema.json";

/// The address of a snippets export's JSON Schema.
pub const SNIPPETS_EXPORT_SCHEMA_URL: &str =
    "https://spelaion.dev/schema/ssh/snippets-export.schema.json";

/// A snippet: one file under `ssh/snippets/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "SpelaionSSH snippet")]
pub struct SnippetFile {
    /// The version of this file's format. A file of a newer version is refused, never
    /// rewritten.
    #[schemars(range(min = 1, max = 1))]
    pub schema_version: u32,
    /// The name shown to people, and searched. The file's name when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// For people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The line sent, followed by Enter: one line, with `${server.name}`, `${server.host}`,
    /// `${server.port}`, `${server.user}` and `${server.tags}` for each session's own server,
    /// and `$$` for a `$`.
    pub line: String,
    /// The keys that send it to the session in front, as the app's shortcuts are written
    /// (`Ctrl+Alt+U`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    /// Pinned as a button in the bar above the terminal. Off when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<bool>,
}

/// A value of a session's server that a snippet may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerField {
    Name,
    Host,
    Port,
    User,
    Tags,
}

impl fmt::Display for ServerField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ServerField::Name => "server.name",
            ServerField::Host => "server.host",
            ServerField::Port => "server.port",
            ServerField::User => "server.user",
            ServerField::Tags => "server.tags",
        })
    }
}

/// The values one session's server gives a snippet, as the session was opened. A session with
/// no such server (a local shell, a container's) has a name only.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServerValues {
    pub name: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub tags: Vec<String>,
}

/// Why a snippet's line cannot be made for a session.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnippetError {
    /// The line itself is not a snippet's (a file read before the rules, an import).
    #[error("{0}")]
    Invalid(String),
    /// The session's server has no value for a variable the line uses.
    #[error("{session} has no `{field}`: the snippet cannot be sent to it")]
    NoValue { session: String, field: ServerField },
}

/// A piece of a snippet's line.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Text(String),
    Value(ServerField),
}

/// The pieces of `line`, or why it is not a snippet's line.
fn pieces(line: &str) -> Result<Vec<Piece>, String> {
    if line.trim().is_empty() {
        return Err("a snippet's `line` is empty".into());
    }
    if line.chars().any(|c| c.is_control() && c != '\t') {
        return Err(
            "a snippet's `line` has a line break or another control character: it is one line"
                .into(),
        );
    }
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut rest = line;
    while let Some(at) = rest.find('$') {
        text.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if let Some(more) = after.strip_prefix('$') {
            text.push('$');
            rest = more;
        } else if let Some(open) = after.strip_prefix('{') {
            let Some(close) = open.find('}') else {
                return Err("a `${` in the snippet's `line` is never closed by `}`".into());
            };
            let field = match &open[..close] {
                "server.name" => ServerField::Name,
                "server.host" => ServerField::Host,
                "server.port" => ServerField::Port,
                "server.user" => ServerField::User,
                "server.tags" => ServerField::Tags,
                other => {
                    return Err(format!(
                        "`${{{other}}}` is not a snippet's variable: `${{server.name}}`, \
                         `${{server.host}}`, `${{server.port}}`, `${{server.user}}` and \
                         `${{server.tags}}` are, and `$$` writes a `$` (a shell's `${{{other}}}` \
                         is written `$${{{other}}}`)"
                    ));
                }
            };
            if !text.is_empty() {
                pieces.push(Piece::Text(std::mem::take(&mut text)));
            }
            pieces.push(Piece::Value(field));
            rest = &open[close + 1..];
        } else {
            text.push('$');
            rest = after;
        }
    }
    text.push_str(rest);
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    Ok(pieces)
}

/// Whether `line` is a snippet's line; why not when it is not.
pub fn check_snippet_line(line: &str) -> Result<(), String> {
    pieces(line).map(|_| ())
}

/// The variables `line` uses, each once, in order.
pub fn snippet_fields(line: &str) -> Vec<ServerField> {
    let mut fields = Vec::new();
    for piece in pieces(line).unwrap_or_default() {
        if let Piece::Value(field) = piece
            && !fields.contains(&field)
        {
            fields.push(field);
        }
    }
    fields
}

/// `line` for the session whose server gives `values`: each variable replaced, `$$` written as
/// `$`. Tags are joined with `,`.
pub fn expand_snippet(line: &str, values: &ServerValues) -> Result<String, SnippetError> {
    let mut expanded = String::new();
    for piece in pieces(line).map_err(SnippetError::Invalid)? {
        match piece {
            Piece::Text(text) => expanded.push_str(&text),
            Piece::Value(field) => {
                let missing = || SnippetError::NoValue {
                    session: values.name.clone(),
                    field,
                };
                match field {
                    ServerField::Name => expanded.push_str(&values.name),
                    ServerField::Host => {
                        expanded.push_str(values.host.as_deref().ok_or_else(missing)?);
                    }
                    ServerField::Port => {
                        expanded.push_str(&values.port.ok_or_else(missing)?.to_string());
                    }
                    ServerField::User => {
                        expanded.push_str(values.user.as_deref().ok_or_else(missing)?);
                    }
                    ServerField::Tags => expanded.push_str(&values.tags.join(",")),
                }
            }
        }
    }
    // What a value brought in cannot break the line either.
    if expanded.chars().any(|c| c.is_control() && c != '\t') {
        return Err(SnippetError::Invalid(format!(
            "a value of {} would put a control character in the line",
            values.name
        )));
    }
    Ok(expanded)
}

/// Reads a snippet file's text, as [`crate::parse_server`] reads a server's, with its line
/// checked.
pub fn parse_snippet(file: &Path, text: &str) -> Result<SnippetFile, FileProblem> {
    #[derive(Deserialize)]
    struct Spans {
        line: Option<toml::Spanned<toml::Value>>,
        keys: Option<toml::Spanned<toml::Value>>,
    }
    check_version(file, text)?;
    let snippet: SnippetFile =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    let spans = toml::from_str::<Spans>(text).ok();
    let span = |pick: fn(&Spans) -> Option<Range<usize>>| spans.as_ref().and_then(pick);
    if let Err(message) = check_snippet_line(&snippet.line) {
        return Err(FileProblem::at(
            file,
            text,
            span(|s| s.line.as_ref().map(toml::Spanned::span)),
            ProblemKind::Invalid,
            message,
        ));
    }
    if let Err(message) = keys_problem(snippet.keys.as_deref()) {
        return Err(FileProblem::at(
            file,
            text,
            span(|s| s.keys.as_ref().map(toml::Spanned::span)),
            ProblemKind::Invalid,
            message,
        ));
    }
    Ok(snippet)
}

/// The JSON Schema of a snippet file, with its address as `$id`.
pub fn snippet_schema() -> schemars::Schema {
    let mut schema = schemars::schema_for!(SnippetFile);
    schema.insert("$id".into(), SNIPPET_SCHEMA_URL.into());
    schema
}

/// A snippet as the app lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    /// Its path under `ssh/snippets/` without the extension.
    pub id: String,
    /// Its `name`, or its id when it has none.
    pub name: String,
    pub description: Option<String>,
    pub line: String,
    pub keys: Option<String>,
    pub button: bool,
    pub file: PathBuf,
}

/// Every snippet of the personal folder, sorted by id, and a problem for each file that does
/// not load (shown beside the rest, which still load).
pub fn load_snippets(personal: &Path) -> (Vec<Snippet>, Vec<FileProblem>) {
    // The same walk as `servers/`: ids are paths, checked by the same rules.
    let found = folder::find_servers(&personal.join(SNIPPETS_DIR));
    let mut problems = found.problems;
    for folder_file in found.folders {
        problems.push(FileProblem::new(
            &folder_file.file,
            ProblemKind::Invalid,
            "`ssh/snippets/` has no folder files: each snippet says all it means",
        ));
    }
    let mut snippets = Vec::new();
    for found in found.servers {
        match found
            .text
            .and_then(|text| parse_snippet(&found.file, &text))
        {
            Ok(file) => snippets.push(Snippet {
                id: found.id.to_string(),
                name: file
                    .name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| found.id.to_string()),
                description: file.description,
                line: file.line,
                keys: file.keys,
                button: file.button.unwrap_or(false),
                file: found.file,
            }),
            Err(problem) => problems.push(problem),
        }
    }
    (snippets, problems)
}

/// Why a snippet was not saved, deleted, exported or imported. Nothing was written.
#[derive(Debug, thiserror::Error)]
pub enum SnippetFileError {
    #[error("{0}")]
    Invalid(String),
    #[error("there is no snippet `{0}`")]
    NotFound(String),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{0}")]
    Problem(Box<FileProblem>),
}

fn snippet_path(personal: &Path, id: &str) -> PathBuf {
    folder::server_path(&personal.join(SNIPPETS_DIR), &crate::ConnectionId::new(id))
}

/// The text of a snippet file: its `#:schema` comment, then its fields.
fn snippet_text(snippet: &SnippetFile) -> Result<String, SnippetFileError> {
    let body =
        toml::to_string(snippet).map_err(|error| SnippetFileError::Invalid(error.to_string()))?;
    Ok(format!("#:schema {SNIPPET_SCHEMA_URL}\n{body}"))
}

/// Checks `snippet` as a file of it would be read.
fn check_snippet(snippet: &SnippetFile) -> Result<(), SnippetFileError> {
    check_snippet_line(&snippet.line).map_err(SnippetFileError::Invalid)?;
    keys_problem(snippet.keys.as_deref()).map_err(SnippetFileError::Invalid)
}

/// Why a snippet's `keys` cannot be its shortcut, written as the app's shortcuts are
/// (`ssh/settings.toml`'s `[shortcuts]`): never empty, since none is said by leaving it out.
fn keys_problem(keys: Option<&str>) -> Result<(), String> {
    match keys {
        None => Ok(()),
        Some(keys) if keys.trim().is_empty() => {
            Err("a snippet's `keys` is empty: leave it out for none".into())
        }
        Some(keys) => {
            crate::settings::shortcut_problem(keys).map_err(|problem| problem.to_string())
        }
    }
}

/// A free id for a new snippet made from `name`, as a new server's is.
fn new_snippet_id(personal: &Path, name: &str) -> String {
    let base = id_from_name(name);
    let mut id = base.clone();
    let mut n = 2;
    while snippet_path(personal, &id).exists() {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// Saves `snippet` as the snippet `id`, or as a new one when `id` is `None` (its id made from
/// its name). The file is written whole and atomically, with its `#:schema` comment. Returns
/// its id.
pub fn save_snippet(
    personal: &Path,
    id: Option<&str>,
    snippet: &SnippetFile,
) -> Result<String, SnippetFileError> {
    check_snippet(snippet)?;
    let id = match id {
        Some(id) => {
            if let Some(reason) = invalid_id_reason(id) {
                return Err(SnippetFileError::Invalid(format!(
                    "`{id}` cannot be a snippet's id: {reason}"
                )));
            }
            id.to_owned()
        }
        None => new_snippet_id(personal, snippet.name.as_deref().unwrap_or("snippet")),
    };
    let path = snippet_path(personal, &id);
    write_file(&path, snippet_text(snippet)?.as_bytes())?;
    Ok(id)
}

/// Deletes the snippet `id`'s file.
pub fn delete_snippet(personal: &Path, id: &str) -> Result<(), SnippetFileError> {
    if invalid_id_reason(id).is_some() {
        return Err(SnippetFileError::NotFound(id.to_owned()));
    }
    let path = snippet_path(personal, id);
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(SnippetFileError::NotFound(id.to_owned()))
        }
        Err(source) => Err(SnippetFileError::Io { path, source }),
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), SnippetFileError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| SnippetFileError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    atomic::replace(path, bytes).map_err(|source| SnippetFileError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// A file of exported snippets: the person's own, to move or share them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "SpelaionSSH snippets export")]
pub struct SnippetsExport {
    #[schemars(range(min = 1, max = 1))]
    pub schema_version: u32,
    #[serde(default, rename = "snippet")]
    pub snippets: Vec<ExportedSnippet>,
}

/// One snippet of an export: its id, then its file's fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportedSnippet {
    /// Its path under `ssh/snippets/` without the extension.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub line: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<bool>,
}

/// The JSON Schema of a snippets export, with its address as `$id`.
pub fn snippets_export_schema() -> schemars::Schema {
    let mut schema = schemars::schema_for!(SnippetsExport);
    schema.insert("$id".into(), SNIPPETS_EXPORT_SCHEMA_URL.into());
    schema
}

/// The text of an export of `snippets`, every one of them.
pub fn export_snippets(snippets: &[Snippet]) -> Result<String, SnippetFileError> {
    let export = SnippetsExport {
        schema_version: SCHEMA_VERSION,
        snippets: snippets
            .iter()
            .map(|snippet| ExportedSnippet {
                id: snippet.id.clone(),
                name: Some(snippet.name.clone()),
                description: snippet.description.clone(),
                line: snippet.line.clone(),
                keys: snippet.keys.clone(),
                button: snippet.button.then_some(true),
            })
            .collect(),
    };
    let body =
        toml::to_string(&export).map_err(|error| SnippetFileError::Invalid(error.to_string()))?;
    Ok(format!("#:schema {SNIPPETS_EXPORT_SCHEMA_URL}\n{body}"))
}

/// What became of one snippet of an import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnippetImport {
    /// Written under its id.
    Imported,
    /// A snippet of that id is here already: it was left as it is.
    Exists,
    /// Not written, and why.
    Refused(String),
}

/// Writes each snippet of the export `text` (read from `file`) whose id is free, refusing one
/// that is not a snippet's; a snippet already here is left as it is. Each id, with what became
/// of it, in the file's order.
pub fn import_snippets(
    personal: &Path,
    file: &Path,
    text: &str,
) -> Result<Vec<(String, SnippetImport)>, SnippetFileError> {
    check_version(file, text).map_err(|problem| SnippetFileError::Problem(Box::new(problem)))?;
    let export: SnippetsExport = toml::from_str(text).map_err(|error| {
        SnippetFileError::Problem(Box::new(FileProblem::from_toml(file, text, &error)))
    })?;
    let mut report = Vec::new();
    for exported in export.snippets {
        let id = exported.id.clone();
        if let Some(reason) = invalid_id_reason(&id) {
            report.push((
                id.clone(),
                SnippetImport::Refused(format!("`{id}` cannot be a snippet's id: {reason}")),
            ));
            continue;
        }
        if snippet_path(personal, &id).exists() {
            report.push((id, SnippetImport::Exists));
            continue;
        }
        let snippet = SnippetFile {
            schema_version: SCHEMA_VERSION,
            name: exported.name,
            description: exported.description,
            line: exported.line,
            keys: exported.keys,
            button: exported.button,
        };
        let outcome = match save_snippet(personal, Some(&id), &snippet) {
            Ok(_) => SnippetImport::Imported,
            Err(error) => SnippetImport::Refused(error.to_string()),
        };
        report.push((id, outcome));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> ServerValues {
        ServerValues {
            name: "Web 1".into(),
            host: Some("web-1.prod".into()),
            port: Some(2222),
            user: Some("ana".into()),
            tags: vec!["web".into(), "eu".into()],
        }
    }

    #[test]
    fn each_variable_takes_the_session_s_own_value() {
        assert_eq!(
            expand_snippet(
                "ssh-keyscan -p ${server.port} ${server.host} # ${server.name} ${server.user} ${server.tags}",
                &values()
            ),
            Ok("ssh-keyscan -p 2222 web-1.prod # Web 1 ana web,eu".into())
        );
        assert_eq!(
            snippet_fields("${server.host} ${server.port} ${server.host}"),
            [ServerField::Host, ServerField::Port]
        );
    }

    #[test]
    fn a_dollar_is_written_as_is_and_two_make_one() {
        assert_eq!(
            expand_snippet("echo $HOME $1 $$${server.name}$$ 5$", &values()),
            Ok("echo $HOME $1 $Web 1$ 5$".into())
        );
        assert_eq!(
            expand_snippet("echo $${HOME}", &values()),
            Ok("echo ${HOME}".into())
        );
    }

    #[test]
    fn anything_else_in_braces_is_refused_and_says_how_to_write_it() {
        for line in [
            "echo ${HOME}",
            "echo ${user.name}",
            "echo ${env:TOKEN}",
            "echo ${server.password}",
        ] {
            let refused = check_snippet_line(line).unwrap_err();
            assert!(refused.contains("is not a snippet's variable"), "{refused}");
        }
        assert!(
            check_snippet_line("echo ${server.host")
                .unwrap_err()
                .contains("never closed")
        );
        assert!(check_snippet_line("  ").unwrap_err().contains("empty"));
        assert!(
            check_snippet_line("ls\nrm -rf ~")
                .unwrap_err()
                .contains("line break")
        );
        assert!(check_snippet_line("printf 'a\tb'").is_ok());
    }

    #[test]
    fn keys_are_written_as_the_app_s_shortcuts() {
        assert_eq!(keys_problem(None), Ok(()));
        assert_eq!(keys_problem(Some("Ctrl+Alt+U")), Ok(()));
        assert_eq!(keys_problem(Some("F7")), Ok(()));
        assert!(keys_problem(Some("")).is_err());
        assert!(keys_problem(Some("U")).is_err());
        assert!(keys_problem(Some("Shift+U")).is_err());
        assert!(keys_problem(Some("Hyper+U")).is_err());
    }

    #[test]
    fn a_session_without_the_value_is_named() {
        let local = ServerValues {
            name: "pwsh".into(),
            ..ServerValues::default()
        };
        assert_eq!(
            expand_snippet("echo ${server.host}", &local),
            Err(SnippetError::NoValue {
                session: "pwsh".into(),
                field: ServerField::Host
            })
        );
        // Its name and its tags it always has.
        assert_eq!(
            expand_snippet("echo ${server.name} [${server.tags}]", &local),
            Ok("echo pwsh []".into())
        );
    }

    #[test]
    fn a_value_cannot_break_the_line() {
        let hostile = ServerValues {
            name: "x\nrm -rf ~".into(),
            ..values()
        };
        assert!(matches!(
            expand_snippet("echo ${server.name}", &hostile),
            Err(SnippetError::Invalid(_))
        ));
    }
}
