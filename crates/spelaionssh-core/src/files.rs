//! The file client (ADR-010, FILE-1, FILE-2, SSH-51): SFTP with the `russh-sftp` crate on
//! session channels of the server's connection, through its route actor (ADR-021): opening it
//! logs in to nothing again when the server already has a connection, and every channel is a
//! session the server counts.
//!
//! What phase 0 found (`docs/agent-map/core.md`, "Files and transfers") shapes it:
//! - the explorer has an SFTP channel of its own, apart from any transfer's: a listing on a
//!   channel that is downloading waits behind the reads;
//! - folders are listed on the raw session, in batches, so a big one starts arriving at once;
//! - names are bytes (`raw-string`): a name that is not UTF-8 is used again as the server gave
//!   it;
//! - nothing that is not a regular file is ever opened (a FIFO blocked a channel for good), and
//!   a channel whose request timed out is replaced, not used again;
//! - `symlink` takes its two arguments swapped for an OpenSSH server;
//! - owner and group names come from `users-groups-by-id@openssh.com`;
//! - a folder that is not empty is deleted by walking its tree.
//!
//! File contents go between the disk and the network here, never through an adapter's page.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::fs::File as SftpFile;
use russh_sftp::client::{Config as SftpConfig, RawSftpSession, SftpSession};
use russh_sftp::protocol::{FileAttributes, OpenFlags, Packet, StatusCode};
use spelaion_transport::{
    ConnectionState, HopProblem, Interaction, ProgramEnd, Secret, TransportError,
};
use spelaionssh_config::{FilesProtocol, ResolvedConnection, ResolvedEndpoint};
use tokio::io::AsyncWriteExt;
use tokio::sync::{OnceCell, mpsc, watch};

use crate::route::{self, Plan, RouteSecrets};
use crate::routes::{Asker, BeforeRun, Lease, RouteToOpen, Routes, Unavailable};
use crate::under_way::{Change, Starts, Work};

mod for_agent;
mod in_container;
mod startup_file;
mod upload;

pub use in_container::{FileAction, Inside};
pub use startup_file::{BEGIN_MARKER, END_MARKER, StartupFileAdded, StartupShell};
pub(crate) use upload::{SftpUpload, ShellUpload, Source, windows_path};

/// Seconds an SFTP request may wait for its reply before its channel is replaced.
const REQUEST_TIMEOUT_SECS: u64 = 15;
/// Writes a transfer's SFTP session keeps in flight.
const WRITES_IN_FLIGHT: usize = 64;

/// How long a stopped SFTP session's connection is given to say it went down: the route learns
/// it from the transport just after the connection's channels end.
const CONNECTION_SETTLES: std::time::Duration = std::time::Duration::from_secs(2);
/// How long a server is given, once its SFTP ended while starting, to say with which status.
const STATUS_ARRIVES: std::time::Duration = std::time::Duration::from_secs(2);
/// The exit status with which a shell says that the program it was given is not there: OpenSSH
/// and Dropbear start the SFTP program through the account's shell.
const NOT_FOUND: u32 = 127;

/// The most user or group ids asked in one `users-groups-by-id@openssh.com` request: 4 bytes
/// each, far below OpenSSH's 256 KiB packet limit, whose excess closes the channel.
pub const OWNER_IDS_PER_REQUEST: usize = 4096;

/// Where an explorer opens (TERM-10, SSH-120), from [`Files::start_folder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartFolder {
    pub path: RemotePath,
    /// The server's start directory, when there is one and it could not be opened: the
    /// explorer then opens in the home folder.
    pub not_opened: Option<StartFolderNotOpened>,
}

/// A start directory the explorer could not open, as the server's file writes it, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartFolderNotOpened {
    pub directory: String,
    pub why: String,
}

/// A path on the server, as its bytes: a name need not be UTF-8 (FILE-2).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RemotePath(Vec<u8>);

impl RemotePath {
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// `name` inside this folder.
    pub fn join(&self, name: &[u8]) -> Self {
        let mut bytes = self.0.clone();
        if !bytes.ends_with(b"/") {
            bytes.push(b'/');
        }
        bytes.extend_from_slice(name);
        Self(bytes)
    }

    /// As a person reads it: bytes that are not UTF-8 shown as replacement characters.
    pub fn display(&self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }
}

impl From<&str> for RemotePath {
    fn from(text: &str) -> Self {
        Self(text.as_bytes().to_vec())
    }
}

/// What an entry is, from the type bits of its mode (`russh-sftp`'s own type has only file,
/// folder, link and other).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Folder,
    Link,
    Fifo,
    Socket,
    CharDevice,
    BlockDevice,
    /// The server sent no type.
    Unknown,
}

impl EntryKind {
    fn of(mode: Option<u32>) -> Self {
        match mode.map(|mode| mode & 0o170_000) {
            Some(0o100_000) => EntryKind::File,
            Some(0o040_000) => EntryKind::Folder,
            Some(0o120_000) => EntryKind::Link,
            Some(0o010_000) => EntryKind::Fifo,
            Some(0o140_000) => EntryKind::Socket,
            Some(0o020_000) => EntryKind::CharDevice,
            Some(0o060_000) => EntryKind::BlockDevice,
            Some(_) | None => EntryKind::Unknown,
        }
    }
}

/// A path found on the server ([`Files::locate`]): absolute, and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub path: RemotePath,
    pub kind: EntryKind,
}

/// What the server says of a file. Times are whole seconds, as SFTP version 3 has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    pub kind: EntryKind,
    pub size: Option<u64>,
    /// The permission bits, setuid, setgid and sticky included (`mode & 0o7777`).
    pub permissions: Option<u32>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub modified: Option<u32>,
    pub accessed: Option<u32>,
}

impl Metadata {
    fn of(attrs: &FileAttributes) -> Self {
        Self {
            kind: EntryKind::of(attrs.permissions),
            size: attrs.size,
            permissions: attrs.permissions.map(|mode| mode & 0o7777),
            uid: attrs.uid,
            gid: attrs.gid,
            modified: attrs.mtime,
            accessed: attrs.atime,
        }
    }
}

/// An entry of a folder: its name, as the server's bytes, and what it is (not followed: a link
/// is a link).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: Vec<u8>,
    pub metadata: Metadata,
}

/// The batches of a listing, as they arrive; an error ends it.
pub type Listing = mpsc::Receiver<Result<Vec<Entry>, FilesError>>;

/// Why a file operation did not happen. Names the path as a person reads it, never a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FilesError {
    #[error("a Telnet device has no files")]
    NotSsh,
    #[error("the server could not be reached for its files: {0}")]
    Unavailable(crate::Unreached),
    /// The server does not resolve now.
    #[error("the server could not be reached for its files: {0}")]
    Unresolved(spelaionssh_config::ResolveError),
    /// It could not be reached, for a reason only the person can settle in the app: an unknown
    /// key, a secret nobody keeps, a changed key (MCP-4).
    #[error("the server could not be reached for its files: {unreached}")]
    NeedsPerson {
        unreached: crate::Unreached,
        action: crate::core::PersonAction,
    },
    /// The server refused one more session on its connection, and nothing asked for a second
    /// one (a queued transfer waits for a free session; ADR-021). The server's message.
    #[error("the server allows no more sessions on this connection: {0}")]
    NoFreeSession(String),
    /// A file was to be opened for editing.
    #[error(transparent)]
    UpdateInstalling(#[from] crate::under_way::UpdateInstalling),
    #[error("the server has no SFTP subsystem: {0}")]
    NoSftp(String),
    #[error("{path}: no such file or folder")]
    NoSuchFile { path: String },
    #[error("{path}: permission denied")]
    PermissionDenied { path: String },
    #[error("{path}: {message}")]
    Failed { path: String, message: String },
    /// An upload's temporary file could not be kept to itself on the server: its private
    /// staging folder was not, or stopped being, a folder of this account's that no one else
    /// may enter. Nothing was renamed over `path`.
    #[error(
        "{path}: the server could not keep the upload's temporary file to itself, so nothing was replaced"
    )]
    UploadNotProtected { path: String },
    /// A folder being downloaded lists a name that cannot be one name of this computer's (a
    /// `/`, `..`, a Windows device or stream), so nothing of it is written.
    #[error(
        "{folder}: the server lists {name:?}, which cannot be a file's name here, so the folder is not downloaded"
    )]
    UnsafeName { folder: String, name: String },
    /// Only a regular file is opened: a FIFO, a socket or a device can block the channel.
    #[error("{path} is not a regular file ({kind:?}), so it is not opened")]
    NotARegularFile { path: String, kind: EntryKind },
    /// The server did not answer in time; the explorer's channel was replaced, and the request
    /// was not sent again.
    #[error("{path}: the server did not answer in time")]
    TimedOut { path: String },
    /// The server did not answer the command that changes `path` in time. Once asked for, it may
    /// be running, so it is not said to have failed; it is not sent again.
    #[error("{path}: the server did not answer in time, and what was asked may have been done")]
    MayHaveRun { path: String },
    #[error("{path}: {message}")]
    Local { path: String, message: String },
    /// The connection to the server ended while `path` was being worked on; its SFTP channel
    /// went with it. Nothing reconnects on its own.
    #[error("{path}: the connection to {server} was lost")]
    ConnectionLost { path: String, server: String },
    /// The server closed the SFTP channel `path` was being worked on, and the connection
    /// stayed (its SFTP program ended or was stopped).
    #[error("{path}: {server} closed the file channel")]
    ChannelClosed { path: String, server: String },
    /// The connection to the server ended while SFTP was starting on it: not a server without
    /// SFTP, so SCP is not tried. Nothing reconnects on its own.
    #[error("the connection to {server} was lost while SFTP was starting")]
    StartLost { server: String },
    /// The server closed the channel while SFTP was starting on it, and the connection stayed.
    /// A missing SFTP program does it, and so does one that was stopped: neither is said as the
    /// cause.
    #[error(
        "{server} closed the file channel while SFTP was starting; it may not have SFTP installed"
    )]
    StartClosed { server: String },
    /// `files.name_encoding` names no encoding `encoding_rs` knows (the WHATWG's labels).
    #[error("unknown character encoding \"{0}\" in files.name_encoding")]
    UnknownNameEncoding(String),
    /// A name typed has a character the server's `files.name_encoding` cannot hold.
    #[error(
        "\"{name}\": a character of it has no place in {encoding}, the server's encoding of names"
    )]
    NotInNameEncoding { name: String, encoding: String },
    /// The container's image has no shell (`sh`): its files are reached only through one
    /// (CONT-5, SSH-97), so nothing of them can be done.
    #[error("the container {container} has no shell (sh), and its files are reached through one")]
    NoShellInContainer { container: String },
    /// The container's image has no `program`, which this needs: listing its folders needs
    /// `stat`, a transfer `cat`, a rename `mv`.
    #[error("the container {container} has no {program}, which this needs")]
    ContainerLacks {
        container: String,
        program: &'static str,
    },
    /// A shell's startup file (`file`, as `~/.bashrc`) is written only in the login user's home,
    /// as that user (SSH-279): these files are a container's or another account's.
    #[error(
        "{file} is written only as the server's login user, and these files are a container's or another account's"
    )]
    StartupFileNotLogin { file: String },
}

/// Whether `error` says the SFTP session stopped: its channel ended, so the requests waiting
/// lost their reply ("sender dropped"), later ones are refused ("session closed"), and one sent
/// just as it stopped finds its queue gone ("SendError: channel closed"). The `russh-sftp` crate
/// says it only in these words, with no type of their own; what a server says of a file is a
/// `Status`, never one of them.
fn session_stopped(error: &SftpError) -> bool {
    match error {
        SftpError::UnexpectedBehavior(message) => {
            matches!(
                message.as_str(),
                "sender dropped" | "session closed" | "SendError: channel closed"
            )
        }
        SftpError::Status(_)
        | SftpError::IO(_)
        | SftpError::Timeout
        | SftpError::Limited(_)
        | SftpError::UnexpectedPacket => false,
    }
}

/// [`session_stopped`] for an error of reading or writing a file of the session, which carries
/// the session's error inside.
fn io_session_stopped(error: &std::io::Error) -> bool {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<SftpError>())
        .is_some_and(session_stopped)
}

/// What tells, once an SFTP session stopped, whether the connection it was on went with it:
/// that connection's state, read without holding it, and the server's name as the person knows
/// it.
#[derive(Clone)]
struct Ended {
    server: String,
    connection: watch::Receiver<ConnectionState>,
    /// Whether the connection was lost, once a channel of it ended: found out once, then kept,
    /// since what becomes of the connection later says nothing of that end.
    lost: Arc<OnceCell<bool>>,
}

impl Ended {
    fn new(server: String, connection: watch::Receiver<ConnectionState>) -> Self {
        Self {
            server,
            connection,
            lost: Arc::default(),
        }
    }

    /// Whether the connection was lost with the channel: it is down, or goes down within
    /// [`CONNECTION_SETTLES`]. Otherwise the server closed only the channel. Asked while
    /// something holds the connection ([`KeepLease::note_end`]): let go with its last channel, it
    /// would be closed from here before its loss is known.
    async fn connection_lost(&self) -> bool {
        *self
            .lost
            .get_or_init(|| async {
                let mut connection = self.connection.clone();
                let settled = tokio::time::timeout(
                    CONNECTION_SETTLES,
                    connection.wait_for(|state| !matches!(state, ConnectionState::Up)),
                )
                .await;
                match settled {
                    Ok(Ok(state)) => match &*state {
                        ConnectionState::Down { .. } => true,
                        // Closed from here: not lost.
                        ConnectionState::Closed | ConnectionState::Up => false,
                    },
                    // Every handle of it is gone, which is to be closed from here; or it is up.
                    Ok(Err(_)) | Err(_) => false,
                }
            })
            .await
    }

    /// The error for `path` once its SFTP session stopped.
    async fn error(&self, path: &RemotePath) -> FilesError {
        let (path, server) = (path.display(), self.server.clone());
        if self.connection_lost().await {
            FilesError::ConnectionLost { path, server }
        } else {
            FilesError::ChannelClosed { path, server }
        }
    }

