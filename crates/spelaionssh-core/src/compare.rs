//! A folder of this computer compared with one on a server, subfolders included (FILE-11): what
//! is only on one side, what is different and what is the same. [`crate::sync`] makes a plan
//! from it.
//!
//! - **By size and modification time.** The contents are not read. Two times are the same
//!   within [`TOLERANCE_SECS`](crate::file_times::TOLERANCE_SECS), since a server keeps whole
//!   seconds. Where a side has no usable time the sizes alone decide, and the comparison counts
//!   those files ([`Comparison::by_size`]).
//! - **What cannot be compared for sure is set aside, whole** ([`SetAside`]): a link, a name
//!   that cannot be the other side's, a folder that could not be read. Nothing is planned for
//!   it, nor for anything in it: a folder that could not be read is never an empty one.
//! - **It is what was seen**: every file's size and time are kept, so that a synchronisation
//!   touches only what is still so.
//!
//! Dropping [`compare`]'s future cancels it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cap_std::fs::Dir;
use tokio::task::JoinSet;

use crate::file_times;
use crate::files::{Entry, EntryKind, Files, FilesError, Metadata, RemotePath, windows_path};
use crate::held::{
    self, HereFile, HereNow, child_name, descend, local_io, open_chosen, remote_name,
    windows_file_name_is_plain,
};

/// Folders listed at once on a server with SFTP, on the explorer's channel. Without SFTP each
/// listing is a command with a channel of its own, so they go one by one.
const LISTED_AT_ONCE: usize = 8;

/// One of the two sides compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// This computer.
    Here,
    /// The server.
    There,
}

/// A file of the server as it was seen: what tells whether it changed since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThereFile {
    pub size: u64,
    /// In whole seconds, all a server says; `None` when it says none.
    pub modified: Option<u32>,
}

/// What an entry is on the two sides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// A folder both sides have.
    Folders,
    FolderOnly(Side),
    OnlyHere(HereFile),
    OnlyThere(ThereFile),
    Different {
        here: HereFile,
        there: ThereFile,
    },
    Same {
        here: HereFile,
        there: ThereFile,
    },
    /// Not compared, with everything in it.
    SetAside(SetAside),
}

/// Why an entry is not compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetAside {
    /// A symbolic link (or a junction) on either side: never followed.
    Link,
    /// Neither a file nor a folder.
    Special,
    /// A file on one side and a folder on the other.
    FileAndFolder,
    /// The server's name cannot be a file's name on this computer.
    NameNotHere,
    /// This computer's name cannot be a file's name on the server.
    NameNotThere,
    /// Another name differs from it only in case, and one side takes both for the same.
    OnlyCaseDiffers,
    /// The server lists the name twice.
    ListedTwice,
    /// What an interrupted transfer of this app left.
    Unfinished,
    /// The folder could not be read whole on that side.
    NotRead { side: Side, message: String },
}

/// One file or folder of the comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its name, as a person reads it.
    pub name: String,
    /// How many folders it is inside, below the ones compared.
    pub depth: u32,
    /// The row of the folder it is in.
    pub parent: Option<u32>,
    pub found: Found,
    /// Where it is, or would be, below this computer's folder. Empty for what is set aside.
    pub(crate) local: PathBuf,
    /// Where it is, or would be, on the server. The folder's own for what is set aside.
    pub(crate) remote: RemotePath,
}

/// How many entries each group has: files, and the folders only one side has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Groups {
    pub only_here: u32,
    pub only_there: u32,
    pub different: u32,
    pub same: u32,
    pub set_aside: u32,
}

/// Two folders as they were seen, each row once: a folder, then what is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    /// This computer's folder.
    pub local: PathBuf,
    /// Which folder that was, whatever its path leads to later.
    pub(crate) local_id: (u64, u64),
    /// The server's folder, as the server resolves it.
    pub remote: RemotePath,
    pub rows: Vec<Row>,
    /// How many files both sides have were compared by size alone, a time being unusable.
    pub by_size: u32,
    /// Whether the server gave no usable time for any of its files, having some.
    pub server_without_times: bool,
}

