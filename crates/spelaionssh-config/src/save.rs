//! Saving a server or a cluster: its file written whole and atomically, keeping its comments and
//! order, so a change made in the app is a small diff (ADR-008, TEAM-10).

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use toml_edit::{DocumentMut, Item, TableLike, Value};

use crate::ConnectionId;
use crate::atomic;
use crate::clusters::{CLUSTER_SCHEMA_URL, ClusterFile, parse_cluster};
use crate::folder::{IdProblem, SERVERS_DIR, invalid_id, server_path};
use crate::model::{
    FOLDER_FILE, FOLDER_SCHEMA_URL, FolderFile, SCHEMA_VERSION, SERVER_SCHEMA_URL, ServerFile,
    parse_folder, parse_server,
};
use crate::problem::FileProblem;

/// Why a server or a cluster was not saved. Its file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("`{id}` cannot be an id: {reason}")]
    InvalidId { id: String, reason: IdProblem },

    #[error("a file is saved with schema_version {SCHEMA_VERSION}, not {found}")]
    WrongVersion { found: u32 },

    /// The file on disk does not load (a newer version wrote it, or it is broken): it is never
    /// rewritten, so nothing in it is lost.
    #[error("not saved, the file as it is does not load: {0}")]
    Refused(FileProblem),

    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },

    /// What would be written does not read back as what was given: a fault of this
    /// program, refused rather than written.
    #[error("{}: not saved, the new file would not read back as saved: {detail}", file.display())]
    WouldNotReadBack { file: PathBuf, detail: String },
}

/// Saves `server` as `id` in the personal folder: `servers/<id>.toml`, with its folders. A
/// new file starts with its `#:schema` comment. An existing one keeps its comments, its order
/// and the way each unchanged value is written: only the lines of what changed change. Returns
/// the file.
pub fn save_personal_server(
    personal: &Path,
    id: &ConnectionId,
    server: &ServerFile,
) -> Result<PathBuf, SaveError> {
    save_server(&personal.join(SERVERS_DIR), id, server)
}

pub(crate) fn save_server(
    servers: &Path,
    id: &ConnectionId,
    server: &ServerFile,
) -> Result<PathBuf, SaveError> {
    check_id_and_version(id.as_str(), server.schema_version)?;
    let file = server_path(servers, id);
    let fresh = fresh_document(server).map_err(|detail| SaveError::WouldNotReadBack {
        file: file.clone(),
        detail,
    })?;
    save_document(file, server, fresh, parse_server)
}

/// Saves `cluster` as `id` under `clusters` (a layer's `clusters/`), as
/// [`save_server`] saves a server: a new file starts with its `#:schema` comment, an existing
/// one keeps its comments and order, and one that does not load is never written over.
pub(crate) fn save_cluster(
    clusters: &Path,
    id: &str,
    cluster: &ClusterFile,
) -> Result<PathBuf, SaveError> {
    check_id_and_version(id, cluster.schema_version)?;
    let file = server_path(clusters, &ConnectionId::new(id));
    let fresh = toml::to_string(cluster)
        .map_err(|error| error.to_string())
        .and_then(|body| {
            let mut document: DocumentMut = format!(
                "#:schema {CLUSTER_SCHEMA_URL}
{body}"
            )
            .parse()
            .map_err(|error: toml_edit::TomlError| error.message().to_owned())?;
            inline_below(document.as_table_mut(), &[]);
            Ok(document)
        })
        .map_err(|detail| SaveError::WouldNotReadBack {
            file: file.clone(),
            detail,
        })?;
    save_document(file, cluster, fresh, parse_cluster)
}