    /// The error once the channel ended while SFTP was starting on it.
    async fn while_starting(&self) -> FilesError {
        let server = self.server.clone();
        if self.connection_lost().await {
            FilesError::StartLost { server }
        } else {
            FilesError::StartClosed { server }
        }
    }

    /// `error` of a request about `path`.
    async fn sftp(&self, path: &RemotePath, error: SftpError) -> FilesError {
        if session_stopped(&error) {
            self.error(path).await
        } else {
            failure(path, error)
        }
    }

    /// `error` of reading or writing the file `path`.
    async fn io(&self, path: &RemotePath, error: &std::io::Error) -> FilesError {
        if io_session_stopped(error) {
            self.error(path).await
        } else {
            FilesError::Failed {
                path: path.display(),
                message: error.to_string(),
            }
        }
    }
}

fn failure(path: &RemotePath, error: SftpError) -> FilesError {
    let path = path.display();
    match error {
        SftpError::Status(status) => match status.status_code {
            StatusCode::NoSuchFile => FilesError::NoSuchFile { path },
            StatusCode::PermissionDenied => FilesError::PermissionDenied { path },
            _ => FilesError::Failed {
                path,
                message: format!("{}: {}", status.status_code, status.error_message),
            },
        },
        SftpError::Timeout => FilesError::TimedOut { path },
        other => FilesError::Failed {
            path,
            message: other.to_string(),
        },
    }
}

/// How a server's SFTP channels are opened: on its route's connection, through its route
/// actor, as `asker`'s work. For the person, a second connection is asked for, never opened
/// unasked; for an agent, it is refused, and the connection is kept for its idle time
/// (ADR-021).
struct Opener {
    routes: Routes,
    connection: ResolvedConnection,
    interaction: Arc<dyn Interaction>,
    how: How,
    /// Whose files these are: every channel they open is that one's work, except a queued
    /// transfer's, which is the app's.
    asker: Asker,
    /// The container of the host whose files these are (CONT-5, SSH-97): every command runs in
    /// it through the host's engine. `None`: the server's own.
    inside: Option<Inside>,
    /// Whether the server's tool that runs before connecting runs when its route must connect
    /// again for these files: for the person's explorer and its transfers, never an agent's
    /// (ADR-018, SSH-180).
    before: BeforeRun,
}

/// How SFTP starts on a channel.
enum How {
    /// The server's `sftp` subsystem, as the login user.
    Subsystem,
    /// The server's SFTP program through `sudo`, as `user` (FILE-8, SSH-59). `password` is the
    /// login user's own, once `sudo` asked for it, for the channels after the first.
    Sudo {
        user: String,
        password: Mutex<Option<Secret>>,
    },
}

/// Where the server's SFTP program may be, in the order tried: Debian, Alpine and Arch, Red
/// Hat. Fixed paths: no name ever becomes part of the command line.
const SFTP_SERVERS: [&str; 4] = [
    "/usr/lib/openssh/sftp-server",
    "/usr/lib/ssh/sftp-server",
    "/usr/libexec/openssh/sftp-server",
    "/usr/libexec/sftp-server",
];

/// How long a program started through `sudo` is given to fail before it is taken as running.
const SUDO_SETTLES: std::time::Duration = std::time::Duration::from_millis(700);

/// Whether `user` may be named on `sudo`'s command line: a plain account name.
fn plain_user(user: &str) -> bool {
    !user.is_empty()
        && user.len() <= 32
        && !user.starts_with('-')
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// What a program started through `sudo` did in its first moments.
enum Started {
    /// Still running: SFTP can start.
    Running(spelaion_transport::SessionChannel),
    /// It ended, saying this on its error output.
    Ended(String),
}

/// An SFTP channel's stream and the session it holds on the server. Declared in this order, the
/// stream goes before the lease.
struct Channel {
    stream: spelaion_transport::ByteStream,
    /// How the subsystem's program ended, if SFTP does not start; `None` through `sudo`.
    program: Option<ProgramEnd>,
    /// Which connection of the route it is on (1 for the first).
    number: u32,
    /// What tells, once its SFTP session stopped, whether that connection went with it.
    ended: Ended,
    /// Held, never read: dropped after the stream, it tells the route the channel is gone.
    lease: Arc<Lease>,
}

impl Opener {
    /// A route with no secrets read: for channels after the first, on a connection that is up
    /// (a connection that is not is opened asking the person).
    fn route(&self) -> Result<RouteToOpen, FilesError> {
        match route::plan(&self.connection, RouteSecrets::default()) {
            Plan::Connection { route } => Ok(route.into()),
            Plan::Stream { .. } => Err(FilesError::NotSsh),
        }
    }

    async fn channel(&self, route: RouteToOpen, asker: Asker) -> Result<Channel, FilesError> {
        if let How::Sudo { user, password } = &self.how {
            return self.sudo_channel(route, asker, user, password).await;
        }
        let opened = self.session(route, asker).await?;
        let ended = self.ended(&opened.connection);
        let mut channel = opened.channel;
        if let Err(error) = channel.subsystem("sftp").await {
            return Err(match &error {
                TransportError::Hop {
                    problem: HopProblem::Refused { .. },
                    ..
                } => FilesError::NoSftp(error.to_string()),
                // One that did not answer may have it: that is not to be without SFTP.
                TransportError::Timeout { .. } => {
                    FilesError::Unavailable(crate::Unreached::transport(&error))
                }
                // The channel ended before an answer, alone or with its connection.
                _ => ended.while_starting().await,
            });
        }
        let (stream, program) = channel
            .into_stream_and_end()
            .map_err(|error| FilesError::Unavailable(crate::Unreached::transport(&error)))?;
        Ok(Channel {
            stream,
            program: Some(program),
            number: opened.number,
            ended,
            lease: Arc::new(opened.lease),
        })
    }

    /// What tells whether `connection` went down once a channel of it stopped.
    fn ended(&self, connection: &spelaion_transport::Connection) -> Ended {
        Ended::new(self.connection.name.clone(), connection.state_changes())
    }

    /// A session channel of the route, as `asker`'s work.
    async fn session(
        &self,
        route: RouteToOpen,
        asker: Asker,
    ) -> Result<crate::routes::Opened, FilesError> {
        self.routes
            .session(
                &self.connection,
                route,
                asker,
                self.before.clone(),
                self.interaction.clone(),
                crate::routes::Watch::default(),
            )
            .await
            .map_err(|unavailable| match unavailable {
                Unavailable::Failed(error) => match crate::core::PersonAction::of(&error) {
                    Some(action) => FilesError::NeedsPerson {
                        unreached: crate::Unreached::transport(&error),
                        action,
                    },
                    None => FilesError::Unavailable(crate::Unreached::transport(&error)),
                },
                Unavailable::Refused(refused) => FilesError::NoFreeSession(refused.message),
                // With the tool's output: shown where the explorer or the transfer shows its
                // error.
                Unavailable::BeforeConnect(stopped) => {
                    FilesError::Unavailable(crate::Unreached::stopped(&stopped))
                }
                Unavailable::NotRead(why) => {
                    FilesError::Unavailable(crate::Unreached::not_read(&why))
                }
                Unavailable::Closing => FilesError::Unavailable(crate::Unreached::closing()),
            })
    }

    /// The server's SFTP program through `sudo`, as `user`. Which fixed path the program is at
    /// is found first (`test -x`, as the login user); then `sudo -n`, on every channel, so a
    /// password is never written where `sudo` would not read it (it may need none: a rule
    /// without one, or credentials it remembers) and pass it on to the SFTP program. Only where
    /// `sudo -n` says a password is required is the login user's own given on `sudo -k -S`'s
    /// input: asked once (through the interaction), then the one `sudo` took, for the later
    /// channels of these files. `-k` makes `sudo` read it whatever it remembers, and leaves
    /// nothing remembered on the server.
    async fn sudo_channel(
        &self,
        route: RouteToOpen,
        asker: Asker,
        user: &str,
        password: &Mutex<Option<Secret>>,
    ) -> Result<Channel, FilesError> {
        let refused = |message: String| FilesError::Failed {
            path: format!("sudo -u {user}"),
            message,
        };
        let program = self.sftp_program(route.clone(), asker).await?;
        let opened = self.session(route.clone(), asker).await?;
        let started = start_sudo(
            opened.channel,
            &format!("sudo -n -u {user} -- {program}"),
            None,
        )
        .await?;
        let stderr = match started {
            Started::Running(channel) => {
                let ended = self.ended(&opened.connection);
                return running(channel, opened.number, ended, opened.lease);
            }
            Started::Ended(stderr) => stderr,
        };
        drop(opened.lease);
        if !stderr.contains("password is required") {
            return Err(refused(sudo_said(&stderr)));
        }
        let known = password
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let (secret, asked) = match known {
            Some(secret) => (secret, false),
            // `sudo` wants the login user's password: asked once.
            None => {
                let hop = self.connection.route.hops.len();
                let (login, host) = match &self.connection.endpoint {
                    ResolvedEndpoint::Ssh { server } => (server.user.clone(), server.host.clone()),
                    ResolvedEndpoint::Telnet { .. } => return Err(FilesError::NotSsh),
                };
                let asked = self
                    .interaction
                    .ask_secret(&spelaion_transport::SecretRequest::Password {
                        hop,
                        user: login,
                        host,
                        can_remember: false,
                    })
                    .await
                    .ok_or_else(|| refused("the password for sudo was not given".into()))?;
                (asked, true)
            }
        };
        let opened = self.session(route, asker).await?;
        let started = start_sudo(
            opened.channel,
            &format!("sudo -k -S -p '' -u {user} -- {program}"),
            Some(&secret),
        )
        .await?;
        match started {
            Started::Running(channel) => {
                if asked {
                    *password
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(secret);
                }
                running(
                    channel,
                    opened.number,
                    self.ended(&opened.connection),
                    opened.lease,
                )
            }
            Started::Ended(stderr) => Err(refused(sudo_said(&stderr))),
        }
    }

    /// The first of [`SFTP_SERVERS`] the server has, asked with `test -x` as the login user on
    /// a channel of its own.
    async fn sftp_program(
        &self,
        route: RouteToOpen,
        asker: Asker,
    ) -> Result<&'static str, FilesError> {
        for program in SFTP_SERVERS {
            let opened = self.session(route.clone(), asker).await?;
            let mut channel = opened.channel;
            let test = format!("test -x {program}");
            let (status, _, _) = answer_to(&mut channel, &test, Effect::ReadsShort).await?;
            if status == 0 {
                return Ok(program);
            }
        }
        Err(FilesError::NoSftp(
            "the server has no SFTP program at any of the usual paths".into(),
        ))
    }
}

/// A channel whose program runs, as an SFTP stream.
fn running(
    channel: spelaion_transport::SessionChannel,
    number: u32,
    ended: Ended,
    lease: Lease,
) -> Result<Channel, FilesError> {
    let stream = channel
        .into_stream()
        .map_err(|error| FilesError::Unavailable(crate::Unreached::transport(&error)))?;
    Ok(Channel {
        stream,
        program: None,
        number,
        ended,
        lease: Arc::new(lease),
    })
}

/// What `sudo` said, on one line: its own messages (`sudo: …`, `Sorry, …`), without the lecture
/// it gives the first time.
fn sudo_said(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let own: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| line.starts_with("sudo:") || line.starts_with("Sorry"))
        .collect();
    match (own.is_empty(), lines.is_empty()) {
        (false, _) => own.join(" "),
        (true, false) => lines.join(" "),
        (true, true) => "it ended without saying why".into(),
    }
}

/// Runs `command` on `channel`, giving `password` and a newline on its input first, and waits
/// [`SUDO_SETTLES`] to see whether it ends: a program that is still running has started.
async fn start_sudo(
    mut channel: spelaion_transport::SessionChannel,
    command: &str,
    password: Option<&Secret>,
) -> Result<Started, FilesError> {
    channel
        .exec_answered(command)
        .await
        .map_err(|error| Effect::Reads.failed(&error))?;
    if let Some(password) = password {
        // Wiped once written; sized first, so growing it leaves no copy behind.
        let text = password.expose().as_bytes();
        let mut line = zeroize::Zeroizing::new(Vec::with_capacity(text.len() + 1));
        line.extend_from_slice(text);
        line.push(b'\n');
        channel
            .write(&line)
            .await
            .map_err(|error| FilesError::Unavailable(crate::Unreached::transport(&error)))?;
    }
    Ok(match settle(&mut channel).await {
        Some(stderr) => Started::Ended(stderr),
        None => Started::Running(channel),
    })
}

/// What a channel tells after a program was started on it: [`SessionChannel`]'s events, or a
/// test's.
///
/// [`SessionChannel`]: spelaion_transport::SessionChannel
trait ChannelEvents: Send {
    fn event(
        &mut self,
    ) -> impl std::future::Future<Output = Option<spelaion_transport::ChannelEvent>> + Send;
}

impl ChannelEvents for spelaion_transport::SessionChannel {
    async fn event(&mut self) -> Option<spelaion_transport::ChannelEvent> {
        self.next().await
    }
}

/// Waits [`SUDO_SETTLES`] to see whether the program started on `events` ends: `None` while it
/// is still running, else everything it said on its error output.
///
/// Once it has exited, the channel is read on until it closes (or the time is up): OpenSSH can
/// send the exit status before the last of the error output, and `sudo` writes its message in
/// pieces (`sudo`, `: `, the text), so stopping at the exit status could keep only "sudo" and
/// miss "a password is required" (SSH-244).
async fn settle(events: &mut impl ChannelEvents) -> Option<String> {
    let mut stderr = Vec::new();
    let mut exited = false;
    let deadline = tokio::time::Instant::now() + SUDO_SETTLES;
    loop {
        match tokio::time::timeout_at(deadline, events.event()).await {
            Err(_) => {
                let said = String::from_utf8_lossy(&stderr).into_owned();
                // A refused password is said on the error output while `sudo` waits for another.
                if exited || said.contains("try again") {
                    return Some(said);
                }
                // Nothing for a while: it runs.
                return None;
            }
            Ok(None) => return Some(String::from_utf8_lossy(&stderr).into_owned()),
            Ok(Some(spelaion_transport::ChannelEvent::Stderr(bytes))) => stderr.extend(bytes),
            Ok(Some(
                spelaion_transport::ChannelEvent::ExitStatus(_)
                | spelaion_transport::ChannelEvent::ExitSignal { .. }
                | spelaion_transport::ChannelEvent::Eof,
            )) => exited = true,
            // The SFTP program says nothing before the client speaks.
            Ok(Some(spelaion_transport::ChannelEvent::Data(_))) => {}
        }
    }
}

