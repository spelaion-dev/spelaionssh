//! The connections of the side panel (SSH-21, CONN-1, CONN-6): listed, added, edited,
//! duplicated and deleted through `spelaionssh-config`, which reads and writes every file. These
//! commands only translate between its types and the page's, generated to TypeScript: no file
//! is read or written here, and nothing is decided.
//!
//! Only the personal folder is loaded: team folders are opened with SSH-39, and their
//! connections are never changed from here ([`CommandError::NotPersonal`]).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    AuthMethod, Config, ConnectionId, ConnectionKey, DeleteError, EnvironmentBadge, FolderListing,
    FolderRoot, Listing, MoveError, Protocol, ServerFile, Tone, delete_personal_server,
    move_personal_server, personal_folder, save_personal_server,
};
use spelaionssh_desktop_macros::command;

use crate::error::{CmdResult, CommandError};

/// What identifies a connection: its team folder (`null` for a personal one) and its id, the
/// path of its file under `servers/` without the extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ConnectionKeyItem {
    pub folder: Option<String>,
    pub id: String,
}

impl From<&ConnectionKey> for ConnectionKeyItem {
    fn from(key: &ConnectionKey) -> Self {
        Self {
            folder: key
                .folder
                .as_ref()
                .map(|folder| folder.as_path().to_string_lossy().into_owned()),
            id: key.id.as_str().to_owned(),
        }
    }
}

impl From<ConnectionKeyItem> for ConnectionKey {
    fn from(key: ConnectionKeyItem) -> Self {
        ConnectionKey {
            folder: key
                .folder
                .map(|folder| FolderRoot::new(PathBuf::from(folder))),
            id: ConnectionId::new(key.id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProtocolItem {
    Ssh,
    Telnet,
}

impl From<Protocol> for ProtocolItem {
    fn from(protocol: Protocol) -> Self {
        match protocol {
            Protocol::Ssh => Self::Ssh,
            Protocol::Telnet => Self::Telnet,
        }
    }
}

impl From<ProtocolItem> for Protocol {
    fn from(protocol: ProtocolItem) -> Self {
        match protocol {
            ProtocolItem::Ssh => Self::Ssh,
            ProtocolItem::Telnet => Self::Telnet,
        }
    }
}

/// A way to authenticate, as a server's file writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthMethodItem {
    Agent,
    Key,
    Password,
    KeyboardInteractive,
}

impl From<AuthMethod> for AuthMethodItem {
    fn from(method: AuthMethod) -> Self {
        match method {
            AuthMethod::Agent => Self::Agent,
            AuthMethod::Key => Self::Key,
            AuthMethod::Password => Self::Password,
            AuthMethod::KeyboardInteractive => Self::KeyboardInteractive,
        }
    }
}

impl From<AuthMethodItem> for AuthMethod {
    fn from(method: AuthMethodItem) -> Self {
        match method {
            AuthMethodItem::Agent => Self::Agent,
            AuthMethodItem::Key => Self::Key,
            AuthMethodItem::Password => Self::Password,
            AuthMethodItem::KeyboardInteractive => Self::KeyboardInteractive,
        }
    }
}

/// Everything the connection tree shows: the servers, and the folders that have a
/// `_folder.toml` (the others are only the directories the servers' ids name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ConnectionTree {
    pub connections: Vec<ConnectionItem>,
    pub folders: Vec<FolderItem>,
}

/// A directory of `servers/` with a `_folder.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FolderItem {
    /// Its directory under `servers/`, with `/` between folders.
    pub path: String,
    /// Its `name`, else its directory's.
    pub name: String,
    pub description: Option<String>,
    /// Its file does not load: no server below it opens until it does.
    pub problem: Option<String>,
}

/// The fixed palette of an environment type's badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ToneItem {
    Neutral,
    Green,
    Blue,
    Amber,
    Red,
}

impl From<Tone> for ToneItem {
    fn from(tone: Tone) -> Self {
        match tone {
            Tone::Neutral => Self::Neutral,
            Tone::Green => Self::Green,
            Tone::Blue => Self::Blue,
            Tone::Amber => Self::Amber,
            Tone::Red => Self::Red,
        }
    }
}

/// A server's environment type as its badge: always its name as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EnvironmentItem {
    Type {
        id: String,
        name: String,
        tone: ToneItem,
        /// It asks first before what reaches several sessions or agents.
        guarded: bool,
    },
    /// No type has this id.
    Unknown { label: String },
    /// A file of types does not load.
    Broken { label: String, problem: String },
}

