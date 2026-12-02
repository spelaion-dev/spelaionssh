//! What can go wrong with the state file, in the person's terms: every variant names the file.

use std::io;
use std::path::PathBuf;

/// A failure of the local state file. None of them is a reason to stop the program: losing
/// the file loses history and layout, never a connection (ADR-013).
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The folder that holds the state file does not exist and could not be created.
    #[error("could not create the folder of the state file {path}")]
    Folder {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    /// The file could not be opened as a SQLite database: it is damaged, it is something
    /// else, or it cannot be read.
    #[error("could not open the state file {path}")]
    Open {
        path: PathBuf,
        #[source]
        source: DatabaseError,
    },

    /// The file was written by a newer version of SpelaionSSH. It is left untouched.
    #[error(
        "the state file {path} was written by a newer version of SpelaionSSH \
         (its schema is version {found}; this version reads up to {supported})"
    )]
    NewerVersion {
        path: PathBuf,
        found: u32,
        supported: u32,
    },

    /// SQLite would not put the file in write-ahead-log mode, which the app and
    /// `spelaionssh mcp` need to use it at the same time. A network drive is the usual cause.
    #[error(
        "the state file {path} cannot be shared between processes \
         (SQLite kept the journal mode \"{mode}\" instead of \"wal\")"
    )]
    WalUnavailable { path: PathBuf, mode: String },

    /// A migration failed. The file is left at the version it had before opening it.
    #[error("could not update the state file {path} to schema version {version}")]
    Migration {
        path: PathBuf,
        version: u32,
        #[source]
        source: DatabaseError,
    },

    /// A read or a write failed after the file was open.
    #[error("could not read or write the state file {path}")]
    Database {
        path: PathBuf,
        #[source]
        source: DatabaseError,
    },

    /// The folder of a recent connection is not valid UTF-8, so it cannot be stored.
    #[error("the folder {folder} of a recent connection is not valid UTF-8")]
    FolderNotUtf8 { folder: PathBuf },

    /// The thread that owns the file could not be started.
    #[error("could not start the thread that owns the state file {path}")]
    Thread {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    /// The thread that owns the file has stopped, so nothing more can be read or written.
    #[error("the state file is closed: the thread that owned it has stopped")]
    Stopped,
}

/// An error of the SQLite library, kept opaque so that no type of the library is part of this
/// crate's API.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct DatabaseError(rusqlite::Error);

impl DatabaseError {
    pub(crate) fn new(error: rusqlite::Error) -> Self {
        Self(error)
    }
}
