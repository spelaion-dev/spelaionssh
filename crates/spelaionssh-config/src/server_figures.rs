//! Which servers' sessions show their CPU, memory and disk (ADR-041, TERM-13): the person's own
//! `ssh/server-figures.toml`, the only place it is written. A server's file and `_folder.toml`
//! have no field for it, so a team folder has nowhere to turn it on for everybody. It is off for
//! a server no entry reaches, and for every one while the file does not load.
//!
//! An entry is a server's, or a folder of the tree's and then for all there is in it. The nearest
//! decides: the server's own, then each folder's going up.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Deserialize;
use toml_edit::{DocumentMut, Item, TableLike, Value};

use crate::agents::folder_root;
use crate::model::SCHEMA_VERSION;
use crate::problem::{FileProblem, ProblemKind};
use crate::{ConnectionId, ConnectionKey, FolderRoot, TreeFolder};

/// The file of whose figures are shown, under the personal folder.
pub const SERVER_FIGURES_FILE: &str = "ssh/server-figures.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FiguresFile {
    schema_version: u32,
    #[serde(default)]
    show: Vec<ShowEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowEntry {
    /// Its team folder's root; none for the person's own.
    #[serde(default)]
    folder: Option<String>,
    /// A server's id. Exactly one of `server` and `tree_folder`.
    #[serde(default)]
    server: Option<String>,
    /// A folder of the tree, by its path; `""` for the whole of its layer.
    #[serde(default)]
    tree_folder: Option<String>,
    on: bool,
}

/// What an entry is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FiguresTarget {
    Server(ConnectionKey),
    /// Every server in the folder, but those a nearer entry is about.
    Folder(TreeFolder),
}

/// `ssh/server-figures.toml` as loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FiguresState {
    /// Read, or no file.
    Loaded(Vec<(FiguresTarget, bool)>),
    /// It does not load: nothing is on until it does.
    Broken(FileProblem),
}

impl FiguresState {
    pub(crate) fn on(&self, target: &FiguresTarget) -> bool {
        match self {
            FiguresState::Loaded(entries) => nearest(entries, target),
            FiguresState::Broken(_) => false,
        }
    }

    pub(crate) fn problem(&self) -> Option<&FileProblem> {
        match self {
            FiguresState::Loaded(_) => None,
            FiguresState::Broken(problem) => Some(problem),
        }
    }
}

pub(crate) fn load_server_figures(personal: &Path) -> FiguresState {
    let file = personal.join(SERVER_FIGURES_FILE);
    match std::fs::read_to_string(&file) {
        Ok(text) => match entries_of(&file, &text) {
            Ok(entries) => FiguresState::Loaded(entries),
            Err(problem) => FiguresState::Broken(problem),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => FiguresState::Loaded(Vec::new()),
        Err(error) => FiguresState::Broken(FileProblem::unreadable(&file, &error)),
    }
}

fn entries_of(file: &Path, text: &str) -> Result<Vec<(FiguresTarget, bool)>, FileProblem> {
    crate::model::check_version(file, text)?;
    let parsed: FiguresFile =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    debug_assert_eq!(parsed.schema_version, SCHEMA_VERSION);
    let mut entries: Vec<(FiguresTarget, bool)> = Vec::with_capacity(parsed.show.len());
    for (number, entry) in parsed.show.iter().enumerate() {
        let refused = |why: &str| {
            let message = format!("show entry {} {why}", number + 1);
            FileProblem::new(file, ProblemKind::Invalid, message)
        };
        let target = target_of(
            entry.folder.as_deref(),
            entry.server.as_deref(),
            entry.tree_folder.as_deref(),
        )
        .map_err(refused)?;
        if entries.iter().any(|(other, _)| *other == target) {
            return Err(refused("is about what an entry before it is: keep one"));
        }
        entries.push((target, entry.on));
    }
    Ok(entries)
}

/// What an entry is about, or why it names nothing it may.
fn target_of(
    folder: Option<&str>,
    server: Option<&str>,
    tree_folder: Option<&str>,
) -> Result<FiguresTarget, &'static str> {
    let folder = folder.map(folder_root);
    match (server, tree_folder) {
        (Some(server), None) => Ok(FiguresTarget::Server(ConnectionKey {
            folder,
            id: ConnectionId::new(server.trim()),
        })),
        (None, Some(path)) => Ok(FiguresTarget::Folder(TreeFolder {
            layer: folder,
            path: path.trim().trim_matches('/').to_owned(),
        })),
        (Some(_), Some(_)) => Err("names both a `server` and a `tree_folder`: name one"),
        (None, None) => Err("names neither a `server` nor a `tree_folder`"),
    }
}