/// The explorer's SFTP session. Its stream holds the channel's lease ([`KeepLease`]), so the
/// route is told the channel is gone only once the SFTP session has let go of it, and the
/// connection then closes if it was its last (released earlier, the connection still counted
/// the channel and stayed open, holding what logged it in).
struct Explorer {
    raw: Arc<RawSftpSession>,
    ended: Ended,
}

/// What the server's SFTP offers beyond version 3.
#[derive(Debug, Clone, Copy, Default)]
struct Features {
    posix_rename: bool,
    hardlink: bool,
    users_groups: bool,
    /// The server is OpenSSH's (it offers `@openssh.com` extensions): its `symlink` reads its
    /// two arguments in the opposite order from the draft.
    openssh: bool,
}

/// A server's files: the explorer's SFTP channel, and how to open a transfer's.
pub struct Files {
    /// `None` for a server without SFTP, or whose file forces SCP: everything goes by commands
    /// and SCP (SSH-57).
    explorer: Option<Mutex<Arc<Explorer>>>,
    opener: Opener,
    features: Features,
    number: u32,
    names: Mutex<Names>,
    /// `files.name_encoding`: how names are shown and typed, never what they are.
    name_encoding: &'static encoding_rs::Encoding,
    /// In a container: the programs of [`in_container::PROGRAMS`] its image has not, so what
    /// needs one is refused saying so (SSH-97).
    lacks: Vec<&'static str>,
    /// In a container: the host's connection, held while these files are open, since no
    /// channel of theirs stays open between commands. Held, never read.
    _held: Option<Lease>,
    /// Where a deletion or a change of the startup file is under way ([`Files::told_in`]).
    starts: Starts,
}

/// Whose files a [`Files`] are: what opening them again needs, besides the connection
/// (SSH-204). A finished transfer keeps only this, so that its retry opens them again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Whose {
    /// The login user's, by the server's SFTP or by commands.
    Login,
    /// Another account's, through `sudo` (FILE-8).
    As(String),
    /// A container's of the host (CONT-5).
    Container(Inside),
}

#[derive(Default)]
struct Names {
    users: HashMap<u32, String>,
    groups: HashMap<u32, String>,
}

impl Files {
    /// These files, with the changes that an update must ask about told in `starts` (SSH-429).
    pub(crate) fn told_in(mut self, starts: Starts) -> Self {
        self.starts = starts;
        self
    }

    /// Whose files these are, to open them again.
    pub(crate) fn whose(&self) -> Whose {
        match (&self.opener.inside, &self.opener.how) {
            (Some(inside), _) => Whose::Container(inside.clone()),
            (None, How::Subsystem) => Whose::Login,
            (None, How::Sudo { user, .. }) => Whose::As(user.clone()),
        }
    }

    /// Opens the explorer's channel on `connection`'s route (logging in with `route` when the
    /// server has no connection yet), as `asker`'s work, running the
    /// server's before-connect tool as `before` says when the route must connect.
    pub(crate) async fn open(
        routes: Routes,
        connection: ResolvedConnection,
        route: RouteToOpen,
        interaction: Arc<dyn Interaction>,
        as_user: Option<&str>,
        asker: Asker,
        before: BeforeRun,
    ) -> Result<Files, FilesError> {
        let how = match as_user {
            None => How::Subsystem,
            Some(user) if plain_user(user) => How::Sudo {
                user: user.to_owned(),
                password: Mutex::new(None),
            },
            Some(user) => {
                return Err(FilesError::Failed {
                    path: user.to_owned(),
                    message: "not an account name: letters, digits, `_`, `-` and `.`".into(),
                });
            }
        };
        let opener = Opener {
            routes,
            connection,
            interaction,
            how,
            asker,
            inside: None,
            before,
        };
        Files::begin(opener, route).await
    }

    /// The files of `inside`, a container of the host (CONT-5, SSH-97): no SFTP is tried, and
    /// every command runs in the container.
    pub(crate) async fn open_in(
        routes: Routes,
        connection: ResolvedConnection,
        route: RouteToOpen,
        interaction: Arc<dyn Interaction>,
        asker: Asker,
        before: BeforeRun,
        inside: Inside,
    ) -> Result<Files, FilesError> {
        let opener = Opener {
            routes,
            connection,
            interaction,
            how: How::Subsystem,
            asker,
            inside: Some(inside),
            before,
        };
        Files::begin(opener, route).await
    }

    /// [`Files::open`] and [`Files::open_in`], once they know how and where.
    async fn begin(opener: Opener, route: RouteToOpen) -> Result<Files, FilesError> {
        if matches!(opener.connection.endpoint, ResolvedEndpoint::Telnet { .. }) {
            return Err(FilesError::NotSsh);
        }
        let label = opener.connection.files.name_encoding.trim();
        let name_encoding = encoding_rs::Encoding::for_label(label.as_bytes())
            .ok_or_else(|| FilesError::UnknownNameEncoding(label.to_owned()))?;
        let forced = opener.connection.files.protocol;
        let in_container = opener.inside.is_some();
        if in_container {
            return Files::in_container(opener, route, name_encoding).await;
        }
        if forced == Some(FilesProtocol::Scp) {
            return match &opener.how {
                How::Subsystem => {
                    Files::without_sftp(opener, "files.protocol is scp".into(), name_encoding).await
                }
                How::Sudo { user, .. } => Err(FilesError::Failed {
                    path: format!("sudo -u {user}"),
                    message: "browsing as another account needs SFTP, and files.protocol is scp"
                        .into(),
                }),
            };
        }
        let (number, explorer, version) = match explore(&opener, route).await {
            Ok(started) => started,
            // Listings by commands, contents by SCP (FILE-6, SSH-57), unless the server's file
            // says SFTP.
            Err(NotStarted::WithoutSftp(why))
                if matches!(opener.how, How::Subsystem) && forced.is_none() =>
            {
                return Files::without_sftp(opener, why, name_encoding).await;
            }
            Err(NotStarted::WithoutSftp(why)) if forced == Some(FilesProtocol::Sftp) => {
                return Err(FilesError::NoSftp(format!(
                    "{why}; files.protocol is sftp, so SCP is not tried"
                )));
            }
            Err(NotStarted::WithoutSftp(why)) => return Err(FilesError::NoSftp(why)),
            Err(NotStarted::Failed(error)) => return Err(error),
        };
        let offers = |name: &str| version.extensions.contains_key(name);
        let features = Features {
            posix_rename: offers("posix-rename@openssh.com"),
            hardlink: offers("hardlink@openssh.com"),
            users_groups: offers("users-groups-by-id@openssh.com"),
            openssh: version
                .extensions
                .keys()
                .any(|name| name.ends_with("@openssh.com")),
        };
        Ok(Files {
            explorer: Some(Mutex::new(Arc::new(explorer))),
            opener,
            features,
            number,
            names: Mutex::new(Names::default()),
            name_encoding,
            lacks: Vec::new(),
            _held: None,
            starts: Starts::default(),
        })
    }

    /// Files of a server with no SFTP subsystem, or whose file forces SCP, where it has `scp`
    /// (SSH-57).
    async fn without_sftp(
        opener: Opener,
        why: String,
        name_encoding: &'static encoding_rs::Encoding,
    ) -> Result<Files, FilesError> {
        // Every command after this one carries a quoted path or is a script in POSIX `sh`:
        // none is sent to a shell that reads them otherwise (ADR-022).
        let (status, out, _, _) = run_on(&opener, SHELL_PROBE, Effect::ReadsShort).await?;
        if !reads_quotes_as_posix(status, &out) {
            return Err(FilesError::NoSftp(format!(
                "{why}; and its login shell does not read commands as a POSIX shell does, so \
                 its files are not reached by commands either"
            )));
        }
        let (status, _, _, number) = run_on(&opener, "command -v scp", Effect::ReadsShort).await?;
        if status != 0 {
            return Err(FilesError::NoSftp(format!(
                "{why}; and it has no scp either"
            )));
        }
        Ok(Files {
            explorer: None,
            opener,
            features: Features::default(),
            number,
            names: Mutex::new(Names::default()),
            name_encoding,
            lacks: Vec::new(),
            _held: None,
            starts: Starts::default(),
        })
    }

    /// A name or a path of the server as a person reads it, in the server's
    /// `files.name_encoding` (UTF-8 unless its file says another): a byte that does not decode
    /// is shown as U+FFFD. The name itself stays the server's bytes: an entry is used again by
    /// them, whatever it shows.
    pub fn name_text(&self, bytes: &[u8]) -> String {
        self.name_encoding
            .decode_without_bom_handling(bytes)
            .0
            .into_owned()
    }

    pub(crate) fn name_text_exact(&self, bytes: &[u8]) -> Option<String> {
        let (text, malformed) = self.name_encoding.decode_without_bom_handling(bytes);
        (!malformed).then(|| text.into_owned())
    }

    /// A name a person typed, as the server's bytes in its `files.name_encoding`; refused when
    /// a character has no place in that encoding, never sent changed.
    pub fn name_bytes(&self, text: &str) -> Result<Vec<u8>, FilesError> {
        let (bytes, written_in, unmappable) = self.name_encoding.encode(text);
        // An encoding that is only decoded (UTF-16) is written as UTF-8 by `encode`.
        if unmappable || written_in != self.name_encoding {
            return Err(FilesError::NotInNameEncoding {
                name: text.to_owned(),
                encoding: self.name_encoding.name().to_owned(),
            });
        }
        Ok(bytes.into_owned())
    }

    /// Whether these files go by commands and SCP, the server having no SFTP or its file
    /// forcing SCP: then [`Files::missing`] says what cannot be done.
    pub fn without_sftp_subsystem(&self) -> bool {
        self.explorer.is_none()
    }

