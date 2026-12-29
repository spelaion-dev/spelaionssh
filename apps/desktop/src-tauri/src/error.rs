//! What a command answers when it fails, generated to TypeScript like everything else that
//! crosses to the page. What the page must tell apart is a variant, never a message to search
//! in (`docs/contracts.md`, "Errors"); its text comes from the page's translations. A reason
//! with values (a refusal, a file that does not load) is typed for the page to word in its
//! language (SSH-153); so is why something was not saved, deleted, opened, tested, trusted,
//! exported or loaded, a [`ReasonItem`](crate::reasons::ReasonItem) (SSH-206). A `detail` left
//! here is what another program said (the updater, the X server) or not typed yet.

use serde::Serialize;

/// What every command returns.
pub type CmdResult<T> = Result<T, CommandError>;

/// Why a command failed. `kind` tells the variants apart on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type, thiserror::Error)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CommandError {
    /// The command panicked: a bug. The page shows it as an internal error, and the app goes on
    /// answering every command, this one included.
    #[error("internal error in the command {command}")]
    Internal {
        /// The command's name, as the page invoked it (`list_connections`).
        command: String,
    },
    /// There is no personal folder: neither `SPELAION_USER_DIR` nor the system says where it
    /// is (no `APPDATA` on Windows, no home folder elsewhere).
    #[error("the personal folder could not be found")]
    NoPersonalFolder,
    /// The connection is not there any more (deleted or renamed outside the app).
    #[error("the connection is not there any more")]
    NotFound,
    /// The connection is a team folder's: the app does not change those files.
    #[error("a team folder's connection is not changed from here")]
    NotPersonal,
    /// Something could not be read: why, typed, with its values.
    #[error("it could not be read: {reason:?}")]
    Unreadable { reason: crate::reasons::ReasonItem },
    /// The connection's or profile's file does not load: where, and why, typed.
    #[error("its file does not load: {}", problem.file)]
    DoesNotLoad {
        problem: crate::problems::FileProblemItem,
    },
    /// The configuration refused to save, move or delete the connection: why, typed, with its
    /// values. Nothing was written.
    #[error("refused: {reason:?}")]
    Refused {
        reason: crate::refusals::RefusalItem,
    },
    /// It was not saved: why, typed, with its values. Its file is as it was.
    #[error("not saved: {reason:?}")]
    NotSaved { reason: crate::reasons::ReasonItem },
    /// A setting the configuration does not take: which one (`terminal.font_size`) and why,
    /// typed. The file is as it was.
    #[error("`{field}`: {reason:?}")]
    InvalidSetting {
        field: String,
        reason: crate::reasons::SettingProblemItem,
    },
    /// It was not opened (a variable has no value, it is not valid, a program is missing): why,
    /// typed, with its values.
    #[error("not opened: {reason:?}")]
    NotOpened { reason: crate::reasons::ReasonItem },
    /// It was not deleted: why, typed, with its values. Its file is as it was.
    #[error("not deleted: {reason:?}")]
    NotDeleted { reason: crate::reasons::ReasonItem },
    /// The connection test could not start (the connection or profile does not resolve, a
    /// password reference could not be read): why, typed, with its values.
    #[error("not tested: {reason:?}")]
    NotTested { reason: crate::reasons::ReasonItem },
    /// The connection is in a team folder the person has not trusted: nothing of it is used
    /// until they do (ADR-014). The folder's root.
    #[error("its team folder {folder} is not trusted yet")]
    TeamFolderUntrusted { folder: String },
    /// The connection, or something it uses, changed in its team folder since it was trusted:
    /// it is not used until the change is reviewed (ADR-014). The folder's root.
    #[error("it changed in its team folder {folder}: review the change first")]
    TeamFolderChanged { folder: String },
    /// The team folder is open read-only, by the person's choice: nothing is saved in it from
    /// here. Its root.
    #[error("its team folder {folder} is open read-only")]
    TeamFolderReadOnly { folder: String },
    /// The team folder cannot be reached now (a share that is down). Its root.
    #[error("its team folder {folder} cannot be reached")]
    TeamFolderUnreachable { folder: String },
    /// The team folder was not opened or closed: why (not a team folder, out of reach), typed.
    #[error("the folder was not opened: {reason:?}")]
    FolderNotOpened { reason: crate::reasons::ReasonItem },
    /// Trust was not recorded: why, typed. The trust file is as it was.
    #[error("nothing was trusted: {reason:?}")]
    TrustNotRecorded { reason: crate::reasons::ReasonItem },
    /// An item accepted is no longer as the person was shown it: nothing was accepted, and the
    /// review is to be read again. Its file under `.spelaion/`.
    #[error("{item} changed again since it was shown: nothing was accepted")]
    ChangedSinceShown { item: String },
    /// An export or an import did not happen: why (a wrong passphrase or a changed file, a
    /// file that is not ours, a passphrase too short), typed. Nothing was written.
    #[error("not done: {reason:?}")]
    TransferNotDone { reason: crate::reasons::ReasonItem },
    /// A file operation did not happen (SSH-53): why, typed, naming the path.
    #[error("the file operation did not happen: {reason:?}")]
    FilesFailed { reason: crate::reasons::ReasonItem },
    /// The container's image has no shell, and its files are reached through one (SSH-97):
    /// nothing of them can be done. The container's name.
    #[error("the container {container} has no shell")]
    ContainerNoShell { container: String },
    /// The container's image lacks the program this needs (SSH-97): its name and the
    /// container's.
    #[error("the container {container} has no {program}")]
    ContainerLacks { container: String, program: String },
    /// The question is no longer waiting: answered already, or its session was closed.
    #[error("the question is no longer waiting")]
    PromptGone,
    /// The key was not loaded into the agent: why, typed (never a passphrase).
    #[error("the key was not loaded: {reason:?}")]
    KeyNotLoaded { reason: crate::reasons::ReasonItem },
    /// The answer did not fit the question, which the core cancelled.
    #[error("the answer did not fit the question, which was cancelled")]
    PromptCancelled,
    /// Looking for an update failed (no connection, GitHub did not answer): why. Nothing
    /// changed.
    #[error("could not look for an update: {detail}")]
    UpdateCheckFailed { detail: String },
    /// Something is under way that the person was not told installing would cut: started, or
    /// connected again, since they were. All that is under way now. Nothing was closed or
    /// installed; the page asks again.
    #[error("{} things are under way", work.len())]
    MoreUnderWay { work: Vec<crate::update::WorkItem> },
    /// The update to install is not the one the last check offered: check again. Nothing
    /// changed.
    #[error("that update is no longer the one offered")]
    UpdateGone,
    /// Another copy of the app is open, and installing the update would close it without asking.
    /// Nothing was installed or closed.
    #[error("another SpelaionSSH is open")]
    UpdateNotAlone,
    /// Another window is downloading or installing the update already. Nothing changed.
    #[error("the update is being installed already")]
    UpdateUnderWay,
    /// The update arrived but is not what SpelaionSSH's key signed for that version: tampered
    /// with, or signed by someone else. It was refused; nothing was installed or closed.
    #[error("the update to {version} was refused: {detail}")]
    UpdateRefused { version: String, detail: String },
    /// The update could not be downloaded or installed: why, and whether what quitting closes had
    /// been closed for it. The running version stays.
    #[error("the update was not installed: {detail}")]
    UpdateFailed { detail: String, closed: bool },
    /// The update's download was given up: nothing more arrived for `seconds`.
    #[error("the download stopped: nothing more arrived in {seconds} s")]
    UpdateStalled { seconds: u32 },
    /// The person's X server did not start, or does not answer (SSH-133): why, and what to do.
    #[error("{detail}")]
    XServerNotStarted { detail: String },
    /// The session's server asks before it joins an input group (a production server, ADR-009):
    /// the window asks the person, naming it, and joins it only once they agree. Its name.
    #[error("{name} asks before joining an input group")]
    GroupMustAsk { name: String },
    /// The session did not join an input group: the group or the session is gone. Why.
    #[error("not joined: {detail}")]
    NotJoined { detail: String },
}
