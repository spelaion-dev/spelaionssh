//! Editing a server's file in the person's own editor (FILE-5, SSH-56): it is downloaded to a
//! private folder of this computer, watched, and uploaded on each save, with every upload
//! announced. A save is never uploaded over a copy the server changed meanwhile: the edit stops
//! in [`EditState::Conflict`] and the window asks what to do. The local copy is deleted when the
//! edit is closed, or when what opened it goes (its explorer, its connection).
//!
//! - **Private folder.** Each edit has a folder of its own under the app's, made owner-only on
//!   Unix; the file keeps its name there, so an editor shows it.
//! - **Watching** is by polling the local file's size and time of change twice a second: no
//!   dependency and the same on every system. A save is uploaded once it has stopped changing
//!   for one look. What the app itself writes there is never a save: nothing is looked at while
//!   the server's copy is taken, which is written over the local one once it has all come, and
//!   what was written is recorded before the edit is watched again.
//! - **The server's copy** is known by its size and time of change (whole seconds, as SFTP 3 has
//!   them), read before it is downloaded, so a change made meanwhile is still a change, and after
//!   each upload. Before an upload they are read again;
//!   any difference is a conflict. Its permission bits are put back after each upload, which
//!   replaces the file (`Files::upload` renames a complete copy over it).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use tokio::sync::mpsc;

use crate::files::{EntryKind, Files, FilesError, RemotePath};
use spelaionssh_config::ConnectionKey;

/// How often the local copy is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// An edit, as the core names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EditId(pub u64);

/// An edit's lifecycle: one enum, its transitions in [`Edits`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditState {
    /// The server's copy is being downloaded.
    Downloading,
    /// The local copy is watched; `uploads` saves have been uploaded so far.
    Watching { uploads: u32 },
    /// A save is being uploaded.
    Uploading { uploads: u32 },
    /// The server's copy changed since it was downloaded or last uploaded: the save was not
    /// uploaded. [`Edits::resolve`] decides.
    Conflict { uploads: u32 },
    /// Downloading or an upload failed: why. An upload that failed is tried again on the next
    /// save.
    Failed { uploads: u32, message: String },
    /// Closed: the local copy is gone.
    Closed,
}

/// What the window chose for a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// Upload the local copy over the server's.
    Overwrite,
    /// Download the server's copy over the local one (the local changes are lost).
    TakeServers,
}

/// An edit, as a window lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditSummary {
    pub id: EditId,
    pub connection: ConnectionKey,
    pub remote: RemotePath,
    pub local: PathBuf,
    pub state: EditState,
}

/// An edit's state changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditEvent {
    pub id: EditId,
    pub state: EditState,
}

/// The server's copy as last known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    size: Option<u64>,
    modified: Option<u32>,
    permissions: Option<u32>,
}

/// The local copy as last looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Local {
    size: u64,
    modified: Option<SystemTime>,
}