    /// What cannot be done on these files, and why: nothing with SFTP.
    pub fn missing(&self) -> &'static [Missing] {
        if self.explorer.is_none() {
            &[
                Missing::NamesNotUtf8,
                Missing::Times,
                Missing::OwnerNames,
                Missing::Resume,
            ]
        } else {
            &[]
        }
    }

    /// Which connection of the server's route the explorer is on: 1 when it shares the
    /// session's.
    pub fn connection_number(&self) -> u32 {
        self.number
    }

    /// The folder the explorer opens in (TERM-10, SSH-120): the server's `[session]
    /// start_directory` when it names a folder this account can open, else the home folder,
    /// saying which directory it could not open and why. `/` when the server gives no home. A
    /// container's files (SSH-97) start in its own `.`: the directory named is the host's.
    pub async fn start_folder(&self) -> StartFolder {
        let home = self
            .real_path(&RemotePath::from("."))
            .await
            .unwrap_or_else(|_| RemotePath::from("/"));
        // The directory the connection's file names is its server's, never a container's.
        let written = match self.opener.inside {
            Some(_) => None,
            None => self.opener.connection.session.start_directory.clone(),
        };
        let Some(written) = written else {
            return StartFolder {
                path: home,
                not_opened: None,
            };
        };
        let found = match self
            .real_path(&crate::start_directory::path_of(&written))
            .await
        {
            Ok(path) => match self.stat(&path).await {
                Ok(meta) if meta.kind == EntryKind::Folder => Ok(path),
                Ok(_) => Err("it is not a folder".to_owned()),
                Err(error) => Err(error.to_string()),
            },
            Err(error) => Err(error.to_string()),
        };
        match found {
            Ok(path) => StartFolder {
                path,
                not_opened: None,
            },
            Err(why) => StartFolder {
                path: home,
                not_opened: Some(StartFolderNotOpened {
                    directory: written,
                    why,
                }),
            },
        }
    }

    /// Where `path` is and what it is (FILE-7, SSH-58): its absolute form as the server gives
    /// it (a relative path is taken from the home folder, `.` is the home folder), and its kind,
    /// a link followed. A path that does not exist is [`FilesError::NoSuchFile`]. What the
    /// explorer opens for a path the person selected in a terminal or pasted: it is only ever a
    /// path given to the file client, never part of a command line but as ADR-022 quotes one.
    pub async fn locate(&self, path: &RemotePath) -> Result<Located, FilesError> {
        let absolute = match self.real_path(path).await {
            Ok(absolute) => absolute,
            // BusyBox's `readlink -f` (a server without SFTP) fails without a word when a folder
            // before the last part is missing: whether the path is there says which it was.
            Err(error) => {
                return Err(match self.lstat(path).await {
                    Err(missing @ FilesError::NoSuchFile { .. }) => missing,
                    Ok(_) | Err(_) => error,
                });
            }
        };
        let meta = self.stat(&absolute).await?;
        Ok(Located {
            path: absolute,
            kind: meta.kind,
        })
    }

    fn raw(&self) -> Result<Arc<RawSftpSession>, FilesError> {
        Ok(self.explorer()?.raw.clone())
    }

    /// The explorer's channel now.
    fn explorer(&self) -> Result<Arc<Explorer>, FilesError> {
        let explorer = self
            .explorer
            .as_ref()
            .ok_or_else(|| FilesError::NoSftp("the server has no SFTP subsystem".into()))?;
        Ok(explorer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone())
    }

    /// Replaces the explorer's channel after a request timed out: the server may be stuck on
    /// it, and every later request would wait too.
    async fn replace(&self) {
        let Ok(route) = self.opener.route() else {
            return;
        };
        if let Some(current) = &self.explorer
            && let Ok(channel) = self.opener.channel(route, self.opener.asker).await
            && let Ok((explorer, _)) = start(channel).await
        {
            *current
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(explorer);
        }
    }

    /// `error` for `path`, replacing the channel first when it timed out. When the channel
    /// stopped, says whether the connection was lost or only the channel closed.
    async fn failed(&self, path: &RemotePath, error: SftpError) -> FilesError {
        if matches!(error, SftpError::Timeout) {
            self.replace().await;
        }
        match self.explorer() {
            Ok(explorer) => explorer.ended.sftp(path, error).await,
            Err(_) => failure(path, error),
        }
    }

    /// Lists the folder `path` in batches, as the server sends them, without `.` and `..`; the
    /// first batch arrives before the rest is asked for. Entries are not followed (a link is a
    /// link) and nothing is opened but the folder.
    pub fn list(&self, path: &RemotePath) -> Listing {
        let (sender, receiver) = mpsc::channel(8);
        let path = path.clone();
        let (raw, ended) = match self.explorer() {
            Ok(explorer) => (explorer.raw.clone(), explorer.ended.clone()),
            Err(_) => {
                // No SFTP: one batch, from a command.
                let command = self
                    .needs("stat")
                    .and_then(|()| Script::new(LIST).path(&path))
                    .map(|script| self.opener.command(&script, false));
                let opener = self.opener.clone_handle();
                tokio::spawn(async move {
                    let result = match command {
                        Ok(command) => match run_on(&opener, &command, Effect::Reads).await {
                            Ok((0, out, _, _)) => Ok(parse_listing(&out)),
                            Ok((_, _, err, _)) => Err(shell_failure(&path, &err)),
                            Err(error) => Err(error),
                        },
                        Err(error) => Err(error),
                    };
                    let _ = sender.send(result).await;
                });
                return receiver;
            }
        };
        tokio::spawn(async move {
            let handle = match raw.opendir(path.as_bytes()).await {
                Ok(handle) => handle.handle,
                Err(error) => {
                    let _ = sender.send(Err(ended.sftp(&path, error).await)).await;
                    return;
                }
            };
            loop {
                match raw.readdir(handle.clone()).await {
                    Ok(name) => {
                        let batch = directory_entries(name).collect();
                        if sender.send(Ok(batch)).await.is_err() {
                            // Whoever listed stopped reading.
                            break;
                        }
                    }
                    Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => {
                        break;
                    }
                    Err(error) => {
                        let _ = sender.send(Err(ended.sftp(&path, error).await)).await;
                        break;
                    }
                }
            }
            let _ = raw.close(handle).await;
        });
        receiver
    }

    /// Every entry of the folder `path`, once the whole listing arrived.
    pub async fn list_all(&self, path: &RemotePath) -> Result<Vec<Entry>, FilesError> {
        let mut listing = self.list(path);
        let mut entries = Vec::new();
        while let Some(batch) = listing.recv().await {
            entries.extend(batch?);
        }
        Ok(entries)
    }

    /// [`Files::list_all`] for a comparison: an error unless every entry of the folder was read.
    pub(crate) async fn list_whole(&self, path: &RemotePath) -> Result<Vec<Entry>, FilesError> {
        if self.explorer.is_some() {
            return self.list_all(path).await;
        }
        self.needs("stat")?;
        let out = self
            .run_checked(path, &Script::new(LIST_WHOLE).path(path)?, Effect::Reads)
            .await?;
        parse_whole_listing(&out).ok_or_else(|| FilesError::Failed {
            path: path.display(),
            message: "the server's listing of the folder is not whole".into(),
        })
    }

    /// What `path` is, following a link.
    pub async fn stat(&self, path: &RemotePath) -> Result<Metadata, FilesError> {
        if self.explorer.is_none() {
            return self.shell_stat(path, true).await;
        }
        match self.raw()?.stat(path.as_bytes()).await {
            Ok(attrs) => Ok(Metadata::of(&attrs.attrs)),
            Err(error) => Err(self.failed(path, error).await),
        }
    }

    /// What `path` is itself: a link is a link.
    pub async fn lstat(&self, path: &RemotePath) -> Result<Metadata, FilesError> {
        if self.explorer.is_none() {
            return self.shell_stat(path, false).await;
        }
        match self.raw()?.lstat(path.as_bytes()).await {
            Ok(attrs) => Ok(Metadata::of(&attrs.attrs)),
            Err(error) => Err(self.failed(path, error).await),
        }
    }

    /// The absolute form of `path` (`.` is the home folder).
    pub async fn real_path(&self, path: &RemotePath) -> Result<RemotePath, FilesError> {
        if self.explorer.is_none() {
            self.needs("readlink")?;
            return self.path_of(path, REAL_PATH).await;
        }
        match self.raw()?.realpath(path.as_bytes()).await {
            Ok(name) => name
                .files
                .into_iter()
                .next()
                .map(|file| RemotePath(file.filename.into_bytes()))
                .ok_or_else(|| FilesError::Failed {
                    path: path.display(),
                    message: "the server gave no path".into(),
                }),
            Err(error) => Err(self.failed(path, error).await),
        }
    }

    pub async fn make_folder(&self, path: &RemotePath) -> Result<(), FilesError> {
        if self.explorer.is_none() {
            self.needs("mkdir")?;
            return self.run_on_path(path, MAKE_FOLDER).await;
        }
        match self
            .raw()?
            .mkdir(path.as_bytes(), FileAttributes::default())
            .await
        {
            Ok(_) => Ok(()),
            Err(error) => Err(self.failed(path, error).await),
        }
    }

    pub async fn remove_file(&self, path: &RemotePath) -> Result<(), FilesError> {
        if self.explorer.is_none() {
            self.needs("rm")?;
            return self.run_on_path(path, REMOVE_FILE).await;
        }
        match self.raw()?.remove(path.as_bytes()).await {
            Ok(_) => Ok(()),
            Err(error) => Err(self.failed(path, error).await),
        }
    }

    /// Removes an empty folder.
    pub async fn remove_folder(&self, path: &RemotePath) -> Result<(), FilesError> {
        if self.explorer.is_none() {
            self.needs("rmdir")?;
            return self.run_on_path(path, REMOVE_FOLDER).await;
        }
        match self.raw()?.rmdir(path.as_bytes()).await {
            Ok(_) => Ok(()),
            Err(error) => Err(self.failed(path, error).await),
        }
    }

    /// Removes `path` and, if it is a folder, everything in it: the server refuses a folder
    /// that is not empty, so the tree is walked. A link is removed, never followed.
    pub async fn remove_tree(&self, path: &RemotePath) -> Result<(), FilesError> {
        let _going = self.starts.start(|id| Work::Change(Change::Deletion, id))?;
        if self.explorer.is_none() {
            self.needs("rm")?;
            return self.run_on_path(path, REMOVE_TREE).await;
        }
        if self.lstat(path).await?.kind != EntryKind::Folder {
            return self.remove_file(path).await;
        }
        // Folders to empty, and the ones emptied, deepest last.
        let mut pending = vec![path.clone()];
        let mut folders = Vec::new();
        while let Some(folder) = pending.pop() {
            for entry in self.list_all(&folder).await? {
                let child = folder.join(&entry.name);
                if entry.metadata.kind == EntryKind::Folder {
                    pending.push(child);
                } else {
                    self.remove_file(&child).await?;
                }
            }
            folders.push(folder);
        }
        for folder in folders.iter().rev() {
            self.remove_folder(folder).await?;
        }
        Ok(())
    }

    /// Renames `from` to `to`. With `replace`, an existing `to` is replaced (where the server
    /// offers `posix-rename`); without it, an existing `to` is an error, as SFTP has it.
    pub async fn rename(
        &self,
        from: &RemotePath,
        to: &RemotePath,
        replace: bool,
    ) -> Result<(), FilesError> {
        if self.explorer.is_none() {
            // Without replace, an existing `to` is an error, as with SFTP.
            self.needs("mv")?;
            let body = if replace {
                MOVE_REPLACING
            } else {
                MOVE_KEEPING
            };
            let script = Script::new(body).path(from)?.path(to)?;
            return match self.run(&script, Effect::Changes(from)).await? {
                (0, _, _, _) => Ok(()),
                (EXISTS, _, _, _) if !replace => Err(FilesError::Failed {
                    path: to.display(),
                    message: "it exists already".into(),
                }),
                (_, _, err, _) => Err(shell_failure(from, &err)),
            };
        }
        let raw = self.raw()?;
        let renamed = if replace && self.features.posix_rename {
            raw.posix_rename(from.as_bytes(), to.as_bytes()).await
        } else {
            raw.rename(from.as_bytes(), to.as_bytes()).await
        };
        match renamed {
            Ok(_) => Ok(()),
            Err(error) => Err(self.failed(from, error).await),
        }
    }

    /// Sets the permission bits of `path` (setuid, setgid and sticky included).
    pub async fn set_permissions(&self, path: &RemotePath, mode: u32) -> Result<(), FilesError> {
        if self.explorer.is_none() {
            self.needs("chmod")?;
            let script = Script::new(CHANGE_MODE).number(mode & 0o7777).path(path)?;
            return self.change(path, &script).await;
        }
        let attrs = FileAttributes {
            permissions: Some(mode & 0o7777),
            ..FileAttributes::empty()
        };
        match self.raw()?.setstat(path.as_bytes(), attrs).await {
            Ok(_) => Ok(()),
            Err(error) => Err(self.failed(path, error).await),
        }
    }

    /// Sets when `path` was last modified and accessed, in whole seconds.
    pub async fn set_times(
        &self,
        path: &RemotePath,
        modified: u32,
        accessed: u32,
    ) -> Result<(), FilesError> {
        if self.explorer.is_none() {
            return Err(missing(path, Missing::Times));
        }
        let attrs = FileAttributes {
            mtime: Some(modified),
            atime: Some(accessed),
            ..FileAttributes::empty()
        };
        match self.raw()?.setstat(path.as_bytes(), attrs).await {
            Ok(_) => Ok(()),
            Err(error) => Err(self.failed(path, error).await),
        }
    }

    /// Where the link `path` points, as written in it.
    pub async fn read_link(&self, path: &RemotePath) -> Result<RemotePath, FilesError> {
        if self.explorer.is_none() {
            self.needs("readlink")?;
            return self.path_of(path, READ_LINK).await;
        }
        match self.raw()?.readlink(path.as_bytes()).await {
            Ok(name) => name
                .files
                .into_iter()
                .next()
                .map(|file| RemotePath(file.filename.into_bytes()))
                .ok_or_else(|| FilesError::Failed {
                    path: path.display(),
                    message: "the server gave no target".into(),
                }),
            Err(error) => Err(self.failed(path, error).await),
        }
    }

    /// Makes the symbolic link `link`, pointing to `target` (written as given).
    pub async fn make_symlink(
        &self,
        link: &RemotePath,
        target: &RemotePath,
    ) -> Result<(), FilesError> {
        if self.explorer.is_none() {
            self.needs("ln")?;
            let script = Script::new(MAKE_SYMLINK).path(target)?.path(link)?;
            return self.change(link, &script).await;
        }
        let raw = self.raw()?;
        // OpenSSH's server reads the request's arguments the other way round.
        let made = if self.features.openssh {
            raw.symlink(target.as_bytes(), link.as_bytes()).await
        } else {
            raw.symlink(link.as_bytes(), target.as_bytes()).await
        };
        match made {
            Ok(_) => Ok(()),
            Err(error) => Err(self.failed(link, error).await),
        }
    }

    /// Makes `link` a hard link to the file `existing`, where the server offers it.
    pub async fn make_hardlink(
        &self,
        existing: &RemotePath,
        link: &RemotePath,
    ) -> Result<(), FilesError> {
        if self.explorer.is_none() {
            self.needs("ln")?;
            let script = Script::new(MAKE_HARDLINK).path(existing)?.path(link)?;
            return self.change(link, &script).await;
        }
        if !self.features.hardlink {
            return Err(FilesError::Failed {
                path: link.display(),
                message: "the server does not make hard links".into(),
            });
        }
        match self
            .raw()?
            .hardlink(existing.as_bytes(), link.as_bytes())
            .await
        {
            Ok(_) => Ok(()),
            Err(error) => Err(self.failed(link, error).await),
        }
    }

    /// The names of the users and groups `uids` and `gids` are, as the server knows them
    /// (`users-groups-by-id@openssh.com`), asked once each. An id the server does not name is
    /// left out; a server without the extension names none. Ids may repeat (every entry of a
    /// folder names its owner): each distinct one is asked, at most [`OWNER_IDS_PER_REQUEST`]
    /// in a request, since a request longer than the server's packet limit closes the channel.
    pub async fn owner_names(
        &self,
        uids: &[u32],
        gids: &[u32],
    ) -> (HashMap<u32, String>, HashMap<u32, String>) {
        let (users_missing, groups_missing): (Vec<u32>, Vec<u32>) = {
            let names = self.names.lock().unwrap_or_else(|p| p.into_inner());
            let missing = |ids: &[u32], known: &HashMap<u32, String>| -> Vec<u32> {
                let distinct: std::collections::BTreeSet<u32> = ids
                    .iter()
                    .copied()
                    .filter(|id| !known.contains_key(id))
                    .collect();
                distinct.into_iter().collect()
            };
            (missing(uids, &names.users), missing(gids, &names.groups))
        };
        // Without SFTP there is no way to ask: the numbers stay as they are.
        if self.features.users_groups
            && let Ok(raw) = self.raw()
        {
            let mut users_left = users_missing.as_slice();
            let mut groups_left = groups_missing.as_slice();
            while !users_left.is_empty() || !groups_left.is_empty() {
                let (users_now, users_rest) =
                    users_left.split_at(users_left.len().min(OWNER_IDS_PER_REQUEST));
                let (groups_now, groups_rest) =
                    groups_left.split_at(groups_left.len().min(OWNER_IDS_PER_REQUEST));
                users_left = users_rest;
                groups_left = groups_rest;
                let request = users_groups_request(users_now, groups_now);
                let Ok(Packet::ExtendedReply(reply)) = raw
                    .extended("users-groups-by-id@openssh.com", request)
                    .await
                else {
                    break;
                };
                let Some((users, groups)) = users_groups_reply(&reply.data) else {
                    break;
                };
                let mut names = self.names.lock().unwrap_or_else(|p| p.into_inner());
                for (id, name) in users_now.iter().zip(users) {
                    if !name.is_empty() {
                        names.users.insert(*id, name);
                    }
                }
                for (id, name) in groups_now.iter().zip(groups) {
                    if !name.is_empty() {
                        names.groups.insert(*id, name);
                    }
                }
            }
        }
        let names = self.names.lock().unwrap_or_else(|p| p.into_inner());
        let pick = |ids: &[u32], known: &HashMap<u32, String>| {
            ids.iter()
                .filter_map(|id| known.get(id).map(|name| (*id, name.clone())))
                .collect()
        };
        (pick(uids, &names.users), pick(gids, &names.groups))
    }

    /// A transfer's own SFTP session, on a channel of its own: a listing in the explorer never
    /// waits behind its reads (ADR-010's evidence). Writes in flight are raised to 64 of
    /// russh-sftp's 32 KiB packets, as phase 0 found fast through hops; raising the packet size
    /// too (SSH-52 measured it) put 16 MB ahead of the shell's keys, which then echoed in 31 ms
    /// instead of 10.
    async fn transfer_session(&self, path: &RemotePath) -> Result<TransferSession, FilesError> {
        self.transfer_session_for(self.opener.asker, path).await
    }

    /// A transfer's session for the queue (SSH-52): asked as the app's work, so a full
    /// connection is a refusal (`FilesError::NoFreeSession`) and never a second login.
    pub(crate) async fn queued_transfer_session(
        &self,
        path: &RemotePath,
    ) -> Result<TransferSession, FilesError> {
        self.transfer_session_for(Asker::App, path).await
    }

    /// A transfer's session, for `path`. The server had SFTP when the explorer opened, so one
    /// that ends while it starts is said as any that ends under a transfer: what ended, and the
    /// path.
    async fn transfer_session_for(
        &self,
        asker: Asker,
        path: &RemotePath,
    ) -> Result<TransferSession, FilesError> {
        self.start_transfer_session(asker)
            .await
            .map_err(|error| match error {
                FilesError::StartLost { server } => FilesError::ConnectionLost {
                    path: path.display(),
                    server,
                },
                FilesError::StartClosed { server } => FilesError::ChannelClosed {
                    path: path.display(),
                    server,
                },
                error => error,
            })
    }

    async fn start_transfer_session(&self, asker: Asker) -> Result<TransferSession, FilesError> {
        let channel = self.opener.channel(self.opener.route()?, asker).await?;
        let config = SftpConfig {
            max_concurrent_writes: WRITES_IN_FLIGHT,
            request_timeout_secs: REQUEST_TIMEOUT_SECS,
            ..SftpConfig::default()
        };
        let (stream, starting) = KeepLease::new(channel);
        let sftp = match SftpSession::new_with_config(stream, config).await {
            Ok(sftp) => sftp,
            Err(error) => return Err(starting.failed(&error).await),
        };
        Ok(TransferSession {
            sftp,
            ended: starting.ended,
        })
    }

    /// Downloads the regular file `remote` to `local` (created or replaced), on a channel of
    /// its own. Anything that is not a regular file is refused before it is opened. Returns the
    /// bytes written.
    pub async fn download(&self, remote: &RemotePath, local: &Path) -> Result<u64, FilesError> {
        let kind = self.lstat(remote).await?.kind;
        if kind != EntryKind::File {
            return Err(FilesError::NotARegularFile {
                path: remote.display(),
                kind,
            });
        }
        if self.explorer.is_none() {
            let mut out = tokio::fs::File::create(local)
                .await
                .map_err(|error| local_error(local, &error))?;
            return self
                .scp_download(
                    self.opener.asker,
                    remote,
                    (local, &mut out),
                    &|_| {},
                    &|| false,
                )
                .await
                .map(|(bytes, _)| bytes);
        }
        let session = self.transfer_session(remote).await?;
        let mut file = match session
            .sftp
            .open_with_flags(remote.as_bytes(), OpenFlags::READ)
            .await
        {
            Ok(file) => file,
            Err(error) => return Err(session.sftp_failed(remote, error).await),
        };
        let mut out = tokio::fs::File::create(local)
            .await
            .map_err(|error| local_error(local, &error))?;
        let copied = match tokio::io::copy(&mut file, &mut out).await {
            Ok(copied) => copied,
            Err(error) => return Err(session.io_failed(remote, &error).await),
        };
        out.flush()
            .await
            .map_err(|error| local_error(local, &error))?;
        let _ = session.sftp.close().await;
        Ok(copied)
    }

    /// Uploads `local` to `remote`, on a channel of its own: written under a temporary name
    /// beside it and renamed over `remote` once complete, so a failed upload leaves no partial
    /// file under the final name. Returns the bytes written.
    pub async fn upload(&self, local: &Path, remote: &RemotePath) -> Result<u64, FilesError> {
        let mut input = tokio::fs::File::open(local)
            .await
            .map_err(|error| local_error(local, &error))?;
        if self.explorer.is_none() {
            let staged = self
                .scp_stage(self.opener.asker, (local, input), remote, &|_| {}, &|| {
                    false
                })
                .await?;
            // `None` is an upload that was stopped, and nothing stops this one.
            let Some((stage, bytes)) = staged else {
                return Ok(0);
            };
            if let Err(error) = stage.publish(self, remote, true, None).await {
                stage.discard(self).await;
                return Err(error);
            }
            return Ok(bytes);
        }
        let source = Source::of(&input, local).await?;
        let session = self.transfer_session(remote).await?;
        let (stage, mut file) = SftpUpload::create(self, &session, remote, source).await?;
        let written = async {
            let copied = match tokio::io::copy(&mut input, &mut file).await {
                Ok(copied) => copied,
                Err(error) => return Err(session.write_failed(&mut file, remote, &error).await),
            };
            if let Err(error) = file.shutdown().await {
                return Err(session.write_failed(&mut file, remote, &error).await);
            }
            stage.publish(self, remote, true, None, copied).await?;
            Ok::<u64, FilesError>(copied)
        }
        .await;
        drop(file);
        let _ = session.sftp.close().await;
        if written.is_err() {
            stage.cleanup(self).await;
        }
        written
    }
}