/// What the entry nearest to `target` says: its own, then each folder's going up to the whole
/// of its layer. Off when there is none, and for a quick connection, which is in no folder.
fn nearest(entries: &[(FiguresTarget, bool)], target: &FiguresTarget) -> bool {
    let says = |of: &FiguresTarget| {
        entries
            .iter()
            .find_map(|(entry, on)| (entry == of).then_some(*on))
    };
    let (layer, path) = match target {
        FiguresTarget::Server(key) if key.is_quick() => return false,
        FiguresTarget::Server(key) => (&key.folder, key.id.as_str()),
        FiguresTarget::Folder(folder) => (&folder.layer, folder.path.as_str()),
    };
    if let Some(on) = says(target) {
        return on;
    }
    let mut below = path;
    while !below.is_empty() {
        below = below.rsplit_once('/').map_or("", |(above, _)| above);
        let folder = FiguresTarget::Folder(TreeFolder {
            layer: layer.clone(),
            path: below.to_owned(),
        });
        if let Some(on) = says(&folder) {
            return on;
        }
    }
    false
}

/// Why whose figures are shown could not be written.
#[derive(Debug, thiserror::Error)]
pub enum FiguresWriteError {
    /// The file does not load: it is not overwritten, so nothing the person wrote is lost.
    #[error("{0}; fix it before changing whose CPU, memory and disk are shown")]
    Broken(FileProblem),
    #[error("{file} could not be written: {source}", file = file.display())]
    Io {
        file: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Turns the figures on or off for `target` in the person's file, created if missing. What the
/// folders above it say already is not written again: `target` then has no entry. Every other
/// entry, and every comment, is kept as written; a file that does not load is refused, never
/// overwritten.
pub fn set_server_figures(
    personal: &Path,
    target: &FiguresTarget,
    on: bool,
) -> Result<(), FiguresWriteError> {
    let _changing = changing();
    let file = personal.join(SERVER_FIGURES_FILE);
    let mut document = editable(personal, &file)?;
    each_entry(&mut document, &mut |entry| {
        target_named(entry).as_ref() != Some(target)
    });
    let left = entries_of(&file, &document.to_string()).map_err(FiguresWriteError::Broken)?;
    if nearest(&left, target) != on {
        add(&mut document, target, on);
    }
    write(&file, &document)
}

/// Takes the entries of the person's file along with what they are about: `place` says what each
/// is about now, or `None` for one that goes. Nothing is written when that changes none.
///
/// For after the servers' files changed, and nothing waits on it: a file that does not load, or
/// cannot be written, is left as it is. This says what is shown and no more, so it never stops a
/// server from being created, moved or deleted, as agent access does.
pub(crate) fn follow(personal: &Path, place: &dyn Fn(&FiguresTarget) -> Option<FiguresTarget>) {
    let _changing = changing();
    let file = personal.join(SERVER_FIGURES_FILE);
    let Ok(mut document) = editable(personal, &file) else {
        return;
    };
    let mut changed = false;
    each_entry(&mut document, &mut |entry| {
        let Some(target) = target_named(entry) else {
            return true;
        };
        let now = place(&target);
        changed |= now.as_ref() != Some(&target);
        if let Some(now) = &now {
            name(entry, &target, now);
        }
        now.is_some()
    });
    if changed {
        let _ = write(&file, &document);
    }
}

/// Makes an entry about `before` one about `now`, changing only what differs. Both are servers,
/// or both folders.
fn name(entry: &mut dyn TableLike, before: &FiguresTarget, now: &FiguresTarget) {
    let ((layer_before, _, path_before), (layer, field, path)) = (parts(before), parts(now));
    if path_before != path {
        put(entry, field, path);
    }
    if layer_before != layer {
        match layer {
            Some(root) => put(entry, "folder", &root.as_path().display().to_string()),
            None => {
                entry.remove("folder");
            }
        }
    }
}

/// Writes `text` as an entry's `field`, keeping the comment beside what was there.
fn put(entry: &mut dyn TableLike, field: &str, text: &str) {
    let mut value = Value::from(text);
    if let Some(there) = entry.get(field).and_then(Item::as_value) {
        *value.decor_mut() = there.decor().clone();
    }
    entry.insert(field, Item::Value(value));
}

/// A target as an entry writes it: its layer, its field and that field's text.
fn parts(target: &FiguresTarget) -> (Option<&FolderRoot>, &'static str, &str) {
    match target {
        FiguresTarget::Server(key) => (key.folder.as_ref(), "server", key.id.as_str()),
        FiguresTarget::Folder(folder) => (folder.layer.as_ref(), "tree_folder", &folder.path),
    }
}

/// Held by whoever changes the file, from reading it to its last write. In this process; the
/// app is the only one that writes it.
fn changing() -> MutexGuard<'static, ()> {
    static CHANGING: Mutex<()> = Mutex::new(());
    CHANGING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The person's file as a document to edit, with its `schema_version`: refused when it does not
/// load, so nothing the person wrote is lost.
fn editable(personal: &Path, file: &Path) -> Result<DocumentMut, FiguresWriteError> {
    if let FiguresState::Broken(problem) = load_server_figures(personal) {
        return Err(FiguresWriteError::Broken(problem));
    }
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(FiguresWriteError::Io {
                file: file.to_path_buf(),
                source,
            });
        }
    };
    let mut document: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| {
        FiguresWriteError::Broken(FileProblem::new(
            file,
            ProblemKind::Invalid,
            error.message().to_owned(),
        ))
    })?;
    if !document.contains_key("schema_version") {
        document["schema_version"] = toml_edit::value(i64::from(SCHEMA_VERSION));
    }
    Ok(document)
}

