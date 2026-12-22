//! The configuration's side of moving personal servers between machines (ADR-023): the texts
//! of the chosen personal servers, the personal `_folder.toml` above them and the personal
//! network profiles they name; and, on import, each text checked as a file on disk is, and
//! written atomically. No secret passes through here: the core reads and writes the keychain.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::config::folders_above;
use crate::folder::{SERVERS_DIR, invalid_id, server_path};
use crate::inherit::{Field, inherit};
use crate::left::{NotFree, create, is_free};
use crate::model::{FOLDER_FILE, parse_folder, parse_server};
use crate::profiles::{parse_profile, profile_file};
use crate::{
    AgentsWriteError, Cleared, Config, ConnectionId, ConnectionKey, FolderFile, ItemPath,
    ProfileFile, SavedPasswords, ServerFile, atomic,
};

/// One personal file, as its text on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemText {
    /// A server's id, a folder file's directory under `servers/` (`""` for `servers/`
    /// itself), or a profile's name.
    pub name: String,
    pub text: String,
}

/// What an export carries of the configuration: the files' texts, never a secret.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonalItems {
    pub servers: Vec<ItemText>,
    pub folders: Vec<ItemText>,
    pub profiles: Vec<ItemText>,
}

/// Why an item could not be gathered or written. Its file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum TransferFileError {
    #[error("`{name}` cannot be a name here: {reason}")]
    InvalidName {
        name: String,
        reason: crate::IdProblem,
    },
    /// Its text does not load as its file would.
    #[error("{0}")]
    DoesNotLoad(Box<crate::FileProblem>),
    /// It could not be written as TOML to be looked at: the writer's words.
    #[error("{detail}")]
    Unserializable { detail: String },
    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
    #[error("{}: a server is already there", file.display())]
    Taken { file: PathBuf },
    /// A new server is [`create_server_item`]'s, never [`write_item`]'s.
    #[error("{}: nothing is there any more", file.display())]
    NotThere { file: PathBuf },
    /// A new server would start with agent access left at its path, which was not removed.
    #[error(
        "agent access left by an earlier server at this path could not be removed, so it was not \
         written: {0}"
    )]
    Agents(#[from] AgentsWriteError),
    /// A step of whoever writes the item failed, in its words.
    #[error("{detail}")]
    Step { detail: String },
}

impl From<NotFree> for TransferFileError {
    fn from(why: NotFree) -> Self {
        match why {
            NotFree::Taken { file } => Self::Taken { file },
            NotFree::Io { file, source } => Self::Io { file, source },
        }
    }
}

/// Which kind of personal file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Server,
    Folder,
    Profile,
}

fn folder_path(personal: &Path, path: &str) -> Result<PathBuf, TransferFileError> {
    let servers = personal.join(SERVERS_DIR);
    if path.is_empty() {
        return Ok(servers.join(FOLDER_FILE));
    }
    if let Some(reason) = invalid_id(path) {
        return Err(TransferFileError::InvalidName {
            name: path.to_owned(),
            reason,
        });
    }
    Ok(path
        .split('/')
        .fold(servers, |dir, part| dir.join(part))
        .join(FOLDER_FILE))
}

/// The file of a personal item, or why its name cannot be one.
pub fn personal_item_path(
    personal: &Path,
    kind: ItemKind,
    name: &str,
) -> Result<PathBuf, TransferFileError> {
    match kind {
        ItemKind::Server => match invalid_id(name) {
            Some(reason) => Err(TransferFileError::InvalidName {
                name: name.to_owned(),
                reason,
            }),
            None => Ok(server_path(
                &personal.join(SERVERS_DIR),
                &ConnectionId::new(name),
            )),
        },
        ItemKind::Folder => folder_path(personal, name),
        ItemKind::Profile => {
            profile_file(personal, name).map_err(|reason| TransferFileError::InvalidName {
                name: name.to_owned(),
                reason,
            })
        }
    }
}

/// An item's text, checked as a file on disk is: it must load. Returns what it says.
pub enum CheckedItem {
    Server(Box<ServerFile>),
    Folder(Box<FolderFile>),
    Profile(Box<ProfileFile>),
}