pub(crate) fn local_error(path: &Path, error: &std::io::Error) -> FilesError {
    FilesError::Local {
        path: path.display().to_string(),
        message: error.to_string(),
    }
}

/// A transfer's SFTP session, on a channel of its own, and what tells, once it stopped, whether
/// its connection went with it.
pub(crate) struct TransferSession {
    pub(crate) sftp: SftpSession,
    ended: Ended,
}

impl TransferSession {
    /// `error` of a request about `path`: when the session stopped, whether the connection to
    /// the server was lost or the server closed the channel.
    pub(crate) async fn sftp_failed(&self, path: &RemotePath, error: SftpError) -> FilesError {
        self.ended.sftp(path, error).await
    }

    /// `error` of reading or writing the file `path`, told apart the same way.
    pub(crate) async fn io_failed(&self, path: &RemotePath, error: &std::io::Error) -> FilesError {
        self.ended.io(path, error).await
    }

    /// `error` of writing the upload's `file` at `path`, once nothing of it is in flight any
    /// more ([`abandon`]): only then may the upload be reported failed, resumed or started over.
    pub(crate) async fn write_failed(
        &self,
        file: &mut SftpFile,
        path: &RemotePath,
        error: &std::io::Error,
    ) -> FilesError {
        abandon(file).await;
        self.io_failed(path, error).await
    }
}

/// Lets go of an upload's file whose write, flush or close failed: waits until every write
/// still in flight is answered, whatever it answers, and the handle is closed. Writes are
/// pipelined, so a failed write is answered while those sent after it are still on their way,
/// and the server applies them after the failure is known. Dropped without this, the file would
/// still be written after its upload was reported failed: a staging folder found changed and
/// left as it is would still get them, and a resumed upload's checks would race them.
async fn abandon(file: &mut SftpFile) {
    // Each failed try gives up one write's answer; once none is left the handle is closed,
    // or the session is gone and closing fails every time.
    for _ in 0..=WRITES_IN_FLIGHT {
        if file.shutdown().await.is_ok() {
            return;
        }
    }
}

/// Why SFTP did not start for an explorer.
enum NotStarted {
    /// The server may have no SFTP, for this reason: it refused the subsystem, closed the
    /// channel instead of answering, or agreed and has no program for it.
    WithoutSftp(String),
    /// Anything else, which says nothing of whether the server has it.
    Failed(FilesError),
}

/// Opens a channel of `opener` and starts an explorer on it: which connection of the route it
/// is on, the explorer and what the server offers.
async fn explore(
    opener: &Opener,
    route: RouteToOpen,
) -> Result<(u32, Explorer, russh_sftp::protocol::Version), NotStarted> {
    let channel = match opener.channel(route, opener.asker).await {
        Ok(channel) => channel,
        Err(FilesError::NoSftp(why)) => return Err(NotStarted::WithoutSftp(why)),
        // Some servers without SFTP close the channel instead of answering (Cisco's IOS XE):
        // on a connection still up it counts as a refusal. A channel that ended for another
        // reason just then cannot be told from it.
        Err(closed @ FilesError::StartClosed { .. }) => {
            return Err(NotStarted::WithoutSftp(closed.to_string()));
        }
        Err(error) => return Err(NotStarted::Failed(error)),
    };
    let number = channel.number;
    let (explorer, version) = start(channel).await?;
    Ok((number, explorer, version))
}

/// Starts SFTP on `channel`: its raw session, with the request timeout set.
async fn start(channel: Channel) -> Result<(Explorer, russh_sftp::protocol::Version), NotStarted> {
    let config = SftpConfig {
        request_timeout_secs: REQUEST_TIMEOUT_SECS,
        ..SftpConfig::default()
    };
    let (stream, starting) = KeepLease::new(channel);
    let raw = RawSftpSession::new_with_config(stream, config);
    let version = match raw.init().await {
        Ok(version) => version,
        Err(error) => return Err(starting.explorer_failed(&error).await),
    };
    Ok((
        Explorer {
            raw: Arc::new(raw),
            ended: starting.ended,
        },
        version,
    ))
}

/// What says why SFTP did not start on a channel.
struct Starting {
    ended: Ended,
    program: Option<ProgramEnd>,
    /// [`KeepLease::closed`].
    closed: Arc<AtomicBool>,
}

impl Starting {
    /// [`Starting::failed`] for a server's first SFTP session. Only here does a missing program
    /// mean a server without SFTP: a later session is of a server that had it.
    async fn explorer_failed(mut self, error: &SftpError) -> NotStarted {
        if session_stopped(error)
            && self.closed.load(Ordering::SeqCst)
            && let Some(program) = self.program.take()
            && let Ok(Some(NOT_FOUND)) =
                tokio::time::timeout(STATUS_ARRIVES, program.exit_status()).await
        {
            return NotStarted::WithoutSftp(format!(
                "it accepts SFTP and has no program for it (exit status {NOT_FOUND})"
            ));
        }
        NotStarted::Failed(self.failed(error).await)
    }

    /// `error` of the SFTP session's first exchange. A session stops when its channel ends, and
    /// also when what arrives is not SFTP (a greeting printed by the account's startup files),
    /// which `russh-sftp` says in the same words.
    async fn failed(&self, error: &SftpError) -> FilesError {
        if !session_stopped(error) {
            FilesError::NoSftp(error.to_string())
        } else if self.closed.load(Ordering::SeqCst) {
            self.ended.while_starting().await
        } else {
            FilesError::NoSftp("what it answered is not SFTP".into())
        }
    }
}

/// A transfer channel's stream that holds its session's lease as long as the SFTP session
/// reads and writes it.
struct KeepLease {
    channel: Channel,
    /// Set once the channel's stream ended or failed, before the SFTP session is told.
    closed: Arc<AtomicBool>,
}

impl KeepLease {
    fn new(mut channel: Channel) -> (Self, Starting) {
        let closed = Arc::new(AtomicBool::new(false));
        let starting = Starting {
            ended: channel.ended.clone(),
            program: channel.program.take(),
            closed: closed.clone(),
        };
        (Self { channel, closed }, starting)
    }

    /// `polled`, noting a failure as the stream's end.
    fn noting<T>(
        &self,
        polled: std::task::Poll<std::io::Result<T>>,
    ) -> std::task::Poll<std::io::Result<T>> {
        if matches!(polled, std::task::Poll::Ready(Err(_))) {
            self.note_end();
        }
        polled
    }

    /// The stream ended, and not from here. The connection is held until it is known whether it
    /// went too, whoever asks and whenever: released with this channel, its last one, it would be
    /// closed from here, and its loss never seen.
    fn note_end(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let (ended, lease) = (self.channel.ended.clone(), self.channel.lease.clone());
        tokio::spawn(async move {
            ended.connection_lost().await;
            drop(lease);
        });
    }
}

impl tokio::io::AsyncRead for KeepLease {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let (before, room) = (buf.filled().len(), buf.remaining());
        let polled = std::pin::Pin::new(&mut self.channel.stream).poll_read(cx, buf);
        // Nothing read where there was room: the stream's end.
        if polled.is_ready() && room > 0 && buf.filled().len() == before {
            self.note_end();
        }
        self.noting(polled)
    }
}

impl tokio::io::AsyncWrite for KeepLease {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let polled = std::pin::Pin::new(&mut self.channel.stream).poll_write(cx, buf);
        self.noting(polled)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let polled = std::pin::Pin::new(&mut self.channel.stream).poll_flush(cx);
        self.noting(polled)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.channel.stream).poll_shutdown(cx)
    }
}

/// `users-groups-by-id@openssh.com`'s request: a string of the uids, a string of the gids,
/// each a run of 32-bit numbers.
fn users_groups_request(uids: &[u32], gids: &[u32]) -> Vec<u8> {
    let mut data = Vec::new();
    for ids in [uids, gids] {
        let len = u32::try_from(ids.len() * 4).unwrap_or(u32::MAX);
        data.extend_from_slice(&len.to_be_bytes());
        for id in ids {
            data.extend_from_slice(&id.to_be_bytes());
        }
    }
    data
}