impl EnvironmentItem {
    fn of(label: &str, badge: EnvironmentBadge) -> Self {
        match badge {
            EnvironmentBadge::Type(environment) => Self::Type {
                id: environment.id,
                name: environment.name,
                tone: environment.tone.into(),
                guarded: environment.guarded,
            },
            EnvironmentBadge::Unknown { label } => Self::Unknown { label },
            EnvironmentBadge::Broken(problem) => Self::Broken {
                label: label.to_owned(),
                problem: problem.to_string(),
            },
        }
    }
}

/// One connection of the list. Nothing in it is resolved: a host may name a variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ConnectionItem {
    pub key: ConnectionKeyItem,
    pub listing: ConnectionListing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConnectionListing {
    /// Its name (its file's when it has none); the rest with its folders' defaults applied.
    Server {
        name: String,
        description: Option<String>,
        tags: Vec<String>,
        protocol: ProtocolItem,
        host: String,
        /// As written: it may name a variable. `null` when neither it nor a folder says one.
        user: Option<String>,
        environment: Option<EnvironmentItem>,
    },
    /// Its file does not load: why, with its file and line.
    Broken { problem: String },
}

/// What the connection dialog shows and saves: the server's own values, as its file writes
/// them (not what it inherits). `null` or `""` is "not said": the default applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionFields {
    pub name: String,
    pub protocol: ProtocolItem,
    pub host: String,
    pub port: Option<u16>,
    pub user: Option<String>,
    /// Tried in order; `null` for the default (the SSH agent).
    pub auth: Option<Vec<AuthMethodItem>>,
    pub identity_file: Option<String>,
}

impl ConnectionFields {
    fn of(server: &ServerFile) -> Self {
        Self {
            name: server.name.clone().unwrap_or_default(),
            protocol: server.protocol.unwrap_or_default().into(),
            host: server.host.clone(),
            port: server.port,
            user: server.user.clone(),
            auth: server
                .auth
                .as_ref()
                .map(|methods| methods.iter().copied().map(Into::into).collect()),
            identity_file: server.identity_file.clone(),
        }
    }

    /// Writes these values into `server`, keeping everything else it says. A protocol left at
    /// SSH that the file did not write stays unwritten.
    fn apply_to(self, server: &mut ServerFile) {
        server.name = said(Some(self.name));
        server.protocol = match (self.protocol, server.protocol) {
            (ProtocolItem::Ssh, None) => None,
            (protocol, _) => Some(protocol.into()),
        };
        server.host = self.host.trim().to_owned();
        server.port = self.port;
        server.user = said(self.user);
        server.auth = self
            .auth
            .filter(|methods| !methods.is_empty())
            .map(|methods| methods.into_iter().map(Into::into).collect());
        server.identity_file = said(self.identity_file);
    }
}

/// A text the person left empty is not said.
fn said(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn load() -> CmdResult<Config> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    Ok(Config::load(&personal, &[]))
}

/// The server's own file, read: the key must be a personal connection that loads.
fn own_server(config: &Config, key: &ConnectionKey) -> CmdResult<ServerFile> {
    if key.folder.is_some() {
        return Err(CommandError::NotPersonal);
    }
    if let Some(server) = config.server(key) {
        return Ok(server.clone());
    }
    let listed = config
        .list()
        .into_iter()
        .find(|summary| summary.key == *key);
    match listed.map(|summary| summary.listing) {
        Some(Listing::Broken(problem)) => Err(CommandError::Unreadable {
            detail: problem.to_string(),
        }),
        Some(Listing::Server(_)) | None => Err(CommandError::NotFound),
    }
}

/// Saves `server` as a new personal connection named after `name` (its host when it has no
/// name), with a free id; returns its key.
fn save_new(config: &Config, name: &str, server: &ServerFile) -> CmdResult<ConnectionKeyItem> {
    let id = config.new_personal_id(name);
    save_personal_server(config.personal_folder(), &id, server).map_err(|error| {
        CommandError::NotSaved {
            detail: error.to_string(),
        }
    })?;
    Ok(ConnectionKeyItem::from(&ConnectionKey::personal(id)))
}