impl Comparison {
    /// How many files, and folders set aside, each group has.
    pub fn groups(&self) -> Groups {
        let mut groups = Groups::default();
        for row in &self.rows {
            match row.found {
                Found::Folders => {}
                Found::FolderOnly(Side::Here) | Found::OnlyHere(_) => groups.only_here += 1,
                Found::FolderOnly(Side::There) | Found::OnlyThere(_) => groups.only_there += 1,
                Found::Different { .. } => groups.different += 1,
                Found::Same { .. } => groups.same += 1,
                Found::SetAside(_) => groups.set_aside += 1,
            }
        }
        groups
    }

    /// The path of row `index` below the folders compared, as a person reads it.
    pub fn path(&self, index: u32) -> String {
        let mut names = Vec::new();
        let mut at = Some(index);
        while let Some(row) = at.and_then(|at| self.rows.get(at as usize)) {
            names.push(row.name.as_str());
            at = row.parent;
        }
        names.reverse();
        names.join("/")
    }
}

/// What an entry is on one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind<F> {
    Folder,
    File(F),
    Link,
    Special,
}

/// A name of a folder, and what it is on each side that has it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pair {
    name: String,
    /// Its name on each side, once known to be one there.
    local: std::ffi::OsString,
    remote: Vec<u8>,
    here: Option<Kind<HereFile>>,
    there: Option<Kind<ThereFile>>,
    aside: Option<SetAside>,
}

/// How the two sides name files: what is asked of [`Files`], so that names are paired without a
/// server too.
trait Names {
    fn text(&self, name: &[u8]) -> String;
    fn decode(&self, name: &[u8]) -> Option<String>;
    fn encode(&self, name: &str) -> Option<Vec<u8>>;
    /// Whether the server is a Windows one.
    fn windows(&self) -> bool;
}

struct Server<'a> {
    files: &'a Files,
    windows: bool,
}

impl Names for Server<'_> {
    fn text(&self, name: &[u8]) -> String {
        self.files.name_text(name)
    }
    fn decode(&self, name: &[u8]) -> Option<String> {
        self.files.name_text_exact(name)
    }
    fn encode(&self, name: &str) -> Option<Vec<u8>> {
        self.files.name_bytes(name).ok()
    }
    fn windows(&self) -> bool {
        self.windows
    }
}