/// Its reply: a string holding the user names, then one holding the group names, each a run
/// of strings (empty for an id the server does not know).
fn users_groups_reply(data: &[u8]) -> Option<(Vec<String>, Vec<String>)> {
    fn string(data: &[u8]) -> Option<(&[u8], &[u8])> {
        let len = usize::try_from(u32::from_be_bytes(data.get(..4)?.try_into().ok()?)).ok()?;
        let rest = data.get(4..)?;
        Some((rest.get(..len)?, rest.get(len..)?))
    }
    fn names(mut data: &[u8]) -> Option<Vec<String>> {
        let mut names = Vec::new();
        while !data.is_empty() {
            let (name, rest) = string(data)?;
            names.push(String::from_utf8_lossy(name).into_owned());
            data = rest;
        }
        Some(names)
    }
    let (users, rest) = string(data)?;
    let (groups, _) = string(rest)?;
    Some((names(users)?, names(groups)?))
}

/// What cannot be done on a server without SFTP (SSH-57), where files go by commands and SCP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// A name that is not UTF-8 cannot be written in a command.
    NamesNotUtf8,
    /// Setting when a file was modified.
    Times,
    /// The names of owners and groups (their numbers are listed).
    OwnerNames,
    /// SCP sends a file whole: a transfer starts again from the beginning.
    Resume,
}

fn missing(path: &RemotePath, what: Missing) -> FilesError {
    let why = match what {
        Missing::NamesNotUtf8 => "a name that is not UTF-8 needs SFTP, which this server has not",
        Missing::Times => "setting a file's times needs SFTP, which this server has not",
        Missing::OwnerNames => "owner names need SFTP, which this server has not",
        Missing::Resume => "SCP sends a file whole: it cannot continue a transfer",
    };
    FilesError::Failed {
        path: path.display(),
        message: why.into(),
    }
}

/// What tells a POSIX shell from the others, sent before any quoted path or script (ADR-022):
/// a fixed command with nothing of the person's in it, holding what shells read differently
/// inside single quotes. A backslash before a quote (`fish` ends the word there, and what
/// follows runs), the `'\''` that stands for a quote, and a `!` (`csh` and `tcsh` replace it
/// with other words of the command).
pub(crate) const SHELL_PROBE: &str = r"printf %s 'a\'\''b!c'";

/// What a POSIX shell answers to [`SHELL_PROBE`].
const SHELL_PROBE_ANSWER: &[u8] = br"a\'b!c";

/// Whether the shell that answered [`SHELL_PROBE`] with `status` and `out` reads a quoted path
/// as [`quote`] writes it. Any other answer, or none: nothing with a path is sent to it.
pub(crate) fn reads_quotes_as_posix(status: u32, out: &[u8]) -> bool {
    status == 0 && out == SHELL_PROBE_ANSWER
}

/// `path` as one word of a POSIX shell's command line: in single quotes, a quote written as
/// `'\''`. Only UTF-8 with no NUL can be written; nothing in it is ever run. Sent only to a
/// shell that answered [`SHELL_PROBE`] as a POSIX shell does.
pub(crate) fn quote(path: &RemotePath) -> Result<String, FilesError> {
    let text =
        std::str::from_utf8(path.as_bytes()).map_err(|_| missing(path, Missing::NamesNotUtf8))?;
    if text.contains('\0') {
        return Err(missing(path, Missing::NamesNotUtf8));
    }
    Ok(format!("'{}'", text.replace('\'', "'\\''")))
}

/// A command of files reached by commands (SSH-57, SSH-97): a fixed script of POSIX `sh`, one
/// of the constants below, and its arguments, `"$1"`, `"$2"`… in the script, each a path
/// quoted by [`quote`] or a number the core wrote. [`Opener::command`] writes it for the
/// server's login shell or for a container's `sh`, as ADR-022 says.
struct Script {
    body: &'static str,
    args: Vec<String>,
}

impl Script {
    fn new(body: &'static str) -> Script {
        Script {
            body,
            args: Vec::new(),
        }
    }

    /// `path` as the next argument: one single-quoted word.
    fn path(mut self, path: &RemotePath) -> Result<Script, FilesError> {
        self.args.push(quote(path)?);
        Ok(self)
    }

    /// A permission mode as the next argument, written in octal by the core from a number.
    fn number(mut self, mode: u32) -> Script {
        self.args.push(format!("{mode:o}"));
        self
    }

    /// Seconds since 1970 as the next argument, in decimal.
    fn seconds(mut self, seconds: u32) -> Script {
        self.args.push(seconds.to_string());
        self
    }
}

// The scripts of files reached by commands. Each is a constant with no single quote, no
// backslash and no `!` (a test checks it), so it can stand between single quotes and every
// shell reads it alike (ADR-022, part 1); what it works on comes as its arguments.

/// Lists the folder `$1`: each entry's `stat`, not followed, one line each: hex mode, size,
/// modified, accessed, uid, gid, name.
const LIST: &str = "cd -- \"$1\" && for f in .* *; do case $f in .|..) continue;; esac; \
     [ -e \"$f\" ] || [ -L \"$f\" ] || continue; stat -c \"%f %s %Y %X %u %g %n\" -- \"$f\"; done";
/// [`LIST`] for a comparison, which must never take a folder it could not read whole for one
/// with fewer entries: it fails when the folder cannot be read or an entry cannot be asked
/// about, and ends with a line `/ <how many>`, which no entry can be.
const LIST_WHOLE: &str = "cd -- \"$1\" && [ -r . ] && n=0 && for f in .* *; do case $f in .|..) continue;; esac; \
     [ -e \"$f\" ] || [ -L \"$f\" ] || continue; stat -c \"%f %s %Y %X %u %g %n\" -- \"$f\" || exit 1; \
     n=$((n+1)); done && echo \"/ $n\"";
const STAT: &str = "stat -c \"%f %s %Y %X %u %g\" -- \"$1\"";
const STAT_FOLLOWED: &str = "stat -L -c \"%f %s %Y %X %u %g\" -- \"$1\"";
const REAL_PATH: &str = "readlink -f -- \"$1\"";
const READ_LINK: &str = "readlink -- \"$1\"";
const MAKE_FOLDER: &str = "mkdir -- \"$1\"";
const REMOVE_FILE: &str = "rm -- \"$1\"";
const REMOVE_FOLDER: &str = "rmdir -- \"$1\"";
const REMOVE_TREE: &str = "rm -rf -- \"$1\"";
const MOVE_REPLACING: &str = "mv -f -- \"$1\" \"$2\"";
/// Refuses, with [`EXISTS`], when `$2` is there: `mv` would move `$1` into a folder `$2`.
const MOVE_KEEPING: &str =
    "if [ -e \"$2\" ] || [ -L \"$2\" ]; then exit 17; fi; mv -n -- \"$1\" \"$2\"";
/// The exit status of [`MOVE_KEEPING`] when what it would move onto is there.
const EXISTS: u32 = 17;
/// `$1` the mode, `$2` the path.
const CHANGE_MODE: &str = "chmod \"$1\" -- \"$2\"";
/// `$1` the target, `$2` the link.
const MAKE_SYMLINK: &str = "ln -s -- \"$1\" \"$2\"";
/// `$1` the existing file, `$2` the link.
const MAKE_HARDLINK: &str = "ln -- \"$1\" \"$2\"";

fn directory_entries(name: russh_sftp::protocol::Name) -> impl Iterator<Item = Entry> {
    name.files
        .into_iter()
        .filter(|file| {
            let name = file.filename.as_bytes();
            name != b"." && name != b".."
        })
        .map(|file| Entry {
            metadata: Metadata::of(&file.attrs),
            name: file.filename.into_bytes(),
        })
}

/// Every script, for the test that checks what they hold.
#[cfg(test)]
const SCRIPTS: [&str; 20] = [
    LIST,
    LIST_WHOLE,
    STAT,
    STAT_FOLLOWED,
    REAL_PATH,
    READ_LINK,
    MAKE_FOLDER,
    REMOVE_FILE,
    REMOVE_FOLDER,
    REMOVE_TREE,
    MOVE_REPLACING,
    MOVE_KEEPING,
    CHANGE_MODE,
    MAKE_SYMLINK,
    MAKE_HARDLINK,
    upload::MAKE_PRIVATE,
    upload::SCP_IN_PRIVATE,
    upload::PUBLISH_PRIVATE,
    upload::PUBLISH_KEEPING,
    upload::REMOVE_PAYLOAD,
];

/// One line of `stat -c '%f %s %Y %X %u %g …'`: the metadata, and what follows (the name).
fn parse_stat(line: &[u8]) -> Option<(Metadata, Vec<u8>)> {
    let mut rest = line;
    let mut fields = Vec::new();
    for _ in 0..6 {
        let space = rest
            .iter()
            .position(|byte| *byte == b' ')
            .unwrap_or(rest.len());
        fields.push(std::str::from_utf8(&rest[..space]).ok()?.to_owned());
        rest = rest.get(space + 1..).unwrap_or_default();
    }
    let mode = u32::from_str_radix(&fields[0], 16).ok()?;
    let metadata = Metadata {
        kind: EntryKind::of(Some(mode)),
        size: fields[1].parse().ok(),
        permissions: Some(mode & 0o7777),
        uid: fields[4].parse().ok(),
        gid: fields[5].parse().ok(),
        modified: fields[2].parse().ok(),
        accessed: fields[3].parse().ok(),
    };
    Some((metadata, rest.to_vec()))
}

fn parse_listing(out: &[u8]) -> Vec<Entry> {
    out.split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .filter_map(parse_stat)
        .map(|(metadata, name)| Entry { name, metadata })
        .collect()
}

/// What [`LIST_WHOLE`] gave, when it is whole: every line is an entry, and as many as the last
/// one counts. A name with a line break makes one line more, so its folder is not whole.
fn parse_whole_listing(out: &[u8]) -> Option<Vec<Entry>> {
    let lines = out.strip_suffix(b"\n")?;
    let (entries, last) = match lines.iter().rposition(|byte| *byte == b'\n') {
        Some(at) => (&lines[..=at], &lines[at + 1..]),
        None => (&lines[..0], lines),
    };
    let count: usize = std::str::from_utf8(last.strip_prefix(b"/ ")?)
        .ok()?
        .parse()
        .ok()?;
    let parsed = parse_listing(entries);
    let lines = entries.iter().filter(|byte| **byte == b'\n').count();
    (parsed.len() == count && lines == count).then_some(parsed)
}

impl FilesError {
    /// Whether it is of the server's connection, or of its files as a whole, rather than of
    /// the one file or folder it was asked about: what works through many stops here.
    pub(crate) fn ends_the_work(&self) -> bool {
        match self {
            FilesError::NotSsh
            | FilesError::Unavailable(_)
            | FilesError::Unresolved(_)
            | FilesError::NeedsPerson { .. }
            | FilesError::NoFreeSession(_)
            | FilesError::NoSftp(_)
            | FilesError::TimedOut { .. }
            | FilesError::MayHaveRun { .. }
            | FilesError::ConnectionLost { .. }
            | FilesError::ChannelClosed { .. }
            | FilesError::StartLost { .. }
            | FilesError::StartClosed { .. }
            | FilesError::UnknownNameEncoding(_)
            | FilesError::UpdateInstalling(_)
            | FilesError::NoShellInContainer { .. }
            | FilesError::ContainerLacks { .. }
            | FilesError::StartupFileNotLogin { .. } => true,
            FilesError::NoSuchFile { .. }
            | FilesError::PermissionDenied { .. }
            | FilesError::Failed { .. }
            | FilesError::UploadNotProtected { .. }
            | FilesError::UnsafeName { .. }
            | FilesError::NotARegularFile { .. }
            | FilesError::Local { .. }
            | FilesError::NotInNameEncoding { .. } => false,
        }
    }
}

/// What a command's error output says, as the error SFTP would have given.
fn shell_failure(path: &RemotePath, stderr: &str) -> FilesError {
    let path_text = path.display();
    if stderr.contains("No such file") {
        FilesError::NoSuchFile { path: path_text }
    } else if stderr.contains("Permission denied") {
        FilesError::PermissionDenied { path: path_text }
    } else {
        FilesError::Failed {
            path: path_text,
            message: stderr.trim().to_owned(),
        }
    }
}

/// Runs `command` on a channel of its own: its exit status, output, error output, and which
/// connection of the route it ran on.
async fn run_on(
    opener: &Opener,
    command: &str,
    effect: Effect<'_>,
) -> Result<(u32, Vec<u8>, String, u32), FilesError> {
    let opened = opener.session(opener.route()?, opener.asker).await?;
    let mut channel = opened.channel;
    let (status, out, err) = answer_to(&mut channel, command, effect).await?;
    drop(channel);
    drop(opened.lease);
    Ok((
        status,
        out,
        String::from_utf8_lossy(&err).into_owned(),
        opened.number,
    ))
}

/// What a command does on the server: how long it is waited for, and what is said when the
/// server does not answer (SSH-341). The start of each has the server's `connect_timeout`.
#[derive(Clone, Copy)]
pub(crate) enum Effect<'a> {
    /// It only reads, and is short by nature: its silence has the same limit.
    ReadsShort,
    /// It only reads, for as long as it takes: a slow one cannot be told from a stuck one.
    Reads,
    /// It changes this path: once asked for, it may have been done, and it is never cut.
    Changes(&'a RemotePath),
}

impl Effect<'_> {
    /// The error for a command that could not start, or was not answered.
    pub(crate) fn failed(self, error: &TransportError) -> FilesError {
        match self {
            Effect::Changes(path) if matches!(error, TransportError::Timeout { .. }) => {
                FilesError::MayHaveRun {
                    path: path.display(),
                }
            }
            Effect::Changes(_) | Effect::Reads | Effect::ReadsShort => {
                FilesError::Unavailable(crate::Unreached::transport(error))
            }
        }
    }
}

/// Runs `command` on `channel` to its end: what [`output_of`] gives.
async fn answer_to(
    channel: &mut spelaion_transport::SessionChannel,
    command: &str,
    effect: Effect<'_>,
) -> Result<(u32, Vec<u8>, Vec<u8>), FilesError> {
    channel
        .exec_answered(command)
        .await
        .map_err(|error| effect.failed(&error))?;
    output_of(channel, effect).await
}