/// Checks an imported item's text as its file would be loaded, at the place it would go.
pub fn check_item(
    personal: &Path,
    kind: ItemKind,
    item: &ItemText,
) -> Result<CheckedItem, TransferFileError> {
    let file = personal_item_path(personal, kind, &item.name)?;
    let problem = |problem: crate::FileProblem| TransferFileError::DoesNotLoad(Box::new(problem));
    Ok(match kind {
        ItemKind::Server => {
            CheckedItem::Server(Box::new(parse_server(&file, &item.text).map_err(problem)?))
        }
        ItemKind::Folder => {
            CheckedItem::Folder(Box::new(parse_folder(&file, &item.text).map_err(problem)?))
        }
        ItemKind::Profile => {
            CheckedItem::Profile(Box::new(parse_profile(&file, &item.text).map_err(problem)?))
        }
    })
}

/// An imported server as it would be used once written: with the folder files above it
/// applied, as a file on disk inherits.
pub struct UsedItem {
    /// The server's fields with every folder file above it applied.
    pub server: Box<ServerFile>,
    /// A value it would use names an environment variable (`${env:…}`): its own, or one of a
    /// folder file above it.
    pub names_environment: bool,
    /// Its password reference comes from a folder file this machine has and keeps, not from
    /// the import.
    pub password_from_here: bool,
}

