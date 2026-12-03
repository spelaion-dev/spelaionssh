//! Per-person variables (ADR-017), as SpelaionDB's: `${user.<name>}` from the `[vars]` of the
//! personal `user.toml`, `${env:<NAME>}` from the app's environment, and `$$` for a `$`.
//!
//! `user.toml` is SpelaionDB's file. This module reads only its `schema_version` and `[vars]`,
//! and edits only `[vars]`, keeping everything else and its comments
//! ([`set_user_variables`]). A variable is replaced once: a value that holds `${…}` is sent as
//! it is, never read again as a variable.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use toml_edit::DocumentMut;

use crate::atomic;
use crate::model::SCHEMA_VERSION;
use crate::problem::{FileProblem, ProblemKind};

/// The personal file that holds each person's values, shared with SpelaionDB.
pub const USER_FILE: &str = "user.toml";

/// Whether `name` can name a variable: letters, digits, `_`, `-` and `.`, as SpelaionDB's.
pub fn valid_variable_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// One piece of a text value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece<'a> {
    Text(&'a str),
    /// `${user.<name>}`.
    User(&'a str),
    /// `${env:<NAME>}`.
    Env(&'a str),
}

/// A text value cut into its pieces, or why it is malformed. `$$` is a `$`; a `$` followed by
/// anything but `{` or `$` is itself, as SpelaionDB reads it.
pub(crate) fn parse(text: &str) -> Result<Vec<Piece<'_>>, String> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        if at > 0 {
            pieces.push(Piece::Text(&rest[..at]));
        }
        rest = &rest[at..];
        if rest.starts_with("$$") {
            pieces.push(Piece::Text("$"));
            rest = &rest[2..];
        } else if let Some(after) = rest.strip_prefix("${") {
            let end = after
                .find('}')
                .ok_or("a `${` is not closed with `}` (write `$$` for a `$`)")?;
            let inside = &after[..end];
            let piece = if let Some(name) = inside.strip_prefix("user.") {
                Piece::User(name)
            } else if let Some(name) = inside.strip_prefix("env:") {
                Piece::Env(name)
            } else {
                return Err(format!(
                    "`${{{inside}}}` is not a variable: write `${{user.<name>}}` or `${{env:<NAME>}}`"
                ));
            };
            let name = match piece {
                Piece::User(name) | Piece::Env(name) => name,
                Piece::Text(_) => unreachable!("a variable was just made"),
            };
            if !valid_variable_name(name) {
                return Err(format!(
                    "`${{{inside}}}` has no valid name: letters, digits, `_`, `-` and `.`"
                ));
            }
            pieces.push(piece);
            rest = &after[end + 1..];
        } else {
            pieces.push(Piece::Text("$"));
            rest = &rest[1..];
        }
    }
    if !rest.is_empty() {
        pieces.push(Piece::Text(rest));
    }
    Ok(pieces)
}

/// The `[vars]` of `user.toml`, as loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UserVariables {
    /// Read, or no file: no values yet. An entry whose value is empty is left out: it is
    /// asked for as a missing one.
    Loaded(BTreeMap<String, String>),
    /// The file does not load: nothing that names a `${user.…}` is resolved until it does,
    /// and nothing is written over it.
    Broken(FileProblem),
}

/// Reads the `[vars]` of `personal/user.toml`. No file is no values.
pub(crate) fn load_user_variables(personal: &Path) -> UserVariables {
    let file = personal.join(USER_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return UserVariables::Loaded(BTreeMap::new());
        }
        Err(error) => {
            return UserVariables::Broken(FileProblem::unreadable(&file, &error));
        }
    };
    match parse_user_variables(&file, &text) {
        Ok(vars) => UserVariables::Loaded(vars),
        Err(problem) => UserVariables::Broken(problem),
    }
}