struct Entry {
    owner: u64,
    connection: ConnectionKey,
    files: Arc<Files>,
    remote: RemotePath,
    local: PathBuf,
    directory: Arc<tempfile::TempDir>,
    state: EditState,
    seen: Option<Seen>,
    /// The local copy as last downloaded or uploaded: a change from it is a save.
    local_seen: Option<Local>,
    /// Asks the watching task to stop.
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
struct Inner {
    next: u64,
    entries: HashMap<EditId, Entry>,
    listeners: Vec<mpsc::UnboundedSender<EditEvent>>,
}

/// The core's edits, for every window. Cloning it shares them.
#[derive(Clone)]
pub struct Edits {
    inner: Arc<Mutex<Inner>>,
    /// The app's folder for local copies: one folder per edit inside it.
    root: PathBuf,
}

impl Default for Edits {
    fn default() -> Self {
        Self::new(std::env::temp_dir())
    }
}

fn local_error(path: &Path, error: &std::io::Error) -> FilesError {
    FilesError::Local {
        path: path.display().to_string(),
        message: error.to_string(),
    }
}

/// Reserves a fresh directory, even when several application processes share a temp root.
fn private_folder(root: &Path) -> Result<tempfile::TempDir, FilesError> {
    std::fs::create_dir_all(root).map_err(|error| local_error(root, &error))?;
    let mut builder = tempfile::Builder::new();
    builder.prefix("spelaionssh-edit-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder
        .tempdir_in(root)
        .map_err(|error| local_error(root, &error))
}

/// The last part of `remote`, if it can be a file's name on this computer.
fn file_name(remote: &RemotePath) -> Option<String> {
    let bytes = remote.as_bytes();
    let end = bytes.iter().rposition(|byte| *byte != b'/')?;
    let trimmed = &bytes[..=end];
    let start = trimmed
        .iter()
        .rposition(|byte| *byte == b'/')
        .map_or(0, |at| at + 1);
    let name = std::str::from_utf8(&trimmed[start..]).ok()?;
    let forbidden = |c: char| {
        c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
    };
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.chars().any(forbidden)
        || name.ends_with(['.', ' '])
    {
        return None;
    }
    Some(name.to_owned())
}

fn look(path: &Path) -> Option<Local> {
    let meta = std::fs::metadata(path).ok()?;
    Some(Local {
        size: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// Writes the file `from` over `local`, in place: an editor that has it open keeps it.
async fn write_over(from: tempfile::TempPath, local: PathBuf) -> Result<(), FilesError> {
    let path = local.clone();
    let written = tokio::task::spawn_blocking(move || {
        let mut input = std::fs::File::open(&from)?;
        std::io::copy(&mut input, &mut std::fs::File::create(&path)?)
    })
    .await
    .unwrap_or_else(|error| Err(std::io::Error::other(error)));
    written
        .map(drop)
        .map_err(|error| local_error(&local, &error))
}

impl Edits {
    /// Edits whose local copies go in folders under `root`.
    pub fn new(root: PathBuf) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner::default())),
            root,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Every change of every edit, from now on.
    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<EditEvent> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.lock().listeners.push(sender);
        receiver
    }

    /// Every open edit, oldest first.
    pub fn list(&self) -> Vec<EditSummary> {
        let inner = self.lock();
        let mut list: Vec<EditSummary> = inner
            .entries
            .iter()
            .map(|(id, entry)| EditSummary {
                id: *id,
                connection: entry.connection.clone(),
                remote: entry.remote.clone(),
                local: entry.local.clone(),
                state: entry.state.clone(),
            })
            .collect();
        list.sort_by_key(|summary| summary.id);
        list
    }

    pub fn state(&self, id: EditId) -> Option<EditState> {
        self.lock()
            .entries
            .get(&id)
            .map(|entry| entry.state.clone())
    }

    fn set(&self, id: EditId, state: EditState) {
        let mut inner = self.lock();
        let Some(entry) = inner.entries.get_mut(&id) else {
            return;
        };
        entry.state = state.clone();
        inner.listeners.retain(|listener| {
            listener
                .send(EditEvent {
                    id,
                    state: state.clone(),
                })
                .is_ok()
        });
    }

    /// Opens `remote`, a regular file of `files`' server, for editing: downloads it to a private
    /// folder and watches it. `owner` is what opened it (an explorer): [`Edits::close_owner`]
    /// closes its edits. Returns the edit and the local copy's path, once downloaded.
    pub async fn open(
        &self,
        owner: u64,
        connection: ConnectionKey,
        files: Arc<Files>,
        remote: RemotePath,
    ) -> Result<(EditId, PathBuf), FilesError> {
        let name = file_name(&remote).ok_or_else(|| FilesError::Failed {
            path: remote.display(),
            message: "its name cannot be a file's name on this computer".into(),
        })?;
        let meta = files.stat(&remote).await?;
        if meta.kind != EntryKind::File {
            return Err(FilesError::Failed {
                path: remote.display(),
                message: "only a regular file can be edited".into(),
            });
        }
        let directory = Arc::new(private_folder(&self.root)?);
        let local = directory.path().join(&name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(&local)
            .map_err(|error| local_error(&local, &error))?;
        let (id, stop) = {
            let mut inner = self.lock();
            inner.next += 1;
            let id = EditId(inner.next);
            let stop = Arc::new(AtomicBool::new(false));
            inner.entries.insert(
                id,
                Entry {
                    owner,
                    connection,
                    files: files.clone(),
                    remote: remote.clone(),
                    local: local.clone(),
                    directory: directory.clone(),
                    state: EditState::Downloading,
                    seen: None,
                    local_seen: None,
                    stop: stop.clone(),
                },
            );
            (id, stop)
        };
        self.set(id, EditState::Downloading);
        match files.download(&remote, &local).await {
            Ok(_) if stop.load(Ordering::SeqCst) => Err(FilesError::Failed {
                path: remote.display(),
                message: "the edit was closed during download".into(),
            }),
            Ok(_) => {
                self.downloaded(id, &meta, &local);
                self.set(id, EditState::Watching { uploads: 0 });
                let edits = self.clone();
                let watched = local.clone();
                tokio::spawn(async move { edits.watch(id, watched, stop).await });
                Ok((id, local))
            }
            Err(error) => {
                self.close(id);
                Err(error)
            }
        }
    }

    /// The server's copy as it was just before it was downloaded, and the local one as it is now.
    fn downloaded(&self, id: EditId, meta: &crate::files::Metadata, local: &Path) {
        if let Some(entry) = self.lock().entries.get_mut(&id) {
            entry.seen = Some(Seen {
                size: meta.size,
                modified: meta.modified,
                permissions: meta.permissions,
            });
            entry.local_seen = look(local);
        }
    }

    /// Looks at the local copy until the edit is closed, and uploads each save once it stopped
    /// changing.
    async fn watch(&self, id: EditId, local: PathBuf, stop: Arc<AtomicBool>) {
        let mut pending: Option<Local> = None;
        while !stop.load(Ordering::SeqCst) {
            tokio::time::sleep(LOOK_EVERY).await;
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let complete = {
                let mut inner = self.lock();
                let Some(entry) = inner.entries.get_mut(&id) else {
                    break;
                };
                let now = match entry.state {
                    // The app is writing the local copy, or the window's answer is uploading it.
                    EditState::Downloading | EditState::Uploading { .. } | EditState::Closed => {
                        None
                    }
                    EditState::Watching { .. }
                    | EditState::Conflict { .. }
                    | EditState::Failed { .. } => look(&local),
                };
                let changed = now.filter(|now| Some(*now) != entry.local_seen);
                // It stopped changing: the save is complete.
                let complete = changed.is_some() && changed == pending;
                if complete {
                    entry.local_seen = changed;
                }
                pending = changed.filter(|_| !complete);
                complete
            };
            if complete {
                self.upload(id, false).await;
            }
        }
    }

    fn uploads(&self, id: EditId) -> u32 {
        match self.state(id) {
            Some(
                EditState::Watching { uploads }
                | EditState::Uploading { uploads }
                | EditState::Conflict { uploads }
                | EditState::Failed { uploads, .. },
            ) => uploads,
            Some(EditState::Downloading | EditState::Closed) | None => 0,
        }
    }

    /// Uploads the local copy, unless the server's changed since it was last seen (and
    /// `overwrite` is not set).
    async fn upload(&self, id: EditId, overwrite: bool) {
        let Some((files, remote, local, seen, _directory, state)) =
            self.lock().entries.get(&id).map(|entry| {
                (
                    entry.files.clone(),
                    entry.remote.clone(),
                    entry.local.clone(),
                    entry.seen,
                    entry.directory.clone(),
                    entry.state.clone(),
                )
            })
        else {
            return;
        };
        let uploads = match state {
            EditState::Watching { uploads } | EditState::Failed { uploads, .. } => uploads,
            EditState::Conflict { uploads } if overwrite => uploads,
            // Waiting for the window's answer, or carrying it out: later saves wait with it.
            EditState::Conflict { .. }
            | EditState::Downloading
            | EditState::Uploading { .. }
            | EditState::Closed => return,
        };
        if !overwrite {
            let now = files.stat(&remote).await.ok().map(|meta| Seen {
                size: meta.size,
                modified: meta.modified,
                permissions: seen.and_then(|seen| seen.permissions),
            });
            if now != seen {
                self.set(id, EditState::Conflict { uploads });
                return;
            }
        }
        self.set(id, EditState::Uploading { uploads });
        let uploaded = async {
            files.upload(&local, &remote).await?;
            if let Some(mode) = seen.and_then(|seen| seen.permissions) {
                files.set_permissions(&remote, mode).await?;
            }
            files.stat(&remote).await
        }
        .await;
        match uploaded {
            Ok(meta) => {
                if let Some(entry) = self.lock().entries.get_mut(&id) {
                    entry.seen = Some(Seen {
                        size: meta.size,
                        modified: meta.modified,
                        permissions: meta.permissions,
                    });
                }
                self.set(
                    id,
                    EditState::Watching {
                        uploads: uploads + 1,
                    },
                );
            }
            Err(error) => self.set(
                id,
                EditState::Failed {
                    uploads,
                    message: error.to_string(),
                },
            ),
        }
    }

    /// The window's answer to a conflict: upload over the server's copy, or take the server's.
    pub async fn resolve(&self, id: EditId, resolution: Resolution) {
        if !matches!(self.state(id), Some(EditState::Conflict { .. })) {
            return;
        }
        match resolution {
            Resolution::Overwrite => self.upload(id, true).await,
            Resolution::TakeServers => {
                let Some((files, remote, local, directory)) =
                    self.lock().entries.get(&id).map(|entry| {
                        (
                            entry.files.clone(),
                            entry.remote.clone(),
                            entry.local.clone(),
                            entry.directory.clone(),
                        )
                    })
                else {
                    return;
                };
                let uploads = self.uploads(id);
                self.set(id, EditState::Downloading);
                let taken = async {
                    let meta = files.stat(&remote).await?;
                    // Beside the local copy, which stays as it is unless the whole file comes.
                    let arrived = tempfile::NamedTempFile::new_in(directory.path())
                        .map_err(|error| local_error(directory.path(), &error))?
                        .into_temp_path();
                    files.download(&remote, &arrived).await?;
                    let written = write_over(arrived, local.clone()).await;
                    if written.is_err()
                        && let Some(entry) = self.lock().entries.get_mut(&id)
                    {
                        // What was written of it is not a save.
                        entry.local_seen = look(&local);
                    }
                    written.map(|()| meta)
                }
                .await;
                match taken {
                    Ok(meta) => {
                        self.downloaded(id, &meta, &local);
                        self.set(id, EditState::Watching { uploads });
                    }
                    Err(error) => self.set(
                        id,
                        EditState::Failed {
                            uploads,
                            message: error.to_string(),
                        },
                    ),
                }
            }
        }
    }

    /// Closes an edit: it stops being watched, and its local copy and folder are deleted.
    pub fn close(&self, id: EditId) {
        let removed = {
            let mut inner = self.lock();
            let removed = inner.entries.remove(&id);
            inner.listeners.retain(|listener| {
                listener
                    .send(EditEvent {
                        id,
                        state: EditState::Closed,
                    })
                    .is_ok()
            });
            removed
        };
        if let Some(entry) = removed {
            entry.stop.store(true, Ordering::SeqCst);
        }
    }

    /// Closes every edit `owner` opened: what opened them is gone.
    pub fn close_owner(&self, owner: u64) {
        let ids: Vec<EditId> = self
            .lock()
            .entries
            .iter()
            .filter(|(_, entry)| entry.owner == owner)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.close(id);
        }
    }

    /// Closes every edit and removes its private directory.
    pub fn close_all(&self) {
        let ids: Vec<EditId> = self.lock().entries.keys().copied().collect();
        for id in ids {
            self.close(id);
        }
    }
}

/// The text editors looked for on Linux, in order, when no program is set.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
const LINUX_EDITORS: [&str; 5] = [
    "/usr/bin/gnome-text-editor",
    "/usr/bin/kate",
    "/usr/bin/gedit",
    "/usr/bin/mousepad",
    "/usr/bin/xed",
];

/// Chooses a text editor independently of the remote filename and its associations.
fn system_editor() -> Result<PathBuf, EditorError> {
    #[cfg(windows)]
    {
        let windows = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        Ok(windows.join("System32").join("notepad.exe"))
    }
    #[cfg(target_os = "macos")]
    {
        Ok(PathBuf::from(
            "/System/Applications/TextEdit.app/Contents/MacOS/TextEdit",
        ))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        first_editor(&LINUX_EDITORS)
    }
}

/// The first of `candidates` this machine has; none, and the person is told to choose one.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn first_editor(candidates: &[&str]) -> Result<PathBuf, EditorError> {
    candidates
        .iter()
        .map(PathBuf::from)
        .find(|program| program.is_file())
        .ok_or_else(|| EditorError::NoTextEditor {
            looked_for: candidates
                .iter()
                .map(|path| {
                    Path::new(path).file_name().map_or_else(
                        || (*path).to_owned(),
                        |name| name.to_string_lossy().into_owned(),
                    )
                })
                .collect(),
        })
}

/// Opens every local copy with a named editor, including executable and launcher files.
pub fn open_in_editor(program: Option<&str>, file: &Path) -> Result<(), EditorError> {
    open_in_editor_with(program, file, launch_editor)
}

fn open_in_editor_with(
    program: Option<&str>,
    file: &Path,
    launch: impl FnOnce(&Path, &Path) -> Result<(), EditorError>,
) -> Result<(), EditorError> {
    let editor = match program {
        Some(program) => crate::tools::find_program(program).map_err(EditorError::Missing)?,
        None => system_editor()?,
    };
    launch(&editor, file)
}

/// Opens `file`, an edit's local copy, in `program`: the editor the person's own settings name
/// (`[files] editor`, SSH-170), never a team folder. The program is found as
/// [`crate::tools::find_program`] finds one (a path, or a name on the `PATH`; on Windows only
/// with an extension of `PATHEXT`) and runs with the file's path as its one argument, never
/// through a shell. It runs on its own: the edit watches the file, not the program.
pub fn open_in_program(program: &str, file: &Path) -> Result<(), EditorError> {
    open_in_editor(Some(program), file)
}

fn launch_editor(found: &Path, file: &Path) -> Result<(), EditorError> {
    let mut child = std::process::Command::new(found)
        .arg(file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| EditorError::DidNotStart {
            program: found.display().to_string(),
            detail: error.to_string(),
        })?;
    // Waited for on a thread of its own, so an editor that ends is not left behind as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Why the person's editor did not open an edit's copy.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditorError {
    /// The editor is not on this machine.
    #[error("the editor cannot be started: {0}")]
    Missing(crate::tools::ProgramMissing),
    /// The system did not start it: its full path, and the system's words.
    #[error("the editor {program} did not start: {detail}")]
    DidNotStart { program: String, detail: String },
    /// No program is set and this machine has none of the text editors looked for (Linux):
    /// their names.
    #[error(
        "this machine has no text editor of those looked for ({}): choose a program in Settings → Files → Editor",
        looked_for.join(", ")
    )]
    NoTextEditor { looked_for: Vec<String> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_directories_are_exclusive_and_clean_up_only_their_own_files() {
        let parent = tempfile::tempdir().unwrap();
        let other = parent.path().join("1");
        std::fs::create_dir(&other).unwrap();
        let first = private_folder(parent.path()).unwrap();
        let second = private_folder(parent.path()).unwrap();
        let path = first.path().to_owned();
        assert_ne!(path, second.path());
        assert_ne!(path, other);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        drop(first);
        assert!(!path.exists());
        Edits::new(parent.path().to_owned()).close_all();
        assert!(other.is_dir());
        assert!(second.path().is_dir());
    }

    #[test]
    fn with_no_text_editor_the_person_is_told_to_choose_a_program() {
        let missing = ["/no/such/dir/gnome-text-editor", "/no/such/dir/kate"];
        let error = first_editor(&missing).unwrap_err();
        assert_eq!(
            error,
            EditorError::NoTextEditor {
                looked_for: vec!["gnome-text-editor".into(), "kate".into()]
            }
        );
        assert!(
            error.to_string().contains("Settings → Files → Editor"),
            "{error}"
        );
        // The first one this machine has wins.
        let directory = tempfile::tempdir().unwrap();
        let present = directory.path().join("xed");
        std::fs::write(&present, "").unwrap();
        let present = present.to_str().unwrap();
        assert_eq!(
            first_editor(&["/no/such/dir/kate", present]).unwrap(),
            PathBuf::from(present)
        );
    }

    #[test]
    fn default_editor_is_a_known_text_editor() {
        let directory = tempfile::tempdir().unwrap();
        // A Linux machine with none of them (a CI runner) says so; see the test above.
        if cfg!(not(any(windows, target_os = "macos")))
            && !LINUX_EDITORS.iter().any(|path| Path::new(path).is_file())
        {
            return;
        }
        for name in ["notes.txt", "setup.exe", "launch.desktop", "script.command"] {
            let downloaded = directory.path().join(name);
            open_in_editor_with(None, &downloaded, |editor, argument| {
                assert!(editor.is_absolute());
                assert!(matches!(
                    editor.file_name().unwrap().to_str().unwrap(),
                    "notepad.exe"
                        | "TextEdit"
                        | "gnome-text-editor"
                        | "kate"
                        | "gedit"
                        | "mousepad"
                        | "xed"
                ));
                assert_eq!(argument, downloaded);
                Ok(())
            })
            .unwrap();
        }
    }

    /// A stand-in editor that writes the arguments it was given, one per line, to `marker`.
    fn stand_in_editor(dir: &Path, marker: &Path) -> PathBuf {
        if cfg!(windows) {
            let script = dir.join("editor.cmd");
            std::fs::write(
                &script,
                format!(
                    "@echo off\r\n>\"{}\" echo %~1\r\n>>\"{}\" echo [%2]\r\n",
                    marker.display(),
                    marker.display()
                ),
            )
            .unwrap();
            script
        } else {
            let script = dir.join("editor");
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\nprintf '%s\\n' \"$1\" \"[$2]\" > '{}'\n",
                    marker.display()
                ),
            )
            .unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            script
        }
    }

    /// Starts the stand-in editor, again while Linux says its script is busy (`ETXTBSY`, os
    /// error 26): another test's thread can fork while this one still holds the script open
    /// for writing, and the child keeps that descriptor until it runs its own program. The
    /// race is the test's, which writes a program and starts it at once; the person's editor
    /// is not written a moment before it starts.
    fn open_stand_in(editor: &Path, file: &Path) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            match open_in_program(&editor.display().to_string(), file) {
                Ok(()) => return,
                Err(EditorError::DidNotStart { detail, .. })
                    if detail.contains("(os error 26)") && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(other) => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn the_chosen_editor_gets_the_files_path_as_its_one_argument() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("marker.txt");
        let editor = stand_in_editor(dir.path(), &marker);
        let file = dir.path().join("my nginx.conf");
        std::fs::write(&file, "server {}\n").unwrap();

        open_stand_in(&editor, &file);
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let said = loop {
            match std::fs::read_to_string(&marker) {
                Ok(text) if text.lines().count() >= 2 => break text,
                _ if std::time::Instant::now() > deadline => panic!("the editor never ran"),
                _ => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let lines: Vec<&str> = said.lines().map(str::trim_end).collect();
        assert_eq!(lines[0], file.display().to_string());
        assert_eq!(lines[1], "[]", "a second argument: {said}");
    }

    #[test]
    fn an_editor_that_is_not_there_is_refused_naming_it_and_no_shell_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "").unwrap();
        let why = open_in_program("spelaion-no-such-editor", &file).unwrap_err();
        assert!(why.to_string().contains("spelaion-no-such-editor"), "{why}");
        // A shell line is a name that no file has: nothing runs.
        let marker = dir.path().join("ran");
        let line = format!("echo x > {}", marker.display());
        assert!(open_in_program(&line, &file).is_err());
        std::thread::sleep(Duration::from_millis(300));
        assert!(!marker.exists());
    }

    #[test]
    fn a_local_copy_takes_the_remote_name_only_when_it_is_a_plain_name_here() {
        let name = |path: &[u8]| file_name(&RemotePath::new(path.to_vec()));
        assert_eq!(
            name(b"/etc/nginx/nginx.conf").as_deref(),
            Some("nginx.conf")
        );
        for hostile in [
            &b"/"[..],
            b"/etc/..",
            b"/tmp/a\\..\\b",
            b"/tmp/C:x",
            b"/tmp/na\xffme",
            b"/tmp/x.",
        ] {
            assert_eq!(
                name(hostile),
                None,
                "{:?}",
                String::from_utf8_lossy(hostile)
            );
        }
    }
}