/// Every connection and named folder, personal ones only for now, sorted by id.
#[command]
pub async fn list_connections() -> CmdResult<ConnectionTree> {
    let config = load()?;
    let connections = config
        .list()
        .iter()
        .map(|summary| ConnectionItem {
            key: ConnectionKeyItem::from(&summary.key),
            listing: match &summary.listing {
                Listing::Server(server) => ConnectionListing::Server {
                    name: server.name.clone(),
                    description: server.description.clone(),
                    tags: server.tags.clone(),
                    protocol: server.protocol.into(),
                    host: server.host.clone(),
                    user: config
                        .inherited(&summary.key)
                        .ok()
                        .and_then(|inherited| inherited.server().user.clone()),
                    environment: server.env.as_deref().and_then(|label| {
                        config
                            .environment_badge(label)
                            .map(|badge| EnvironmentItem::of(label, badge))
                    }),
                },
                Listing::Broken(problem) => ConnectionListing::Broken {
                    problem: problem.to_string(),
                },
            },
        })
        .collect();
    let folders = config
        .folders()
        .into_iter()
        .filter(|folder| folder.layer.is_none() && !folder.path.is_empty())
        .map(|folder| match folder.listing {
            FolderListing::Folder { name, description } => FolderItem {
                path: folder.path,
                name,
                description,
                problem: None,
            },
            FolderListing::Broken(problem) => FolderItem {
                name: folder
                    .path
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                path: folder.path,
                description: None,
                problem: Some(problem.to_string()),
            },
        })
        .collect();
    Ok(ConnectionTree {
        connections,
        folders,
    })
}

/// Moves a personal connection's file into `folder` (a directory of `servers/`, `""` for the
/// top), keeping its file's name; its new key. A server already there is never overwritten.
#[command]
pub async fn move_connection(
    key: ConnectionKeyItem,
    folder: String,
) -> CmdResult<ConnectionKeyItem> {
    let config = load()?;
    let key = ConnectionKey::from(key);
    if key.folder.is_some() {
        return Err(CommandError::NotPersonal);
    }
    let file_name = key.id.as_str().rsplit('/').next().unwrap_or_default();
    let folder = folder.trim_matches('/');
    let to = ConnectionId::new(if folder.is_empty() {
        file_name.to_owned()
    } else {
        format!("{folder}/{file_name}")
    });
    match move_personal_server(config.personal_folder(), &key.id, &to) {
        Ok(_) => Ok(ConnectionKeyItem::from(&ConnectionKey::personal(to))),
        Err(MoveError::NotFound { .. }) => Err(CommandError::NotFound),
        Err(
            error @ (MoveError::InvalidId { .. } | MoveError::Taken { .. } | MoveError::Io { .. }),
        ) => Err(CommandError::NotMoved {
            detail: error.to_string(),
        }),
    }
}

/// The values the dialog edits, from the connection's own file.
#[command]
pub async fn connection_fields(key: ConnectionKeyItem) -> CmdResult<ConnectionFields> {
    let config = load()?;
    let server = own_server(&config, &key.into())?;
    Ok(ConnectionFields::of(&server))
}

/// Saves a new personal connection; its key.
#[command]
pub async fn add_connection(fields: ConnectionFields) -> CmdResult<ConnectionKeyItem> {
    let config = load()?;
    let name = said(Some(fields.name.clone())).unwrap_or_else(|| fields.host.trim().to_owned());
    let mut server = ServerFile::new(String::new());
    fields.apply_to(&mut server);
    save_new(&config, &name, &server)
}

/// Saves the dialog's values into a personal connection's file, keeping its comments and
/// whatever else it says.
#[command]
pub async fn edit_connection(key: ConnectionKeyItem, fields: ConnectionFields) -> CmdResult<()> {
    let config = load()?;
    let key = ConnectionKey::from(key);
    let mut server = own_server(&config, &key)?;
    fields.apply_to(&mut server);
    save_personal_server(config.personal_folder(), &key.id, &server).map_err(|error| {
        CommandError::NotSaved {
            detail: error.to_string(),
        }
    })?;
    Ok(())
}

/// Saves a copy of a personal connection under `name`, with everything else it says; the
/// copy's key.
#[command]
pub async fn duplicate_connection(
    key: ConnectionKeyItem,
    name: String,
) -> CmdResult<ConnectionKeyItem> {
    let config = load()?;
    let mut server = own_server(&config, &key.into())?;
    server.name = said(Some(name.clone()));
    save_new(&config, &name, &server)
}

/// Deletes a personal connection's file, whether it loads or not.
#[command]
pub async fn delete_connection(key: ConnectionKeyItem) -> CmdResult<()> {
    let config = load()?;
    let key = ConnectionKey::from(key);
    if key.folder.is_some() {
        return Err(CommandError::NotPersonal);
    }
    match delete_personal_server(config.personal_folder(), &key.id) {
        Ok(_) => Ok(()),
        Err(DeleteError::NotFound { .. }) => Err(CommandError::NotFound),
        Err(error @ (DeleteError::InvalidId { .. } | DeleteError::Io { .. })) => {
            Err(CommandError::NotDeleted {
                detail: error.to_string(),
            })
        }
    }
}