/// What the server `item` would be once imported: checked as its file would load, with the
/// folder files above it applied. `written` gives, by directory of `servers/` (`""` for
/// `servers/` itself), the text of each folder file the import writes; a directory it does not
/// name keeps the file this machine has there, if it has one. A folder file that does not load
/// is an error, as it is for a server on disk: its defaults would apply.
pub fn used_item(
    personal: &Path,
    item: &ItemText,
    written: &BTreeMap<String, String>,
) -> Result<UsedItem, TransferFileError> {
    let does_not_load =
        |problem: crate::FileProblem| TransferFileError::DoesNotLoad(Box::new(problem));
    let file = personal_item_path(personal, ItemKind::Server, &item.name)?;
    let server = parse_server(&file, &item.text).map_err(does_not_load)?;
    let mut folders: Vec<(PathBuf, FolderFile)> = Vec::new();
    let mut kept_here: Vec<PathBuf> = Vec::new();
    for path in folders_above(&ConnectionId::new(item.name.as_str())) {
        let folder_file = folder_path(personal, &path)?;
        let text = match written.get(&path) {
            Some(text) => text.clone(),
            None => match std::fs::read_to_string(&folder_file) {
                Ok(text) => {
                    kept_here.push(folder_file.clone());
                    text
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(source) => {
                    return Err(TransferFileError::Io {
                        file: folder_file,
                        source,
                    });
                }
            },
        };
        let folder = parse_folder(&folder_file, &text).map_err(does_not_load)?;
        folders.push((folder_file, folder));
    }
    let above: Vec<(&Path, &FolderFile)> = folders
        .iter()
        .map(|(file, folder)| (file.as_path(), folder))
        .collect();
    let inherited = inherit(&file, &server, &above);
    let password_from_here = inherited
        .origin(&Field::Password)
        .is_some_and(|origin| kept_here.iter().any(|kept| kept == origin));
    let names_environment = toml::to_string(inherited.server())
        .map_err(|error| TransferFileError::Unserializable {
            detail: error.to_string(),
        })?
        .contains("${env:");
    Ok(UsedItem {
        server: Box::new(inherited.server().clone()),
        names_environment,
        password_from_here,
    })
}

/// Writes an imported server that is new, which starts with none of what an earlier one left at
/// its path (ADR-040). `whole` is given what writes the file, once the path is clear, and does it
/// with the rest of what the server brings: its secrets. When it fails it leaves nothing.
pub fn create_server_item(
    personal: &Path,
    item: &ItemText,
    passwords: &mut dyn SavedPasswords,
    whole: impl FnOnce(&dyn Fn() -> Result<PathBuf, TransferFileError>) -> Result<(), TransferFileError>,
) -> Result<Cleared, TransferFileError> {
    check_item(personal, ItemKind::Server, item)?;
    let file = personal_item_path(personal, ItemKind::Server, &item.name)?;
    let path = ItemPath::Server(ConnectionKey::personal(ConnectionId::new(
        item.name.as_str(),
    )));
    let ((), cleared) = create(personal, &path, &file, passwords, || {
        whole(&|| write_text(&file, &item.text))
    })?;
    Ok(cleared)
}

/// Writes an imported item's text to its personal file, atomically, after checking it loads. A
/// server is replaced, never new: that is [`create_server_item`].
pub fn write_item(
    personal: &Path,
    kind: ItemKind,
    item: &ItemText,
) -> Result<PathBuf, TransferFileError> {
    check_item(personal, kind, item)?;
    let file = personal_item_path(personal, kind, &item.name)?;
    match kind {
        ItemKind::Server if is_free(&file).unwrap_or(false) => {
            return Err(TransferFileError::NotThere { file });
        }
        ItemKind::Server | ItemKind::Folder | ItemKind::Profile => {}
    }
    write_text(&file, &item.text)
}

fn write_text(file: &Path, text: &str) -> Result<PathBuf, TransferFileError> {
    let io_error = |source| TransferFileError::Io {
        file: file.to_path_buf(),
        source,
    };
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(file, text.as_bytes()).map_err(io_error)?;
    Ok(file.to_path_buf())
}

/// Whether a personal item of that name is there now.
pub fn personal_item_exists(personal: &Path, kind: ItemKind, name: &str) -> bool {
    personal_item_path(personal, kind, name).is_ok_and(|file| file.exists())
}

impl Config {
    /// The texts an export carries for the personal servers `ids` (every personal server that
    /// loads when empty): each server's file, every personal `_folder.toml` above them, and
    /// every personal network profile they name. A server that does not load is left out.
    pub fn personal_items(&self, ids: &[ConnectionId]) -> Result<PersonalItems, TransferFileError> {
        let personal = self.personal_folder().to_path_buf();
        let read = |kind: ItemKind, name: &str| -> Result<String, TransferFileError> {
            let file = personal_item_path(&personal, kind, name)?;
            std::fs::read_to_string(&file).map_err(|source| TransferFileError::Io { file, source })
        };
        let chosen: Vec<ConnectionKey> = self
            .list()
            .into_iter()
            .map(|summary| summary.key)
            .filter(|key| key.folder.is_none())
            .filter(|key| ids.is_empty() || ids.contains(&key.id))
            .filter(|key| self.server(key).is_some())
            .collect();
        let mut items = PersonalItems::default();
        let mut folders: Vec<String> = Vec::new();
        let mut profiles: Vec<String> = Vec::new();
        for key in &chosen {
            items.servers.push(ItemText {
                name: key.id.to_string(),
                text: read(ItemKind::Server, key.id.as_str())?,
            });
            let parts: Vec<&str> = key.id.as_str().split('/').collect();
            for depth in 0..parts.len() {
                let path = parts[..depth].join("/");
                if !folders.contains(&path)
                    && personal_item_exists(&personal, ItemKind::Folder, &path)
                {
                    folders.push(path);
                }
            }
            if let Ok(inherited) = self.inherited(key)
                && let Some(name) = inherited.server().tunnel.as_deref().map(str::trim)
                && !name.is_empty()
                && !name.contains('$')
                && !profiles.iter().any(|known| known == name)
                && personal_item_exists(&personal, ItemKind::Profile, name)
            {
                profiles.push(name.to_owned());
            }
        }
        for path in folders {
            let text = read(ItemKind::Folder, &path)?;
            items.folders.push(ItemText { name: path, text });
        }
        for name in profiles {
            let text = read(ItemKind::Profile, &name)?;
            items.profiles.push(ItemText { name, text });
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_file_is_named_by_its_directory() {
        let personal = Path::new("/p");
        assert_eq!(
            personal_item_path(personal, ItemKind::Folder, "").unwrap(),
            Path::new("/p").join(SERVERS_DIR).join(FOLDER_FILE)
        );
        assert_eq!(
            personal_item_path(personal, ItemKind::Folder, "prod/eu").unwrap(),
            Path::new("/p")
                .join(SERVERS_DIR)
                .join("prod")
                .join("eu")
                .join(FOLDER_FILE)
        );
        assert!(personal_item_path(personal, ItemKind::Folder, "../x").is_err());
        assert!(personal_item_path(personal, ItemKind::Server, "../../etc/x").is_err());
        assert!(personal_item_path(personal, ItemKind::Profile, "a/../../b").is_err());
    }
}