/// The `[vars]` of a `user.toml`'s text. The rest of the file is SpelaionDB's and is not
/// judged here, but a newer `schema_version` is refused: its `[vars]` may mean something else.
fn parse_user_variables(file: &Path, text: &str) -> Result<BTreeMap<String, String>, FileProblem> {
    #[derive(serde::Deserialize)]
    struct UserText {
        schema_version: Option<toml::Spanned<toml::Value>>,
        vars: Option<toml::Spanned<toml::Value>>,
    }
    // Only the message and position of an error: a line of this file may hold anything.
    let read: UserText =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    if let Some(version) = read.schema_version {
        let span = Some(version.span());
        match version.into_inner() {
            toml::Value::Integer(found) if found > i64::from(SCHEMA_VERSION) => {
                return Err(FileProblem::at(
                    file,
                    text,
                    span,
                    ProblemKind::NewerVersion { found },
                    format!(
                        "a newer version wrote this file (schema_version {found}); this one \
                         reads up to {SCHEMA_VERSION}, and leaves the file as it is"
                    ),
                )
                .because(crate::problem::ProblemReason::NewerVersion {
                    found,
                    reads: SCHEMA_VERSION,
                }));
            }
            toml::Value::Integer(found) if found >= 1 => {}
            _ => {
                return Err(FileProblem::at(
                    file,
                    text,
                    span,
                    ProblemKind::Invalid,
                    format!("`schema_version` is {SCHEMA_VERSION}"),
                )
                .because(crate::problem::ProblemReason::WrongSchemaVersion {
                    expected: SCHEMA_VERSION,
                    found: None,
                }));
            }
        }
    }
    let Some(vars) = read.vars else {
        return Ok(BTreeMap::new());
    };
    let span = Some(vars.span());
    let toml::Value::Table(table) = vars.into_inner() else {
        return Err(FileProblem::at(
            file,
            text,
            span,
            ProblemKind::Invalid,
            "`vars` is a table: `[vars]`, then `name = \"value\"` lines",
        ));
    };
    let mut values = BTreeMap::new();
    for (name, value) in table {
        let toml::Value::String(value) = value else {
            // Never the value: it may be anything.
            return Err(FileProblem::at(
                file,
                text,
                span.clone(),
                ProblemKind::Invalid,
                format!("the value of `{name}` in `[vars]` is text: write it in quotes"),
            ));
        };
        if !value.trim().is_empty() {
            values.insert(name, value);
        }
    }
    Ok(values)
}

/// Why `user.toml` was not changed. Its file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum UserFileError {
    #[error("`{name}` cannot name a variable: letters, digits, `_`, `-` and `.`")]
    InvalidName { name: String },

    #[error("the value of `${{user.{name}}}` cannot be empty")]
    EmptyValue { name: String },

    /// The file as it is does not load: it is never rewritten, so nothing in it is lost.
    #[error("not saved, the file as it is does not load: {0}")]
    Refused(FileProblem),

    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },

    /// What would be written does not read back as the values given: a fault of this
    /// program, refused rather than written.
    #[error("{}: not saved, the new file would not read back as saved: {detail}", file.display())]
    WouldNotReadBack { file: PathBuf, detail: String },
}

/// Sets `values` in the `[vars]` of `personal/user.toml`, creating the file if there is none:
/// what the person types when a server needs a value they have not given yet. Only those
/// entries change; every other line, comment and table of the file stays as it was (it is
/// SpelaionDB's file too). A value is written without its surrounding spaces. Returns the file.
///
/// Variables are not for secrets: a password is a reference (`password = { secret = … }`).
pub fn set_user_variables(
    personal: &Path,
    values: &BTreeMap<String, String>,
) -> Result<PathBuf, UserFileError> {
    for (name, value) in values {
        if !valid_variable_name(name) {
            return Err(UserFileError::InvalidName { name: name.clone() });
        }
        if value.trim().is_empty() {
            return Err(UserFileError::EmptyValue { name: name.clone() });
        }
    }
    let file = personal.join(USER_FILE);
    let io_error = |source| UserFileError::Io {
        file: file.clone(),
        source,
    };
    let existing = match std::fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(io_error(error)),
    };
    let mut document = match &existing {
        Some(text) => {
            parse_user_variables(&file, text).map_err(UserFileError::Refused)?;
            text.parse::<DocumentMut>()
                .map_err(|error| UserFileError::WouldNotReadBack {
                    file: file.clone(),
                    detail: error.message().to_owned(),
                })?
        }
        None => {
            let mut document = DocumentMut::new();
            document["schema_version"] = toml_edit::value(i64::from(SCHEMA_VERSION));
            document
        }
    };
    if !document.contains_key("vars") {
        document["vars"] = toml_edit::Item::Table(toml_edit::Table::new());
    }
    let vars = document["vars"].as_table_like_mut().ok_or_else(|| {
        // `parse_user_variables` refused any other shape already.
        UserFileError::WouldNotReadBack {
            file: file.clone(),
            detail: "`vars` is not a table".into(),
        }
    })?;
    let mut added = false;
    for (name, value) in values {
        let value = value.trim();
        let unchanged = vars
            .get(name)
            .and_then(|item| item.as_str())
            .is_some_and(|old| old == value);
        if !unchanged {
            match vars.get_mut(name).and_then(|item| item.as_value_mut()) {
                // Keeps the comment after the old value, and the key as it was written.
                Some(old) => {
                    let decor = old.decor().clone();
                    *old = toml_edit::Value::from(value);
                    *old.decor_mut() = decor;
                }
                None => {
                    vars.insert(name, toml_edit::value(value));
                    added = true;
                }
            }
        }
    }
    // An inline `vars = { … }` is one line: re-spaced whole, so a key added at its end does
    // not keep the old last value's trailing space before the comma.
    if added && let Some(inline) = document["vars"].as_inline_table_mut() {
        inline.fmt();
    }
    let text = document.to_string();
    let read_back =
        parse_user_variables(&file, &text).map_err(|problem| UserFileError::WouldNotReadBack {
            file: file.clone(),
            detail: problem.message,
        })?;
    for (name, value) in values {
        if read_back.get(name).map(String::as_str) != Some(value.trim()) {
            return Err(UserFileError::WouldNotReadBack {
                file,
                detail: format!("`{name}` differs"),
            });
        }
    }
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(file);
    }
    std::fs::create_dir_all(personal).map_err(io_error)?;
    // A new file is the owner's only (on Unix); an existing one keeps its mode.
    atomic::replace(&file, text.as_bytes()).map_err(io_error)?;
    Ok(file)
}