/// Saves `folder` as the `_folder.toml` of `directory`, as [`save_server`] saves a server: an
/// existing one keeps its comments and order, and one that does not load is never written over.
pub(crate) fn save_folder_file(
    directory: &Path,
    folder: &FolderFile,
) -> Result<PathBuf, SaveError> {
    if folder.schema_version != SCHEMA_VERSION {
        return Err(SaveError::WrongVersion {
            found: folder.schema_version,
        });
    }
    let file = directory.join(FOLDER_FILE);
    let fresh = fresh_with_defaults(folder, FOLDER_SCHEMA_URL).map_err(|detail| {
        SaveError::WouldNotReadBack {
            file: file.clone(),
            detail,
        }
    })?;
    save_document(file, folder, fresh, parse_folder)
}

fn check_id_and_version(id: &str, schema_version: u32) -> Result<(), SaveError> {
    if let Some(reason) = invalid_id(id) {
        return Err(SaveError::InvalidId {
            id: id.to_owned(),
            reason,
        });
    }
    if schema_version != SCHEMA_VERSION {
        return Err(SaveError::WrongVersion {
            found: schema_version,
        });
    }
    Ok(())
}

/// Writes `fresh`, the document of `value`, as `file`: merged into the file there (which must
/// load, by `parse`) so its comments and order stay, read back as `value` before anything is
/// written, then replaced atomically. Nothing is written when nothing changed.
fn save_document<T: PartialEq>(
    file: PathBuf,
    value: &T,
    fresh: DocumentMut,
    parse: fn(&Path, &str) -> Result<T, FileProblem>,
) -> Result<PathBuf, SaveError> {
    let io_error = |source| SaveError::Io {
        file: file.clone(),
        source,
    };
    let existing = match std::fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(io_error(error)),
    };
    let text = match &existing {
        Some(old) => {
            parse(&file, old).map_err(SaveError::Refused)?;
            let mut document: DocumentMut =
                old.parse()
                    .map_err(|error: toml_edit::TomlError| SaveError::WouldNotReadBack {
                        file: file.clone(),
                        detail: error.message().to_owned(),
                    })?;
            merge_tables(document.as_table_mut(), fresh.as_table(), false);
            document.to_string()
        }
        None => fresh.to_string(),
    };
    match parse(&file, &text) {
        Ok(read_back) if read_back == *value => {}
        Ok(_) => {
            return Err(SaveError::WouldNotReadBack {
                file,
                detail: "a value differs".into(),
            });
        }
        Err(problem) => {
            return Err(SaveError::WouldNotReadBack {
                file,
                detail: problem.message,
            });
        }
    }
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(file);
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(&file, text.as_bytes()).map_err(io_error)?;
    Ok(file)
}

/// Why a server was not deleted. Its file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum DeleteError {
    #[error("`{id}` cannot be a server's id: {reason}")]
    InvalidId { id: String, reason: IdProblem },

    #[error("{}: there is no such server", file.display())]
    NotFound { file: PathBuf },

    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
}

/// Deletes server `id` of the personal folder: its file, `servers/<id>.toml`, whether it loads
/// or not. The folders it was in stay, with their `_folder.toml`. Returns the file.
///
/// Nothing refers to a server by its id yet (a route names a network profile, ADR-017): when
/// something does, refusing to delete one that is used, naming who uses it (CONN-6), goes here.
pub fn delete_personal_server(personal: &Path, id: &ConnectionId) -> Result<PathBuf, DeleteError> {
    delete_server(&personal.join(SERVERS_DIR), id)
}

/// Deletes server `id` of the `servers/` directory `servers`.
pub(crate) fn delete_server(servers: &Path, id: &ConnectionId) -> Result<PathBuf, DeleteError> {
    if let Some(reason) = invalid_id(id.as_str()) {
        return Err(DeleteError::InvalidId {
            id: id.as_str().to_owned(),
            reason,
        });
    }
    let file = server_path(servers, id);
    match std::fs::remove_file(&file) {
        Ok(()) => Ok(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(DeleteError::NotFound { file })
        }
        Err(source) => Err(DeleteError::Io { file, source }),
    }
}

/// `server` as a new file: its `#:schema` comment, then its fields in the schema's order,
/// `[terminal]` and `[session]` as tables and anything deeper inline
/// (`password = { secret = "…" }`).
fn fresh_document(server: &ServerFile) -> Result<DocumentMut, String> {
    fresh_with_defaults(server, SERVER_SCHEMA_URL)
}