/// What the command started on `channel` says until it ends: its exit status (255 when it gave
/// none), its output and its error output.
pub(crate) async fn output_of(
    channel: &mut spelaion_transport::SessionChannel,
    effect: Effect<'_>,
) -> Result<(u32, Vec<u8>, Vec<u8>), FilesError> {
    let (mut out, mut err, mut status) = (Vec::new(), Vec::new(), 255);
    loop {
        let event = match effect {
            Effect::ReadsShort => channel
                .next_answered()
                .await
                .map_err(|error| effect.failed(&error))?,
            Effect::Reads | Effect::Changes(_) => channel.next().await,
        };
        match event {
            Some(spelaion_transport::ChannelEvent::Data(bytes)) => out.extend(bytes),
            Some(spelaion_transport::ChannelEvent::Stderr(bytes)) => err.extend(bytes),
            Some(spelaion_transport::ChannelEvent::ExitStatus(code)) => status = code,
            Some(
                spelaion_transport::ChannelEvent::Eof
                | spelaion_transport::ChannelEvent::ExitSignal { .. },
            ) => {}
            None => return Ok((status, out, err)),
        }
    }
}

impl Opener {
    /// Another handle to the same route, for a task of its own (files without SFTP only: no
    /// `sudo` password is copied).
    fn clone_handle(&self) -> Opener {
        Opener {
            routes: self.routes.clone(),
            connection: self.connection.clone(),
            interaction: self.interaction.clone(),
            how: How::Subsystem,
            asker: self.asker,
            inside: self.inside.clone(),
            before: self.before.clone(),
        }
    }

    /// The command line that runs `script` where these files are, as ADR-022 builds one:
    /// - on the server: `set -- <args>; <script>`, the arguments as single-quoted words after
    ///   `--`, for its login shell, which answered [`SHELL_PROBE`] as a POSIX shell does;
    /// - in a container: `<engine> exec [-i] <name> sh -c '<script>' sh <args>`, the engine a
    ///   fixed program, the name checked ([`crate::containers::container_name`]) and written
    ///   bare, the script a constant between single quotes, and the arguments single-quoted
    ///   words that the login shell hands to the container's `sh` as `$1`, `$2`…: neither the
    ///   engine (nothing after the container's name is its option) nor `sh` (nothing after
    ///   the script is its option) reads them as options, and no shell reads them again.
    ///   `input`: the script reads what the channel sends (`-i`).
    fn command(&self, script: &Script, input: bool) -> String {
        command_line(self.inside.as_ref(), script, input)
    }
}

/// [`Opener::command`], for files in `inside` or on the server.
fn command_line(inside: Option<&Inside>, script: &Script, input: bool) -> String {
    let args = script.args.join(" ");
    match inside {
        None if script.args.is_empty() => script.body.to_owned(),
        None => format!("set -- {args}; {}", script.body),
        Some(inside) => {
            let tail = if args.is_empty() {
                String::new()
            } else {
                format!(" {args}")
            };
            format!(
                "{} sh -c '{}' sh{tail}",
                inside.exec_prefix(input),
                script.body
            )
        }
    }
}

/// Bytes read from a channel, for the SCP protocol: lines, single bytes and runs of content.
struct ScpReader {
    channel: spelaion_transport::SessionChannel,
    buffer: std::collections::VecDeque<u8>,
}

impl ScpReader {
    async fn fill(&mut self) -> Result<(), FilesError> {
        loop {
            match self.channel.next().await {
                Some(spelaion_transport::ChannelEvent::Data(bytes)) => {
                    self.buffer.extend(bytes);
                    return Ok(());
                }
                Some(spelaion_transport::ChannelEvent::Stderr(bytes)) => {
                    return Err(FilesError::Failed {
                        path: "scp".into(),
                        message: String::from_utf8_lossy(&bytes).trim().to_owned(),
                    });
                }
                Some(_) => {}
                None => {
                    return Err(FilesError::Failed {
                        path: "scp".into(),
                        message: "the server's scp ended".into(),
                    });
                }
            }
        }
    }

    async fn byte(&mut self) -> Result<u8, FilesError> {
        while self.buffer.is_empty() {
            self.fill().await?;
        }
        Ok(self.buffer.pop_front().unwrap_or_default())
    }

    async fn line(&mut self) -> Result<Vec<u8>, FilesError> {
        let mut line = Vec::new();
        loop {
            let byte = self.byte().await?;
            if byte == b'\n' {
                return Ok(line);
            }
            if line.len() >= 8192 {
                return Err(FilesError::Failed {
                    path: "scp".into(),
                    message: "the SCP control line is too long".into(),
                });
            }
            line.push(byte);
        }
    }

    async fn file_size(&mut self, remote: &RemotePath) -> Result<u64, FilesError> {
        // `C<mode> <size> <name>`, or an error.
        let header = loop {
            let first = self.byte().await?;
            match first {
                b'C' => break self.line().await?,
                1 | 2 => {
                    let message = self.line().await?;
                    return Err(shell_failure(remote, &String::from_utf8_lossy(&message)));
                }
                _ => {
                    let _ = self.line().await?;
                }
            }
        };
        let header = String::from_utf8_lossy(&header).into_owned();
        let size: u64 = header
            .split(' ')
            .nth(1)
            .and_then(|size| size.parse().ok())
            .ok_or_else(|| FilesError::Failed {
                path: remote.display(),
                message: format!("scp said {header:?}"),
            })?;
        Ok(size)
    }

    /// SCP's answer: 0 is yes; 1 or 2 is a message, then a line.
    async fn answer(&mut self, path: &RemotePath) -> Result<(), FilesError> {
        match self.byte().await? {
            0 => Ok(()),
            _ => {
                let message = self.line().await?;
                Err(shell_failure(path, &String::from_utf8_lossy(&message)))
            }
        }
    }
}

impl Files {
    /// Runs `script` on a channel of its own, as [`run_on`] does.
    async fn run(
        &self,
        script: &Script,
        effect: Effect<'_>,
    ) -> Result<(u32, Vec<u8>, String, u32), FilesError> {
        run_on(&self.opener, &self.opener.command(script, false), effect).await
    }

    /// Runs `script` and checks it succeeded: its output.
    async fn run_checked(
        &self,
        path: &RemotePath,
        script: &Script,
        effect: Effect<'_>,
    ) -> Result<Vec<u8>, FilesError> {
        match self.run(script, effect).await? {
            (0, out, _, _) => Ok(out),
            (_, _, err, _) => Err(shell_failure(path, &err)),
        }
    }

    /// Runs `script`, which changes `path`, and checks it succeeded.
    async fn change(&self, path: &RemotePath, script: &Script) -> Result<(), FilesError> {
        self.run_checked(path, script, Effect::Changes(path))
            .await
            .map(drop)
    }

    /// Runs `body`, which changes `path` (`"$1"`), and checks it succeeded.
    async fn run_on_path(&self, path: &RemotePath, body: &'static str) -> Result<(), FilesError> {
        let script = Script::new(body).path(path)?;
        self.change(path, &script).await
    }

    /// Runs `body` on `path` and gives its output as a path.
    async fn path_of(
        &self,
        path: &RemotePath,
        body: &'static str,
    ) -> Result<RemotePath, FilesError> {
        let out = self
            .run_checked(path, &Script::new(body).path(path)?, Effect::Reads)
            .await?;
        let trimmed = out.strip_suffix(b"\n").unwrap_or(&out);
        Ok(RemotePath::new(trimmed.to_vec()))
    }

    async fn shell_stat(&self, path: &RemotePath, follow: bool) -> Result<Metadata, FilesError> {
        self.needs("stat")?;
        let body = if follow { STAT_FOLLOWED } else { STAT };
        let out = self
            .run_checked(path, &Script::new(body).path(path)?, Effect::Reads)
            .await?;
        parse_stat(out.strip_suffix(b"\n").unwrap_or(&out))
            .map(|(metadata, _)| metadata)
            .ok_or_else(|| FilesError::Failed {
                path: path.display(),
                message: "stat said something unexpected".into(),
            })
    }

    /// Whether `program` can be run where these files are: always on a server reached by
    /// commands (`command -v scp` was asked), and in a container only when its image has it.
    fn needs(&self, program: &'static str) -> Result<(), FilesError> {
        match &self.opener.inside {
            Some(inside) if self.lacks.contains(&program) => Err(FilesError::ContainerLacks {
                container: inside.name().to_owned(),
                program,
            }),
            Some(_) | None => Ok(()),
        }
    }

    /// Downloads the regular file `remote` by SCP (`scp -f` on the server), or in a container
    /// with its `cat` (SSH-97). `progress` hears each run of bytes; `stopped` is asked between
    /// them. The bytes written, and whether it was stopped before the end.
    pub(crate) async fn scp_download(
        &self,
        asker: Asker,
        remote: &RemotePath,
        output: (&Path, &mut tokio::fs::File),
        progress: &(dyn Fn(u64) + Sync),
        stopped: &(dyn Fn() -> bool + Sync),
    ) -> Result<(u64, bool), FilesError> {
        if self.opener.inside.is_some() {
            return self
                .cat_download(asker, remote, output, progress, stopped)
                .await;
        }
        let kind = self.shell_stat(remote, false).await?.kind;
        if kind != EntryKind::File {
            return Err(FilesError::NotARegularFile {
                path: remote.display(),
                kind,
            });
        }
        let opened = self.opener.session(self.opener.route()?, asker).await?;
        let mut channel = opened.channel;
        channel
            .exec_answered(&format!("scp -f -- {}", quote(remote)?))
            .await
            .map_err(|error| Effect::Reads.failed(&error))?;
        channel
            .write(&[0])
            .await
            .map_err(|e| FilesError::Unavailable(crate::Unreached::transport(&e)))?;
        let mut reader = ScpReader {
            channel,
            buffer: std::collections::VecDeque::new(),
        };
        let size = reader.file_size(remote).await?;
        reader
            .channel
            .write(&[0])
            .await
            .map_err(|e| FilesError::Unavailable(crate::Unreached::transport(&e)))?;
        let (local, out) = output;
        let mut left = size;
        while left > 0 {
            if stopped() {
                out.flush()
                    .await
                    .map_err(|error| local_error(local, &error))?;
                return Ok((size - left, true));
            }
            if reader.buffer.is_empty() {
                reader.fill().await?;
            }
            let take = (reader.buffer.len() as u64).min(left) as usize;
            let chunk: Vec<u8> = reader.buffer.drain(..take).collect();
            out.write_all(&chunk)
                .await
                .map_err(|error| local_error(local, &error))?;
            left -= take as u64;
            progress(take as u64);
        }
        out.flush()
            .await
            .map_err(|error| local_error(local, &error))?;
        reader.answer(remote).await?;
        reader
            .channel
            .write(&[0])
            .await
            .map_err(|e| FilesError::Unavailable(crate::Unreached::transport(&e)))?;
        drop(reader);
        drop(opened.lease);
        Ok((size, false))
    }