/// Runs `keep` over every entry, written as `[[show]]` or in one line, and leaves out those it
/// says no to.
fn each_entry(document: &mut DocumentMut, keep: &mut dyn FnMut(&mut dyn TableLike) -> bool) {
    let Some(show) = document.get_mut("show") else {
        return;
    };
    if let Some(tables) = show.as_array_of_tables_mut() {
        let kept: Vec<bool> = tables.iter_mut().map(|table| keep(table)).collect();
        let mut kept = kept.into_iter();
        tables.retain(|_| kept.next().unwrap_or(true));
    } else if let Some(tables) = show.as_array_mut() {
        let kept: Vec<bool> = tables
            .iter_mut()
            .map(|value| value.as_inline_table_mut().is_none_or(|table| keep(table)))
            .collect();
        let mut kept = kept.into_iter();
        tables.retain(|_| kept.next().unwrap_or(true));
    }
}

fn target_named(entry: &dyn TableLike) -> Option<FiguresTarget> {
    let text = |name: &str| entry.get(name).and_then(|item| item.as_str());
    target_of(text("folder"), text("server"), text("tree_folder")).ok()
}

fn add(document: &mut DocumentMut, target: &FiguresTarget, on: bool) {
    let (layer, field, text) = parts(target);
    let mut entry = toml_edit::Table::new();
    if let Some(root) = layer {
        entry["folder"] = toml_edit::value(root.as_path().display().to_string());
    }
    entry[field] = toml_edit::value(text);
    entry["on"] = toml_edit::value(on);
    match document.get_mut("show") {
        Some(Item::ArrayOfTables(entries)) => entries.push(entry),
        Some(Item::Value(Value::Array(entries))) => entries.push(entry.into_inline_table()),
        // An empty list has nothing the person wrote in it.
        Some(_) | None => {
            let mut entries = toml_edit::ArrayOfTables::new();
            entries.push(entry);
            document["show"] = Item::ArrayOfTables(entries);
        }
    }
}

fn write(file: &Path, document: &DocumentMut) -> Result<(), FiguresWriteError> {
    let io_error = |source| FiguresWriteError::Io {
        file: file.to_path_buf(),
        source,
    };
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    crate::atomic::replace(file, document.to_string().as_bytes()).map_err(io_error)
}