/// Whether a name is one this app gives to a transfer not finished yet.
fn unfinished(name: &str) -> bool {
    name.strip_prefix(".spelaion-upload-")
        .or_else(|| name.strip_prefix(".spelaion-"))
        .is_some_and(|random| random.len() == 32 && random.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The two listings of one folder, paired by name. Names that differ only in case are left to
/// [`clashes`].
fn pair(
    names: &impl Names,
    here: Vec<(std::ffi::OsString, Kind<HereFile>)>,
    there: Vec<Entry>,
) -> Vec<Pair> {
    let mut pairs: Vec<Pair> = Vec::new();
    let mut by_local: HashMap<std::ffi::OsString, usize> = HashMap::new();
    for (local, kind) in here {
        let name = local.to_string_lossy().into_owned();
        // A name the server would give back as another is not one there.
        let remote = remote_name(&local, |text| names.encode(text)).filter(|remote| {
            child_name(remote, || names.decode(remote)).is_ok_and(|back| back == local)
                && (!names.windows() || windows_file_name_is_plain(&name))
        });
        let aside = if unfinished(&name) {
            Some(SetAside::Unfinished)
        } else if remote.is_none() {
            Some(SetAside::NameNotThere)
        } else {
            None
        };
        by_local.insert(local.clone(), pairs.len());
        pairs.push(Pair {
            name,
            local,
            remote: remote.unwrap_or_default(),
            here: Some(kind),
            there: None,
            aside,
        });
    }
    for entry in there {
        let kind = there_kind(&entry.metadata);
        let name = names.text(&entry.name);
        let local = child_name(&entry.name, || names.decode(&entry.name)).ok();
        if let Some(index) = local.as_ref().and_then(|local| by_local.get(local)) {
            let pair = &mut pairs[*index];
            if pair.there.is_some() {
                pair.aside = Some(SetAside::ListedTwice);
            } else if pair.aside.is_none() && pair.remote != entry.name {
                // Two spellings on the server of one name here.
                pair.aside = Some(SetAside::NameNotHere);
            }
            pair.there = Some(kind);
            continue;
        }
        let aside = if unfinished(&name) {
            Some(SetAside::Unfinished)
        } else if local.is_none() {
            Some(SetAside::NameNotHere)
        } else {
            None
        };
        if let Some(local) = &local {
            by_local.insert(local.clone(), pairs.len());
        }
        pairs.push(Pair {
            name,
            local: local.unwrap_or_default(),
            remote: entry.name,
            here: None,
            there: Some(kind),
            aside,
        });
    }
    for pair in &mut pairs {
        if pair.aside.is_none() {
            pair.aside = kinds_apart(pair.here, pair.there);
        }
    }
    pairs
}

fn there_kind(metadata: &Metadata) -> Kind<ThereFile> {
    match (metadata.kind, metadata.size) {
        (EntryKind::Folder, _) => Kind::Folder,
        (EntryKind::Link, _) => Kind::Link,
        (EntryKind::File, Some(size)) => Kind::File(ThereFile {
            size,
            modified: metadata.modified,
        }),
        // A file whose size the server does not say cannot be compared.
        (EntryKind::File, None)
        | (
            EntryKind::Fifo
            | EntryKind::Socket
            | EntryKind::CharDevice
            | EntryKind::BlockDevice
            | EntryKind::Unknown,
            _,
        ) => Kind::Special,
    }
}

fn kinds_apart(here: Option<Kind<HereFile>>, there: Option<Kind<ThereFile>>) -> Option<SetAside> {
    match (here, there) {
        (Some(Kind::Link), _) | (_, Some(Kind::Link)) => Some(SetAside::Link),
        (Some(Kind::Special), _) | (_, Some(Kind::Special)) => Some(SetAside::Special),
        (Some(Kind::File(_)), Some(Kind::Folder)) | (Some(Kind::Folder), Some(Kind::File(_))) => {
            Some(SetAside::FileAndFolder)
        }
        (Some(Kind::Folder), Some(Kind::Folder))
        | (Some(Kind::File(_)), Some(Kind::File(_)))
        | (Some(Kind::Folder | Kind::File(_)), None)
        | (None, Some(Kind::Folder | Kind::File(_)))
        | (None, None) => None,
    }
}

/// The names of a folder that differ only in case, by group.
fn clashes(pairs: &[Pair]) -> Vec<Vec<usize>> {
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, pair) in pairs.iter().enumerate() {
        groups
            .entry(pair.name.to_lowercase())
            .or_default()
            .push(index);
    }
    groups.retain(|_, group| group.len() > 1);
    groups.into_values().collect()
}

fn compared(here: HereFile, there: ThereFile) -> (Found, bool) {
    let times = (
        file_times::of_local(here.modified),
        file_times::usable(there.modified),
    );
    let (same, by_size) = match times {
        (Some(one), Some(other)) => (
            here.size == there.size && file_times::same(one, other),
            false,
        ),
        (Some(_) | None, None) | (None, Some(_)) => (here.size == there.size, true),
    };
    let found = if same {
        Found::Same { here, there }
    } else {
        Found::Different { here, there }
    };
    (found, by_size)
}

/// A row while the folders are walked: `inside` are the ones it holds.
struct Node {
    name: String,
    found: Found,
    local: PathBuf,
    remote: RemotePath,
    inside: Vec<usize>,
}

/// A folder to list, on the sides that have it.
struct Folder {
    /// `None` for the two folders compared.
    node: Option<usize>,
    local: PathBuf,
    remote: RemotePath,
    here: bool,
    there: bool,
}

type HereEntries = Vec<(std::ffi::OsString, Kind<HereFile>)>;
/// Why a folder could not be read whole, and on which side.
type NotRead = (Side, Box<FilesError>);

/// Compares the folder `local` of this computer with `remote` on `files`' server. `read` counts
/// the entries seen so far. An error is one of the whole comparison: a folder compared that
/// cannot be read, or a connection that ended.
pub async fn compare(
    files: Arc<Files>,
    local: PathBuf,
    remote: RemotePath,
    read: Arc<AtomicU64>,
) -> Result<Comparison, FilesError> {
    let remote = files.real_path(&remote).await?;
    let (root, local_id) = local_io(local.clone(), |path| {
        let root = open_chosen(&path)?;
        let id = held::identity(&root)?;
        Ok((Arc::new(root), id))
    })
    .await?;
    let windows = windows_path(&remote);
    let at_once = if files.without_sftp_subsystem() {
        1
    } else {
        LISTED_AT_ONCE
    };
    let mut nodes: Vec<Node> = Vec::new();
    let mut top: Vec<usize> = Vec::new();
    let mut pending = vec![Folder {
        node: None,
        local: PathBuf::new(),
        remote: remote.clone(),
        here: true,
        there: true,
    }];
    // Dropped with this future, and its listings with it.
    let mut listing = JoinSet::new();
    let (mut by_size, mut times, mut timeless) = (0, 0u32, 0u32);
    loop {
        while listing.len() < at_once
            && let Some(folder) = pending.pop()
        {
            let (files, root, shown, read) =
                (files.clone(), root.clone(), local.clone(), read.clone());
            listing.spawn(async move {
                let result = read_folder(&files, root, &shown, &folder, windows, &read).await;
                (folder, result)
            });
        }
        let Some(done) = listing.join_next().await else {
            break;
        };
        let (folder, result) = done.map_err(|error| FilesError::Failed {
            path: remote.display(),
            message: error.to_string(),
        })?;
        let pairs = match (result, folder.node) {
            (Ok(pairs), _) => pairs,
            (Err((side, error)), Some(node)) if !error.ends_the_work() => {
                nodes[node].found = Found::SetAside(SetAside::NotRead {
                    side,
                    message: error.to_string(),
                });
                continue;
            }
            (Err((_, error)), _) => return Err(*error),
        };
        for pair in pairs {
            let index = nodes.len();
            match folder.node {
                Some(node) => nodes[node].inside.push(index),
                None => top.push(index),
            }
            if let Some(Kind::File(there)) = pair.there {
                match file_times::usable(there.modified) {
                    Some(_) => times += 1,
                    None => timeless += 1,
                }
            }
            let found = match (pair.aside, pair.here, pair.there) {
                (Some(aside), _, _) => Found::SetAside(aside),
                (None, Some(Kind::File(here)), Some(Kind::File(there))) => {
                    let (found, size_only) = compared(here, there);
                    by_size += u32::from(size_only);
                    found
                }
                (None, Some(Kind::File(here)), None) => Found::OnlyHere(here),
                (None, None, Some(Kind::File(there))) => Found::OnlyThere(there),
                (None, Some(Kind::Folder), Some(Kind::Folder)) => Found::Folders,
                (None, Some(Kind::Folder), None) => Found::FolderOnly(Side::Here),
                (None, None, Some(Kind::Folder)) => Found::FolderOnly(Side::There),
                // `kinds_apart` set every other one aside.
                (None, _, _) => Found::SetAside(SetAside::Special),
            };
            let (local, remote) = if matches!(found, Found::SetAside(_)) {
                (PathBuf::new(), remote.clone())
            } else {
                (
                    folder.local.join(&pair.local),
                    folder.remote.join(&pair.remote),
                )
            };
            if matches!(found, Found::Folders | Found::FolderOnly(_)) {
                pending.push(Folder {
                    node: Some(index),
                    local: local.clone(),
                    remote: remote.clone(),
                    here: pair.here.is_some(),
                    there: pair.there.is_some(),
                });
            }
            nodes.push(Node {
                name: pair.name,
                found,
                local,
                remote,
                inside: Vec::new(),
            });
        }
    }
    let rows = tokio::task::spawn_blocking(move || in_order(nodes, top))
        .await
        .map_err(|error| FilesError::Failed {
            path: remote.display(),
            message: error.to_string(),
        })?;
    Ok(Comparison {
        local,
        local_id,
        remote,
        rows,
        by_size,
        server_without_times: times == 0 && timeless > 0,
    })
}

/// Every row, each folder followed by what is in it, by name.
fn in_order(mut nodes: Vec<Node>, top: Vec<usize>) -> Vec<Row> {
    let sorted = |nodes: &[Node], mut inside: Vec<usize>| {
        inside.sort_by_cached_key(|index| {
            let name = &nodes[*index].name;
            (name.to_lowercase(), name.clone())
        });
        inside
    };
    let mut rows: Vec<Row> = Vec::with_capacity(nodes.len());
    // Each still to come, with its depth and its folder's row: the next one last.
    let mut next: Vec<(usize, u32, Option<u32>)> = sorted(&nodes, top)
        .into_iter()
        .rev()
        .map(|index| (index, 0, None))
        .collect();
    while let Some((index, depth, parent)) = next.pop() {
        let inside = std::mem::take(&mut nodes[index].inside);
        let inside = sorted(&nodes, inside);
        let node = &mut nodes[index];
        let row = rows.len() as u32;
        rows.push(Row {
            name: std::mem::take(&mut node.name),
            depth,
            parent,
            found: node.found.clone(),
            local: std::mem::take(&mut node.local),
            remote: node.remote.clone(),
        });
        next.extend(
            inside
                .into_iter()
                .rev()
                .map(|index| (index, depth + 1, Some(row))),
        );
    }
    rows
}

/// Reads `folder` whole on the sides that have it, and pairs what it holds.
async fn read_folder(
    files: &Files,
    root: Arc<Dir>,
    shown: &Path,
    folder: &Folder,
    windows: bool,
    read: &AtomicU64,
) -> Result<Vec<Pair>, NotRead> {
    let path = shown.join(&folder.local);
    let here = async {
        if !folder.here {
            return Ok(Vec::new());
        }
        let (root, relative) = (root.clone(), folder.local.clone());
        local_io(path.clone(), move |_| {
            list_here(&descend(&root, &relative, false)?)
        })
        .await
        .map_err(|error| (Side::Here, Box::new(error)))
    };
    let there = async {
        if !folder.there {
            return Ok(Vec::new());
        }
        files
            .list_whole(&folder.remote)
            .await
            .map_err(|error| (Side::There, Box::new(error)))
    };
    let (here, there) = tokio::try_join!(here, there)?;
    read.fetch_add((here.len() + there.len()) as u64, Ordering::Relaxed);
    let mut pairs = pair(&Server { files, windows }, here, there);
    for group in clashes(&pairs) {
        if takes_for_one(files, &root, shown, folder, windows, &pairs, &group).await? {
            for index in group {
                pairs[index].aside = Some(SetAside::OnlyCaseDiffers);
            }
        }
    }
    Ok(pairs)
}

/// Every entry of `directory`, links as links; an error when any cannot be read. One removed
/// meanwhile is not there.
fn list_here(directory: &Dir) -> std::io::Result<HereEntries> {
    let mut entries = Vec::new();
    for entry in directory.entries()? {
        let name = entry?.file_name();
        // Asked of the file itself: a folder's entry can say an old size and time on Windows.
        let kind = match held::now(directory, &name)? {
            HereNow::Absent => continue,
            HereNow::File(file) => Kind::File(file),
            HereNow::Folder => Kind::Folder,
            HereNow::Link => Kind::Link,
            HereNow::Special => Kind::Special,
        };
        entries.push((name, kind));
    }
    Ok(entries)
}

/// Whether either side takes the names of `group`, which differ only in case, for one: its
/// system usually does, or it finds a name there that it did not list.
async fn takes_for_one(
    files: &Files,
    root: &Arc<Dir>,
    shown: &Path,
    folder: &Folder,
    windows: bool,
    pairs: &[Pair],
    group: &[usize],
) -> Result<bool, NotRead> {
    if windows || cfg!(any(windows, target_os = "macos")) {
        return Ok(true);
    }
    for index in group {
        let pair = &pairs[*index];
        if folder.here && pair.here.is_none() && !pair.local.is_empty() {
            let (root, relative) = (root.clone(), folder.local.clone());
            let name = pair.local.clone();
            let found = local_io(shown.join(&folder.local), move |_| {
                held::now(&descend(&root, &relative, false)?, &name)
            })
            .await
            .map_err(|error| (Side::Here, Box::new(error)))?;
            if found != HereNow::Absent {
                return Ok(true);
            }
        }
        if folder.there && pair.there.is_none() && !pair.remote.is_empty() {
            match files.lstat(&folder.remote.join(&pair.remote)).await {
                Ok(_) => return Ok(true),
                Err(FilesError::NoSuchFile { .. }) => {}
                Err(error) => return Err((Side::There, Box::new(error))),
            }
        }
    }
    Ok(false)
}