    /// Sends `source` by SCP (`scp -t` on the server), or in a container with its `cat`
    /// (SSH-97), into a private folder beside `remote`: the staged file, for the caller to
    /// publish or discard, and its bytes. `None` when it was stopped before the end. A stopped
    /// or failed upload leaves nothing.
    pub(crate) async fn scp_stage(
        &self,
        asker: Asker,
        (local, mut input): (&Path, tokio::fs::File),
        remote: &RemotePath,
        progress: &(dyn Fn(u64) + Sync),
        stopped: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<(ShellUpload, u64)>, FilesError> {
        if self.opener.inside.is_some() {
            return self
                .cat_stage(asker, (local, input), remote, progress, stopped)
                .await;
        }
        let size = input
            .metadata()
            .await
            .map_err(|error| local_error(local, &error))?
            .len();
        let stage = upload::ShellUpload::create(self, remote).await?;
        let command = self
            .opener
            .command(&stage.command(upload::SCP_IN_PRIVATE)?, true);
        let result = async {
            let opened = self.opener.session(self.opener.route()?, asker).await?;
            let mut channel = opened.channel;
            channel
                .exec_answered(&command)
                .await
                .map_err(|error| Effect::Changes(remote).failed(&error))?;
            let mut reader = ScpReader {
                channel,
                buffer: std::collections::VecDeque::new(),
            };
            reader.answer(remote).await?;
            let header = format!("C0644 {size} {}\n", stage.name);
            reader
                .channel
                .write(header.as_bytes())
                .await
                .map_err(|e| FilesError::Unavailable(crate::Unreached::transport(&e)))?;
            reader.answer(remote).await?;
            let mut buffer = vec![0u8; 256 * 1024];
            let mut sent = 0u64;
            while sent < size {
                if stopped() {
                    return Ok((sent, true));
                }
                let read = tokio::io::AsyncReadExt::read(&mut input, &mut buffer)
                    .await
                    .map_err(|error| local_error(local, &error))?;
                if read == 0 {
                    break;
                }
                match reader
                    .channel
                    .send(&buffer[..read])
                    .await
                    .map_err(|e| FilesError::Unavailable(crate::Unreached::transport(&e)))?
                {
                    spelaion_transport::Sent::All => {}
                    // The server's scp ended before reading the file (SSH-228): what it said
                    // is the reason, and the upload fails either way.
                    spelaion_transport::Sent::FarEnded => {
                        reader.answer(remote).await?;
                        return Err(FilesError::Failed {
                            path: remote.display(),
                            message: format!(
                                "the server's scp ended after {sent} bytes, before the whole file was sent"
                            ),
                        });
                    }
                }
                sent += read as u64;
                progress(read as u64);
            }
            // The server's scp waits for the size it was told: a file that got shorter would
            // leave both sides waiting.
            if sent < size {
                return Err(local_error(
                    local,
                    &std::io::Error::other("it got shorter while it was being sent"),
                ));
            }
            reader
                .channel
                .write(&[0])
                .await
                .map_err(|e| FilesError::Unavailable(crate::Unreached::transport(&e)))?;
            reader.answer(remote).await?;
            let _ = reader.channel.eof().await;
            drop(reader);
            drop(opened.lease);
            Ok::<(u64, bool), FilesError>((sent, false))
        }
        .await;
        stage.sent(self, result).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every way `russh-sftp` says its session stopped, each made by the crate itself: a version
    /// that words one otherwise fails here, and not in front of a person.
    async fn stopped_session_says() -> [SftpError; 3] {
        use tokio::io::AsyncReadExt;
        let (ours, mut servers) = tokio::io::duplex(1024);
        let raw = RawSftpSession::new(ours);
        // The server's end goes while a request waits for its reply...
        let (waiting, ()) = tokio::join!(raw.init(), async move {
            servers.read_u8().await.unwrap();
        });
        // ...and one more is asked of the session once it stopped.
        let refused = raw.init().await;
        // A session that stops just after a request found it open fails that request with its
        // queue's own error, through this conversion of the crate's. No test can stop it there.
        let queue = SftpError::from(mpsc::error::SendError(()));
        [waiting.unwrap_err(), refused.unwrap_err(), queue]
    }

    /// An `Ended` of the server `web`, whose connection is in `state`.
    fn ended_with(state: ConnectionState) -> (watch::Sender<ConnectionState>, Ended) {
        let (sender, connection) = watch::channel(state);
        let server = "web".to_owned();
        (sender, Ended::new(server, connection))
    }

    #[tokio::test(start_paused = true)]
    async fn a_stopped_session_says_what_ended_however_the_crate_words_it() {
        let path = RemotePath::from("/srv/big.bin");
        let (path_said, server) = (path.display(), "web".to_owned());
        let closed = FilesError::ChannelClosed {
            path: path_said.clone(),
            server: server.clone(),
        };
        let lost = FilesError::ConnectionLost {
            path: path_said,
            server,
        };
        let down = ConnectionState::Down {
            reason: "it went away".into(),
        };
        for (state, expected) in [(ConnectionState::Up, closed), (down, lost)] {
            let (_connection, ended) = ended_with(state);
            for error in stopped_session_says().await {
                let said = error.to_string();
                // Of a request, and of reading or writing a file of the session.
                let of_a_file = std::io::Error::from(error.clone());
                for told in [
                    ended.sftp(&path, error).await,
                    ended.io(&path, &of_a_file).await,
                ] {
                    assert_eq!(told.to_string(), expected.to_string(), "{said}");
                    // Work through many files stops here, instead of failing one by one.
                    assert!(told.ends_the_work(), "{said}");
                    // And a transfer's window can say it in the person's language.
                    let failure = crate::transfers::TransferFailure::from(told);
                    assert!(
                        !matches!(failure, crate::transfers::TransferFailure::Other { .. }),
                        "{said}: {failure:?}"
                    );
                }
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_closed_from_here_is_not_a_lost_one_and_what_ended_stays_said() {
        let down = || ConnectionState::Down {
            reason: "it went away".into(),
        };
        let (connection, ended) = ended_with(ConnectionState::Closed);
        assert!(!ended.connection_lost().await);
        drop(connection);
        // Gone with every handle, without having gone down.
        let (connection, ended) = ended_with(ConnectionState::Up);
        drop(connection);
        assert!(!ended.connection_lost().await);
        // Only the channel ended; the connection is lost much later, for another reason.
        let (connection, ended) = ended_with(ConnectionState::Up);
        assert!(!ended.connection_lost().await);
        connection.send(down()).unwrap();
        assert!(!ended.connection_lost().await);
        // Lost, and then let go.
        let (connection, ended) = ended_with(down());
        drop(connection);
        assert!(ended.connection_lost().await);
    }

    #[tokio::test(start_paused = true)]
    async fn what_a_server_says_of_a_file_is_never_a_stopped_session() {
        let path = RemotePath::from("/srv/big.bin");
        let (_connection, ended) = ended_with(ConnectionState::Up);
        for error in stopped_session_says().await {
            let SftpError::UnexpectedBehavior(words) = error else {
                panic!("the crate gives it a type now: {error:?}");
            };
            // The server's own words, even the very same: a status, which a file's write or read
            // passes on as plain text.
            let status = SftpError::Status(russh_sftp::protocol::Status {
                id: 1,
                status_code: StatusCode::Failure,
                error_message: words.clone(),
                language_tag: "en-US".into(),
            });
            let of_a_file = std::io::Error::other(words.clone());
            let around = SftpError::UnexpectedBehavior(format!("no file: {words}"));
            for told in [
                ended.io(&path, &std::io::Error::from(status.clone())).await,
                ended.sftp(&path, status).await,
                ended.io(&path, &of_a_file).await,
                ended.sftp(&path, around).await,
            ] {
                assert!(matches!(told, FilesError::Failed { .. }), "{told:?}");
                assert!(!told.ends_the_work());
            }
        }
    }

    #[test]
    fn a_listing_that_is_cut_or_has_a_name_with_a_line_break_is_not_whole() {
        let names = |out: &str| {
            parse_whole_listing(out.as_bytes())
                .map(|entries| entries.into_iter().map(|e| e.name).collect::<Vec<_>>())
        };
        let entry = "81a4 5 10 10 0 0";
        assert_eq!(names("/ 0\n"), Some(vec![]));
        assert_eq!(
            names(&format!("{entry} a\n{entry} b c\n/ 2\n")),
            Some(vec![b"a".to_vec(), b"b c".to_vec()])
        );
        for cut in [
            String::new(),
            format!("{entry} a\n"),
            format!("{entry} a\n/ 2\n"),
            format!("{entry} a\n/ 1"),
            // One entry whose name holds a line that reads as another entry.
            format!("{entry} a\n{entry} forged\n/ 1\n"),
            format!("{entry} a\nrest\n/ 1\n"),
        ] {
            assert_eq!(names(&cut), None, "{cut:?}");
        }
    }

    /// Events given in order; then the channel closes, or stays open saying nothing.
    struct Told {
        events: std::collections::VecDeque<spelaion_transport::ChannelEvent>,
        closes: bool,
    }

    impl ChannelEvents for Told {
        async fn event(&mut self) -> Option<spelaion_transport::ChannelEvent> {
            match self.events.pop_front() {
                Some(event) => Some(event),
                None if self.closes => None,
                None => std::future::pending().await,
            }
        }
    }

    fn told(events: Vec<spelaion_transport::ChannelEvent>, closes: bool) -> Told {
        Told {
            events: events.into(),
            closes,
        }
    }

    fn stderr(text: &str) -> spelaion_transport::ChannelEvent {
        spelaion_transport::ChannelEvent::Stderr(text.as_bytes().to_vec())
    }

    #[tokio::test]
    async fn sudo_s_message_after_its_exit_status_is_still_read() {
        use spelaion_transport::ChannelEvent::{Eof, ExitStatus};
        // As OpenSSH can send it: the exit status before the last of the error output.
        let mut channel = told(
            vec![
                stderr("sudo"),
                ExitStatus(1),
                stderr(": "),
                stderr("a password is required"),
                Eof,
            ],
            true,
        );
        assert_eq!(
            settle(&mut channel).await.as_deref(),
            Some("sudo: a password is required")
        );
        // The same when the channel does not close before the time is up.
        let mut open = told(
            vec![ExitStatus(1), stderr("sudo: a password is required")],
            false,
        );
        assert_eq!(
            settle(&mut open).await.as_deref(),
            Some("sudo: a password is required")
        );
    }

    #[tokio::test]
    async fn a_program_that_says_nothing_runs_and_a_refused_password_ends() {
        assert_eq!(settle(&mut told(Vec::new(), false)).await, None);
        assert_eq!(
            settle(&mut told(vec![stderr("Sorry, try again.")], false))
                .await
                .as_deref(),
            Some("Sorry, try again.")
        );
    }

    #[test]
    fn a_kind_comes_from_the_mode_bits() {
        assert_eq!(EntryKind::of(Some(0o100_644)), EntryKind::File);
        assert_eq!(EntryKind::of(Some(0o040_755)), EntryKind::Folder);
        assert_eq!(EntryKind::of(Some(0o120_777)), EntryKind::Link);
        assert_eq!(EntryKind::of(Some(0o010_644)), EntryKind::Fifo);
        assert_eq!(EntryKind::of(Some(0o140_755)), EntryKind::Socket);
        assert_eq!(EntryKind::of(None), EntryKind::Unknown);
        let metadata = Metadata::of(&FileAttributes {
            permissions: Some(0o104_755),
            ..FileAttributes::empty()
        });
        assert_eq!(metadata.permissions, Some(0o4755), "setuid kept");
    }

    #[test]
    fn every_script_holds_nothing_a_shell_reads_inside_single_quotes() {
        for script in SCRIPTS {
            assert!(
                !script.contains(['\'', '\\', '!']),
                "{script:?} can stand between single quotes"
            );
        }
    }

    #[test]
    fn a_command_is_a_fixed_script_and_its_quoted_paths() {
        let hostile = RemotePath::from("a'b; touch pwned-$(id -u) #");
        let script = Script::new(MOVE_REPLACING)
            .path(&hostile)
            .unwrap()
            .path(&RemotePath::from("/tmp/x y"))
            .unwrap();
        assert_eq!(
            command_line(None, &script, false),
            r#"set -- 'a'\''b; touch pwned-$(id -u) #' '/tmp/x y'; mv -f -- "$1" "$2""#
        );
        let inside = Inside::new(crate::containers::ContainerEngine::Docker, "app").unwrap();
        assert_eq!(
            command_line(Some(&inside), &script, false),
            r#"docker exec app sh -c 'mv -f -- "$1" "$2"' sh 'a'\''b; touch pwned-$(id -u) #' '/tmp/x y'"#
        );
        let mode = Script::new(CHANGE_MODE)
            .number(0o4755)
            .path(&RemotePath::from("-f"))
            .unwrap();
        let podman = Inside::new(crate::containers::ContainerEngine::Podman, "web").unwrap();
        assert_eq!(
            command_line(Some(&podman), &mode, true),
            r#"podman exec -i web sh -c 'chmod "$1" -- "$2"' sh 4755 '-f'"#
        );
        assert_eq!(command_line(None, &Script::new(STAT), false), STAT);
        assert!(
            Script::new(STAT)
                .path(&RemotePath::new(b"a\xff".to_vec()))
                .is_err()
        );
    }

    fn pod(
        context: &str,
        namespace: &str,
        pod: &str,
        container: Option<&str>,
    ) -> crate::kube::PodTarget {
        crate::kube::PodTarget {
            context: context.into(),
            namespace: namespace.into(),
            pod: pod.into(),
            container: container.map(Into::into),
            session: crate::containers::ContainerSession::Shell,
        }
    }

    #[test]
    fn a_pods_command_is_kubectl_exec_with_its_checked_names_and_the_same_script() {
        let script = Script::new(MOVE_REPLACING)
            .path(&RemotePath::from("a'b; touch pwned-$(id -u) #"))
            .unwrap()
            .path(&RemotePath::from("/tmp/x y"))
            .unwrap();
        let inside =
            Inside::pod(&pod("k3s", "spelaion-apps", "web-7d4b9", Some("sidecar"))).unwrap();
        assert_eq!(inside.name(), "web-7d4b9/sidecar");
        assert_eq!(
            command_line(Some(&inside), &script, true),
            r#"kubectl exec -i --context=k3s --namespace=spelaion-apps web-7d4b9 --container=sidecar -- sh -c 'mv -f -- "$1" "$2"' sh 'a'\''b; touch pwned-$(id -u) #' '/tmp/x y'"#
        );
        let default = Inside::pod(&pod("k3s", "spelaion-apps", "web-7d4b9", None)).unwrap();
        assert_eq!(default.name(), "web-7d4b9");
        assert_eq!(
            command_line(Some(&default), &Script::new(STAT), false),
            format!(
                "kubectl exec --context=k3s --namespace=spelaion-apps web-7d4b9 -- sh -c '{STAT}' sh"
            )
        );
    }

    #[test]
    fn a_pod_name_that_would_become_part_of_the_command_opens_nothing() {
        for (context, namespace, name, container) in [
            ("k3s; id", "apps", "web", None),
            ("k3s", "apps; id", "web", None),
            ("k3s", "apps", "web$(id)", None),
            ("k3s", "apps", "-web", None),
            ("k3s", "apps", "web", Some("side car")),
            ("k3s", "apps", "web", Some("--privileged")),
            ("k3s", "apps", "web", Some("a'b")),
            ("-k3s", "apps", "web", None),
            ("k3s ctx", "apps", "web", None),
        ] {
            assert!(
                Inside::pod(&pod(context, namespace, name, container)).is_err(),
                "{context:?} {namespace:?} {name:?} {container:?} was refused"
            );
        }
    }

    #[test]
    fn a_path_keeps_its_bytes_and_joins_a_name() {
        let folder = RemotePath::new(b"/tmp/x".to_vec());
        let name = [b'a', 0xff, b'b'];
        let joined = folder.join(&name);
        assert_eq!(joined.as_bytes(), b"/tmp/x/a\xffb");
        assert_eq!(joined.display(), "/tmp/x/a\u{fffd}b");
        assert_eq!(RemotePath::from("/").join(b"etc").as_bytes(), b"/etc");
    }

    #[test]
    fn owner_names_are_asked_and_read_as_the_extension_says() {
        assert_eq!(
            users_groups_request(&[0, 1000], &[0]),
            [0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 3, 232, 0, 0, 0, 4, 0, 0, 0, 0]
        );
        let mut reply = Vec::new();
        let mut users = Vec::new();
        for name in ["root", ""] {
            users.extend_from_slice(&u32::try_from(name.len()).unwrap().to_be_bytes());
            users.extend_from_slice(name.as_bytes());
        }
        let mut groups = Vec::new();
        groups.extend_from_slice(&4u32.to_be_bytes());
        groups.extend_from_slice(b"root");
        for part in [&users, &groups] {
            reply.extend_from_slice(&u32::try_from(part.len()).unwrap().to_be_bytes());
            reply.extend_from_slice(part);
        }
        assert_eq!(
            users_groups_reply(&reply),
            Some((vec!["root".into(), String::new()], vec!["root".into()]))
        );
        assert_eq!(users_groups_reply(&[0, 0]), None);
    }
}