/// [`fresh_document`] for a server's or a folder's file, which say the same things.
fn fresh_with_defaults(value: &impl Serialize, schema: &str) -> Result<DocumentMut, String> {
    let body = toml::to_string(value).map_err(|error| error.to_string())?;
    let mut document: DocumentMut = format!("#:schema {schema}\n{body}")
        .parse()
        .map_err(|error: toml_edit::TomlError| error.message().to_owned())?;
    inline_below(document.as_table_mut(), &["terminal", "session"]);
    Ok(document)
}

/// Makes every table of `table` inline, except those named in `keep`, whose own tables are
/// made inline; and every array of tables an inline array (`knock = [{ port = 7000 }]`).
pub(crate) fn inline_below(table: &mut toml_edit::Table, keep: &[&str]) {
    let keys: Vec<String> = table.iter().map(|(key, _)| key.to_owned()).collect();
    for key in keys {
        let Some(item) = table.get_mut(&key) else {
            continue;
        };
        if !item.is_table() && !item.is_array_of_tables() {
            continue;
        }
        if keep.contains(&key.as_str()) {
            if let Some(inner) = item.as_table_mut() {
                inline_below(inner, &[]);
            }
            continue;
        }
        let taken = std::mem::take(item);
        *item = match taken.into_value() {
            Ok(mut value) => {
                value.decor_mut().clear();
                Item::Value(value)
            }
            Err(taken) => taken,
        };
        // A table's key is written `[key]`; as `key = …` it takes the usual spacing.
        if let Some(mut key) = table.key_mut(&key) {
            key.fmt();
        }
    }
}

/// Makes `old` say what `new` says, touching only what differs: a key `new` lacks is
/// removed, a new one is added at the end, a changed value is replaced keeping its comments,
/// and a table is merged key by key. `inline` says whether `old` is an inline table.
pub(crate) fn merge_tables(old: &mut dyn TableLike, new: &dyn TableLike, inline: bool) {
    let stale: Vec<String> = old
        .iter()
        .map(|(key, _)| key.to_owned())
        .filter(|key| !new.contains_key(key))
        .collect();
    for key in stale {
        old.remove(&key);
    }
    for (key, new_item) in new.iter() {
        match old.get_mut(key) {
            Some(old_item) => {
                // `[[forwards]]` tables written as `forwards = [{ … }]`: the key loses the
                // header's spacing and takes the usual one.
                let was_header = old_item.is_table() || old_item.is_array_of_tables();
                merge_item(old_item, new_item);
                let now_value = old.get(key).is_some_and(Item::is_value);
                if was_header
                    && now_value
                    && let Some(mut key) = old.key_mut(key)
                {
                    key.fmt();
                }
            }
            None => {
                let item = if inline {
                    match new_item.clone().into_value() {
                        Ok(value) => Item::Value(value),
                        Err(item) => item,
                    }
                } else {
                    new_item.clone()
                };
                old.insert(key, item);
            }
        }
    }
}

fn merge_item(old: &mut Item, new: &Item) {
    // `[[hops]]` with as many tables as before: each merged with its own, keeping its comments.
    if let (Some(old_tables), Some(new_tables)) =
        (old.as_array_of_tables_mut(), new.as_array_of_tables())
        && old_tables.len() == new_tables.len()
    {
        for (old_table, new_table) in old_tables.iter_mut().zip(new_tables.iter()) {
            merge_tables(old_table, new_table, false);
        }
        return;
    }
    if let (true, Some(new_table)) = (old.is_table_like(), new.as_table_like()) {
        let inline = old.is_inline_table();
        if let Some(old_table) = old.as_table_like_mut() {
            merge_tables(old_table, new_table, inline);
            return;
        }
    }
    match (old.as_value_mut(), new.as_value()) {
        (Some(old_value), Some(new_value)) => {
            if !same_value(old_value, new_value) {
                // The comment after the old value stays after the new one.
                let decor = old_value.decor().clone();
                *old_value = new_value.clone();
                *old_value.decor_mut() = decor;
            }
        }
        _ => *old = new.clone(),
    }
}