/// Removes `${user.<name>}`'s value from `personal/user.toml`, keeping everything else the
/// file says, its comments and its order (it is SpelaionDB's file too). A file that does not
/// load is never rewritten; a variable that is not there changes nothing.
pub fn remove_user_variable(personal: &Path, name: &str) -> Result<PathBuf, UserFileError> {
    let file = personal.join(USER_FILE);
    let io_error = |source| UserFileError::Io {
        file: file.clone(),
        source,
    };
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(file),
        Err(error) => return Err(io_error(error)),
    };
    parse_user_variables(&file, &text).map_err(UserFileError::Refused)?;
    let mut document =
        text.parse::<DocumentMut>()
            .map_err(|error| UserFileError::WouldNotReadBack {
                file: file.clone(),
                detail: error.message().to_owned(),
            })?;
    let removed = document
        .get_mut("vars")
        .and_then(toml_edit::Item::as_table_like_mut)
        .and_then(|vars| vars.remove(name))
        .is_some();
    if !removed {
        return Ok(file);
    }
    let after = document.to_string();
    let read_back =
        parse_user_variables(&file, &after).map_err(|problem| UserFileError::WouldNotReadBack {
            file: file.clone(),
            detail: problem.message,
        })?;
    if read_back.contains_key(name) {
        return Err(UserFileError::WouldNotReadBack {
            file,
            detail: format!("`{name}` is still there"),
        });
    }
    atomic::replace(&file, after.as_bytes()).map_err(io_error)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_cut_into_its_variables() {
        assert_eq!(
            parse("${user.name}@db-${env:REGION}").unwrap(),
            [
                Piece::User("name"),
                Piece::Text("@db-"),
                Piece::Env("REGION")
            ]
        );
        assert_eq!(parse("plain").unwrap(), [Piece::Text("plain")]);
        assert_eq!(
            parse("cost $$5 and $x").unwrap(),
            [
                Piece::Text("cost "),
                Piece::Text("$"),
                Piece::Text("5 and "),
                Piece::Text("$"),
                Piece::Text("x")
            ]
        );
        assert_eq!(parse("").unwrap(), []);
    }

    #[test]
    fn a_malformed_variable_says_what_to_write() {
        for (text, expected) in [
            ("${user.name", "not closed"),
            ("${other}", "not a variable"),
            ("${}", "not a variable"),
            ("${user.}", "no valid name"),
            ("${env:}", "no valid name"),
            ("${user.a b}", "no valid name"),
            ("${user.ä}", "no valid name"),
        ] {
            let error = parse(text).unwrap_err();
            assert!(error.contains(expected), "{text}: {error}");
        }
    }

    #[test]
    fn names_are_letters_digits_and_three_signs() {
        for good in ["name", "deploy_key", "kube-context", "a.b", "X1"] {
            assert!(valid_variable_name(good), "{good}");
        }
        for bad in ["", "a b", "a/b", "a:b", "ñ", "a$"] {
            assert!(!valid_variable_name(bad), "{bad}");
        }
    }
}