/// Whether two values say the same, however each is written (quotes, spacing, comments).
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.value() == b.value(),
        (Value::Integer(a), Value::Integer(b)) => a.value() == b.value(),
        (Value::Float(a), Value::Float(b)) => a.value().to_bits() == b.value().to_bits(),
        (Value::Boolean(a), Value::Boolean(b)) => a.value() == b.value(),
        (Value::Datetime(a), Value::Datetime(b)) => a.value() == b.value(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same_value(a, b))
        }
        (Value::InlineTable(a), Value::InlineTable(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same_value(a, b)))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::ProblemKind;
    use crate::model::{PasswordRef, SessionSection, TerminalSection};

    fn id(id: &str) -> ConnectionId {
        ConnectionId::new(id)
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn tables_of_a_list_saved_again_are_written_as_one_line_with_the_usual_spacing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("web.toml");
        fs::write(
            &file,
            "schema_version = 1\nhost = \"h\"\n\n[[forwards]]\ntype = \"dynamic\"\nport = 1080\n",
        )
        .unwrap();
        let mut server = crate::model::parse_server(&file, &read(&file)).unwrap();
        server.port = Some(2222);
        save_server(dir.path(), &id("web"), &server).unwrap();
        let text = read(&file);
        assert!(
            text.contains("forwards = [{ type = \"dynamic\", port = 1080 }]"),
            "{text}"
        );
        // One that starts with the session keeps saying so (SSH-174).
        server.forwards.as_mut().unwrap()[0].with_session = Some(true);
        save_server(dir.path(), &id("web"), &server).unwrap();
        let text = read(&file);
        assert!(
            text.contains("forwards = [{ type = \"dynamic\", port = 1080, with_session = true }]"),
            "{text}"
        );
    }

    /// The lines of `before` that are not in `after`, and those of `after` not in `before`,
    /// in order: a plain line diff, enough for files this small.
    fn changed_lines(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
        let before: Vec<&str> = before.lines().collect();
        let after: Vec<&str> = after.lines().collect();
        // Longest common subsequence.
        let mut table = vec![vec![0usize; after.len() + 1]; before.len() + 1];
        for i in (0..before.len()).rev() {
            for j in (0..after.len()).rev() {
                table[i][j] = if before[i] == after[j] {
                    table[i + 1][j + 1] + 1
                } else {
                    table[i + 1][j].max(table[i][j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        let (mut removed, mut added) = (Vec::new(), Vec::new());
        while i < before.len() && j < after.len() {
            if before[i] == after[j] {
                i += 1;
                j += 1;
            } else if table[i + 1][j] >= table[i][j + 1] {
                removed.push(before[i].to_owned());
                i += 1;
            } else {
                added.push(after[j].to_owned());
                j += 1;
            }
        }
        removed.extend(before[i..].iter().map(|l| (*l).to_owned()));
        added.extend(after[j..].iter().map(|l| (*l).to_owned()));
        (removed, added)
    }

    const COMMENTED: &str = r#"#:schema https://spelaion.dev/schema/ssh/server.schema.json
# The deploy account of web 2: ask Ana before changing it.
schema_version = 1
name = "Web 2 (deploy account)"

host = "web-2.prod.internal"
port = 2222   # the firewall's
user = 'deploy'
auth = [ "key" ]
identity_file = "~/.ssh/deploy_ed25519"

[session]
# Runs as the app's user.
command = "sudo -iu app"
env = { LANG = "C.UTF-8" }
"#;

    fn commented(dir: &Path) -> (PathBuf, ServerFile) {
        let path = dir.join(SERVERS_DIR).join("prod").join("web-2.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, COMMENTED).unwrap();
        let server = parse_server(&path, COMMENTED).unwrap();
        (path, server)
    }

    #[test]
    fn a_new_file_starts_with_its_schema_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut server = ServerFile::new("web-1.example");
        server.name = Some("Web 1".into());
        server.user = Some("ana".into());
        server.password = Some(PasswordRef::new("prompt"));
        server.terminal = Some(TerminalSection {
            term_type: None,
            encoding: Some("iso-8859-1".into()),
            scheme: None,
        });
        server.session = Some(SessionSection {
            env: Some([("LANG".to_owned(), "C".to_owned())].into_iter().collect()),
            ..SessionSection::default()
        });
        let path = save_personal_server(dir.path(), &id("lab/web-1"), &server).unwrap();
        assert_eq!(
            path,
            dir.path().join("servers").join("lab").join("web-1.toml")
        );
        let text = read(&path);
        assert!(
            text.starts_with(&format!(
                "#:schema {SERVER_SCHEMA_URL}\nschema_version = 1\n"
            )),
            "{text}"
        );
        // A reference reads as one; deeper tables are inline.
        assert!(
            text.contains("password = { secret = \"prompt\" }"),
            "{text}"
        );
        assert!(text.contains("[terminal]"), "{text}");
        assert!(text.contains("env = { LANG = \"C\" }"), "{text}");
        assert_eq!(parse_server(&path, &text).unwrap(), server);
    }

    #[test]
    fn a_save_changes_only_the_edited_lines() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut server) = commented(dir.path());

        // A changed value: one line, its comment kept.
        server.port = Some(2223);
        save_personal_server(dir.path(), &id("prod/web-2"), &server).unwrap();
        let after = read(&path);
        assert_eq!(
            changed_lines(COMMENTED, &after),
            (
                vec!["port = 2222   # the firewall's".to_owned()],
                vec!["port = 2223   # the firewall's".to_owned()]
            )
        );

        // A new value: one line added.
        let before = after;
        server.tags = Some(vec!["web".into()]);
        save_personal_server(dir.path(), &id("prod/web-2"), &server).unwrap();
        let after = read(&path);
        assert_eq!(
            changed_lines(&before, &after),
            (vec![], vec!["tags = [\"web\"]".to_owned()])
        );

        // A removed value: one line removed.
        let before = after;
        server.identity_file = None;
        save_personal_server(dir.path(), &id("prod/web-2"), &server).unwrap();
        let after = read(&path);
        assert_eq!(
            changed_lines(&before, &after),
            (
                vec!["identity_file = \"~/.ssh/deploy_ed25519\"".to_owned()],
                vec![]
            )
        );

        // A variable added inside an inline table: only that line.
        let before = after;
        let session = server.session.as_mut().unwrap();
        session
            .env
            .as_mut()
            .unwrap()
            .insert("TZ".into(), "UTC".into());
        save_personal_server(dir.path(), &id("prod/web-2"), &server).unwrap();
        let after = read(&path);
        let (removed, added) = changed_lines(&before, &after);
        assert_eq!(removed, ["env = { LANG = \"C.UTF-8\" }"]);
        assert_eq!(added.len(), 1);
        assert!(
            added[0].starts_with("env = { LANG = \"C.UTF-8\""),
            "{after}"
        );
        assert!(added[0].contains("TZ = \"UTC\""), "{after}");

        // Comments, the single quotes and the spacing of what did not change are kept.
        for kept in [
            "# The deploy account of web 2: ask Ana before changing it.",
            "user = 'deploy'",
            "auth = [ \"key\" ]",
            "# Runs as the app's user.",
        ] {
            assert!(after.contains(kept), "{kept} in {after}");
        }
        assert_eq!(parse_server(&path, &after).unwrap(), server);
    }

    #[test]
    fn saving_what_is_there_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (path, server) = commented(dir.path());
        save_personal_server(dir.path(), &id("prod/web-2"), &server).unwrap();
        assert_eq!(read(&path), COMMENTED);
    }

    #[test]
    fn a_table_is_added_and_removed_whole() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut server) = commented(dir.path());
        server.session = None;
        server.terminal = Some(TerminalSection {
            term_type: Some("vt100".into()),
            encoding: None,
            scheme: None,
        });
        save_personal_server(dir.path(), &id("prod/web-2"), &server).unwrap();
        let after = read(&path);
        assert!(
            !after.contains("[session]") && !after.contains("sudo"),
            "{after}"
        );
        assert!(after.contains("[terminal]\ntype = \"vt100\""), "{after}");
        assert_eq!(parse_server(&path, &after).unwrap(), server);
    }

    #[test]
    fn a_newer_file_is_never_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers").join("web.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let newer = "schema_version = 2\nhost = \"h\"\nsomething_new = true\n";
        fs::write(&path, newer).unwrap();
        let error =
            save_personal_server(dir.path(), &id("web"), &ServerFile::new("other")).unwrap_err();
        match error {
            SaveError::Refused(problem) => {
                assert_eq!(problem.kind, ProblemKind::NewerVersion { found: 2 });
            }
            other => panic!("{other}"),
        }
        assert_eq!(read(&path), newer);
    }

    #[test]
    fn a_broken_file_is_never_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("servers").join("web.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let broken = "schema_version = 1\nhost = \"h\"\nhots = \"typo\"\n";
        fs::write(&path, broken).unwrap();
        let error =
            save_personal_server(dir.path(), &id("web"), &ServerFile::new("h")).unwrap_err();
        assert!(matches!(error, SaveError::Refused(_)), "{error}");
        assert_eq!(read(&path), broken);
    }

    #[test]
    fn only_a_valid_id_and_the_current_version_are_saved() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["../outside", "_folder", "prod/_folder", "", "a//b"] {
            let error =
                save_personal_server(dir.path(), &id(bad), &ServerFile::new("h")).unwrap_err();
            assert!(
                matches!(error, SaveError::InvalidId { .. }),
                "{bad}: {error}"
            );
        }
        let mut server = ServerFile::new("h");
        server.schema_version = 2;
        let error = save_personal_server(dir.path(), &id("web"), &server).unwrap_err();
        assert!(
            matches!(error, SaveError::WrongVersion { found: 2 }),
            "{error}"
        );
        assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    #[test]
    fn a_save_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut server) = commented(dir.path());
        for port in 1..=5 {
            server.port = Some(port);
            save_personal_server(dir.path(), &id("prod/web-2"), &server).unwrap();
        }
        let names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["web-2.toml"]);
    }

    #[test]
    fn a_delete_removes_the_file_loaded_or_not_and_keeps_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = commented(dir.path());
        let folder_file = path.parent().unwrap().join(crate::FOLDER_FILE);
        fs::write(
            &folder_file,
            "schema_version = 1
",
        )
        .unwrap();
        let deleted = delete_personal_server(dir.path(), &id("prod/web-2")).unwrap();
        assert_eq!(deleted, path);
        assert!(!path.exists());
        assert!(folder_file.exists(), "the folder and its defaults stay");

        // A file that does not load is deleted all the same.
        let broken = dir.path().join(SERVERS_DIR).join("broken.toml");
        fs::write(
            &broken,
            "schema_version = 99
",
        )
        .unwrap();
        delete_personal_server(dir.path(), &id("broken")).unwrap();
        assert!(!broken.exists());
    }

    #[test]
    fn a_delete_of_nothing_or_of_a_bad_id_touches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let error = delete_personal_server(dir.path(), &id("gone")).unwrap_err();
        assert!(matches!(error, DeleteError::NotFound { .. }), "{error}");
        // `..` never reaches a file outside `servers/`.
        let outside = dir.path().join("keep.toml");
        fs::write(&outside, "x").unwrap();
        let error = delete_personal_server(dir.path(), &id("../keep")).unwrap_err();
        assert!(matches!(error, DeleteError::InvalidId { .. }), "{error}");
        assert!(outside.exists());
    }
}
