//! Moving personal servers between machines (ADR-023, SEC-3): a passphrase-encrypted file
//! with their files and their secrets, made on request and read only by an import that puts
//! each secret back into the keychain.
//!
//! - The export carries the chosen personal servers, the personal `_folder.toml` above them and
//!   the personal profiles they name, with the value of every keychain entry they name. Never a
//!   team folder's anything.
//! - The import checks everything before it writes anything, never brings what runs a program
//!   or reads a secret from elsewhere, never lets a file read a secret this machine keeps, and
//!   writes each item whole or not at all: its secrets first, read back, then its file.
//! - A server is checked as it will be used: with the folder files that will be above it once
//!   the import is done, the file's own or the ones this machine keeps. A default of this
//!   machine never gives a server the file chose a secret, a program or an environment variable.
//! - Nothing here logs, prints or reports a passphrase, a secret or the decrypted text.

pub mod sealed;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use spelaion_transport::Secret;
use spelaionssh_config::{
    CheckedItem, Cleared, Config, ConnectionId, ConnectionKey, ItemKind, ItemText, PasswordRef,
    Protocol, SecretOwner, SecretRef, TransferFileError, check_item, create_server_item,
    password_changes, personal_item_exists, personal_profile_on_disk, secret_reference, used_item,
    write_item,
};
use zeroize::{Zeroize, Zeroizing};

use crate::entries;
use crate::left::KeychainPasswords;
use crate::secrets::{Keychain, KeychainError, keychain_said, remember};
pub use crate::transfer::sealed::{Cost, MIN_PASSPHRASE_CHARS, SealError};

/// The decrypted document. Not `Debug`: its secrets are zeroed when it is dropped.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    app_version: String,
    exported_at: u64,
    servers: Vec<DocItem>,
    folders: Vec<DocItem>,
    profiles: Vec<DocItem>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DocItem {
    name: String,
    file: String,
    /// By role: `password` for a server or a folder's servers, `hop:<n>` (from 1) and `proxy`
    /// for a profile. The entry is computed again from the file on import, never taken from it.
    #[serde(default)]
    secrets: BTreeMap<String, String>,
}

impl Drop for DocItem {
    fn drop(&mut self) {
        for value in self.secrets.values_mut() {
            value.zeroize();
        }
    }
}

const DOCUMENT_VERSION: u32 = 1;

/// Why an export or an import did not happen. No message holds a passphrase or a secret.
#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error(transparent)]
    Sealed(#[from] SealError),
    #[error("the passphrases differ")]
    PassphrasesDiffer,
    #[error("{0}")]
    Files(#[from] spelaionssh_config::TransferFileError),
    #[error("the keychain could not be read: {}", keychain_said(.0))]
    Keychain(KeychainError),
    #[error("{}: {source}", file.display())]
    Io {
        file: std::path::PathBuf,
        source: std::io::Error,
    },
}

/// What an export carried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    pub servers: usize,
    pub folders: usize,
    pub profiles: usize,
    /// Keychain values carried.
    pub secrets: usize,
    /// No keychain here: the file carries no secret, and the import asks for each.
    pub without_keychain: bool,
}

/// One item of a file, as an import would treat it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewItem {
    pub kind: ItemKind,
    pub name: String,
    pub state: PreviewState,
    /// A server's host as its file writes it, so the person sees where it would connect.
    /// `None` for a folder file, a profile, or a server refused before it was read.
    pub host: Option<String>,
    /// The server forwards the person's SSH agent to that host: said before importing, since
    /// the host is one the file chose.
    pub forwards_agent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewState {
    New,
    /// One of that name is here: skipped unless the person chooses to replace it.
    Exists,
    /// Never imported, and why.
    Refused(String),
}

/// How each item went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedItem {
    pub kind: ItemKind,
    pub name: String,
    pub outcome: ImportOutcome,
    /// What an earlier server left at the path of one that is new, removed before writing it.
    pub cleared: Cleared,
    /// The keychain's entries that the item it replaced read, that nothing reads now, and that the
    /// keychain may still have.
    pub passwords_left: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportOutcome {
    Imported,
    Replaced,
    /// One of that name is here, and the person did not choose to replace it.
    Skipped,
    Refused(String),
    /// A step failed, and its file was not written. What it changed was put back, but for
    /// `passwords_left`: the entries where the keychain may still have a password of the file's,
    /// which would go to another server.
    Failed {
        why: String,
        passwords_left: Vec<String>,
    },
}

/// A password reference as written, `None` when the file says none.
fn reference_text(password: Option<&PasswordRef>) -> Option<String> {
    password.map(|reference| reference.secret.trim().to_owned())
}

/// Why a reference may not come in a file: it runs a program or reads a secret from elsewhere.
fn foreign_reference(text: &str) -> Option<String> {
    if text.starts_with("cmd:") || text.starts_with("op://") {
        Some("its password runs a program: add it again on this machine".into())
    } else if text.starts_with("env:") {
        Some("its password is read from the environment: add it again on this machine".into())
    } else {
        None
    }
}

/// Whether the folder file of directory `folder` (`""` for `servers/` itself) applies to server `id`.
fn is_above(folder: &str, id: &str) -> bool {
    folder.is_empty()
        || id
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// A folder file, as a message names it.
fn folder_label(folder: &str) -> String {
    if folder.is_empty() {
        "servers/_folder.toml".to_owned()
    } else {
        format!("servers/{folder}/_folder.toml")
    }
}

fn replaces(replace: &[(ItemKind, String)], kind: ItemKind, name: &str) -> bool {
    replace
        .iter()
        .any(|(replaced, named)| *replaced == kind && named == name)
}

fn keychain_entry(text: &str, owner: &SecretOwner) -> Option<String> {
    match secret_reference(text, owner) {
        Ok(SecretRef::Keychain { entry }) => Some(entry),
        Ok(SecretRef::Prompt | SecretRef::Env { .. } | SecretRef::OnePassword { .. })
        | Ok(SecretRef::Command { .. })
        | Err(_) => None,
    }
}

fn is_named(text: &str) -> bool {
    text.starts_with("keychain:")
}

fn server_owner(id: &str) -> SecretOwner {
    SecretOwner::Server(ConnectionKey::personal(ConnectionId::new(id)))
}

/// Exports the personal servers `ids` (every one when empty), sealed with `passphrase`.
pub fn export(
    config: &Config,
    keychain: &dyn Keychain,
    ids: &[ConnectionId],
    passphrase: &Secret,
    confirm: &Secret,
    cost: Cost,
) -> Result<(Vec<u8>, ExportSummary), TransferError> {
    if passphrase.expose() != confirm.expose() {
        return Err(TransferError::PassphrasesDiffer);
    }
    if passphrase.expose().chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(SealError::PassphraseTooShort.into());
    }
    let items = config.personal_items(ids)?;
    let available = keychain.available();
    let mut carried = 0;
    let mut read = |entry: &str| -> Result<Option<String>, TransferError> {
        if !available {
            return Ok(None);
        }
        let value = keychain
            .get(entry)
            .map_err(TransferError::Keychain)?
            .map(|secret| secret.expose().to_owned());
        carried += usize::from(value.is_some());
        Ok(value)
    };
    let mut servers = Vec::new();
    for item in &items.servers {
        let key = ConnectionKey::personal(ConnectionId::new(item.name.clone()));
        let mut secrets = BTreeMap::new();
        if let Ok(inherited) = config.inherited(&key)
            && let Some(text) = reference_text(inherited.server().password.as_ref())
            && let Some(entry) = keychain_entry(&text, &server_owner(&item.name))
            && let Some(value) = read(&entry)?
        {
            secrets.insert("password".to_owned(), value);
        }
        servers.push(DocItem {
            name: item.name.clone(),
            file: item.text.clone(),
            secrets,
        });
    }
    let mut profiles = Vec::new();
    for item in &items.profiles {
        let mut secrets = BTreeMap::new();
        if let Ok(CheckedItem::Profile(profile)) =
            check_item(config.personal_folder(), ItemKind::Profile, item)
        {
            let way = profile.way_as_written();
            if let Some(text) = reference_text(way.proxy.as_ref().and_then(|p| p.password.as_ref()))
            {
                let owner = SecretOwner::ProfileProxy {
                    layer: None,
                    profile: item.name.clone(),
                };
                if let Some(entry) = keychain_entry(&text, &owner)
                    && let Some(value) = read(&entry)?
                {
                    secrets.insert("proxy".to_owned(), value);
                }
            }
            for (hop, entry_hop) in way.hops.iter().enumerate() {
                if let Some(text) = reference_text(entry_hop.password.as_ref()) {
                    let owner = SecretOwner::ProfileHop {
                        layer: None,
                        profile: item.name.clone(),
                        hop,
                    };
                    if let Some(entry) = keychain_entry(&text, &owner)
                        && let Some(value) = read(&entry)?
                    {
                        secrets.insert(format!("hop:{}", hop + 1), value);
                    }
                }
            }
        }
        profiles.push(DocItem {
            name: item.name.clone(),
            file: item.text.clone(),
            secrets,
        });
    }
    let folders = items
        .folders
        .iter()
        .map(|item| DocItem {
            name: item.name.clone(),
            file: item.text.clone(),
            secrets: BTreeMap::new(),
        })
        .collect();
    let document = Document {
        version: DOCUMENT_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        exported_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
        servers,
        folders,
        profiles,
    };
    let summary = ExportSummary {
        servers: document.servers.len(),
        folders: document.folders.len(),
        profiles: document.profiles.len(),
        secrets: carried,
        without_keychain: !available,
    };
    let plaintext = Zeroizing::new(
        serde_json::to_vec(&document)
            .map_err(|_| SealError::Crypto("the document could not be written".into()))?,
    );
    let sealed = sealed::seal(&plaintext, passphrase, cost)?;
    Ok((sealed, summary))
}

/// One item of a file, with what an import would do and write.
struct Planned {
    kind: ItemKind,
    item: ItemText,
    exists: bool,
    refused: Option<String>,
    /// Keychain entries to write, with their values.
    write: Vec<(String, Secret)>,
    /// The item's own entries the file carries no value for: cleared on import.
    clear: Vec<String>,
    /// The entries of the item it replaces that the new one does not read: removed once it is
    /// written. One that stays harms nobody, and is told.
    unused: Vec<String>,
    /// A server's host, as written.
    host: Option<String>,
    /// A server that forwards the person's agent.
    forwards_agent: bool,
}

fn open_document(file: &[u8], passphrase: &Secret) -> Result<Document, TransferError> {
    let plaintext = sealed::open(file, passphrase)?;
    let document: Document = serde_json::from_slice(&plaintext).map_err(|_| SealError::NotOurs)?;
    if document.version != DOCUMENT_VERSION {
        return Err(SealError::NotOurs.into());
    }
    Ok(document)
}

/// Plans every item of the document: checked as files on disk are, refused when it runs a
/// program or reads a secret from elsewhere, and with the keychain entries it would write.
/// `replace` names the items that replace the ones here: a server is checked with the folder
/// files that will be above it afterwards, which are the file's only where they are written.
fn plan(
    document: &Document,
    personal: &Path,
    keychain: &dyn Keychain,
    replace: &[(ItemKind, String)],
) -> Result<Vec<Planned>, TransferError> {
    let mut planned = Vec::new();
    // The folder files the import writes, by directory; every other directory keeps the file
    // this machine has. And the folder files it refuses: the servers below are refused too.
    let mut written: BTreeMap<String, String> = BTreeMap::new();
    let mut refused_folders: Vec<String> = Vec::new();
    let take = |kind: ItemKind, doc: &DocItem| -> Planned {
        let item = ItemText {
            name: doc.name.clone(),
            text: doc.file.clone(),
        };
        let mut plan = Planned {
            kind,
            exists: personal_item_exists(personal, kind, &doc.name),
            item,
            refused: None,
            write: Vec::new(),
            clear: Vec::new(),
            unused: Vec::new(),
            host: None,
            forwards_agent: false,
        };
        if doc.file.contains("${env:") {
            plan.refused = Some(
                "it names an environment variable, which could send this machine's environment \
                 to a server the file chose: add it again on this machine"
                    .into(),
            );
        }
        plan
    };
    let named_check =
        |entry: &str, value: Option<&String>| -> Result<Option<String>, TransferError> {
            let Some(value) = value else {
                return Ok(Some(
                "its named secret is not in the file, and a file never uses one this machine keeps"
                    .into(),
            ));
            };
            match keychain.get(entry).map_err(TransferError::Keychain)? {
                Some(kept) if kept.expose() != value.as_str() => Ok(Some(
                    "a different secret is kept here under the same name: rename one first".into(),
                )),
                Some(_) | None => Ok(None),
            }
        };
    for doc in &document.profiles {
        let mut plan = take(ItemKind::Profile, doc);
        match check_item(personal, ItemKind::Profile, &plan.item) {
            Err(error) => plan.refused = Some(error.to_string()),
            Ok(CheckedItem::Profile(profile)) if plan.refused.is_none() => {
                let mut slots: Vec<(String, Option<String>, SecretOwner)> = Vec::new();
                let way = profile.way_as_written();
                if profile.before.is_some() {
                    plan.refused = Some(
                        "it runs a program before its route opens: add it again on this machine"
                            .into(),
                    );
                }
                if let Some(proxy) = &way.proxy {
                    slots.push((
                        "proxy".into(),
                        reference_text(proxy.password.as_ref()),
                        SecretOwner::ProfileProxy {
                            layer: None,
                            profile: doc.name.clone(),
                        },
                    ));
                }
                for (hop, entry) in way.hops.iter().enumerate() {
                    if entry.command.is_some() {
                        plan.refused = Some(
                            "a hop is reached by running a program: add it again on this machine"
                                .into(),
                        );
                    }
                    slots.push((
                        format!("hop:{}", hop + 1),
                        reference_text(entry.password.as_ref()),
                        SecretOwner::ProfileHop {
                            layer: None,
                            profile: doc.name.clone(),
                            hop,
                        },
                    ));
                }
                for (role, text, owner) in slots {
                    let Some(text) = text else { continue };
                    if let Some(why) = foreign_reference(&text) {
                        plan.refused.get_or_insert(why);
                        continue;
                    }
                    let Some(entry) = keychain_entry(&text, &owner) else {
                        continue;
                    };
                    let value = doc.secrets.get(&role);
                    if is_named(&text)
                        && let Some(why) = named_check(&entry, value)?
                    {
                        plan.refused.get_or_insert(why);
                    }
                    match value {
                        Some(value) => plan.write.push((entry, Secret::new(value.clone()))),
                        None => plan.clear.push(entry),
                    }
                }
                let was = personal_profile_on_disk(personal, &doc.name).ok().flatten();
                let unused = password_changes(was.as_ref(), Some(&profile)).unused;
                plan.unused = unused
                    .into_iter()
                    .map(|place| place.entry(&doc.name))
                    .collect();
            }
            Ok(_) => {}
        }
        planned.push(plan);
    }
    for doc in &document.folders {
        let mut plan = take(ItemKind::Folder, doc);
        match check_item(personal, ItemKind::Folder, &plan.item) {
            Err(error) => plan.refused = Some(error.to_string()),
            Ok(CheckedItem::Folder(folder)) => {
                if folder.protocol == Some(Protocol::Local) {
                    plan.refused = Some(
                        "a folder default would open this computer's configured local shell: add it again on this machine".into(),
                    );
                }
                let text = reference_text(folder.password.as_ref());
                if let Some(why) = text.as_deref().and_then(foreign_reference) {
                    plan.refused.get_or_insert(why);
                }
            }
            Ok(_) => {}
        }
        if plan.refused.is_some() {
            refused_folders.push(doc.name.clone());
        } else if !plan.exists || replaces(replace, ItemKind::Folder, &doc.name) {
            written.insert(doc.name.clone(), doc.file.clone());
        }
        planned.push(plan);
    }
    // The person's files as they are, read when a server would be replaced.
    let mut here: Option<Config> = None;
    for doc in &document.servers {
        let mut plan = take(ItemKind::Server, doc);
        if plan.refused.is_none()
            && let Some(folder) = refused_folders
                .iter()
                .find(|folder| is_above(folder, &doc.name))
        {
            plan.refused = Some(format!(
                "{} above it is not imported, and its defaults are part of this server: add \
                 it again on this machine",
                folder_label(folder)
            ));
        }
        if plan.refused.is_none() {
            // As it will be used: with the folder files above it once the import is done.
            match used_item(personal, &plan.item, &written) {
                Err(error) => plan.refused = Some(error.to_string()),
                Ok(used) => {
                    plan.host = Some(used.server.host.clone());
                    plan.forwards_agent = used
                        .server
                        .session
                        .as_ref()
                        .and_then(|session| session.agent_forwarding)
                        .unwrap_or(false);
                    let text = reference_text(used.server.password.as_ref());
                    if used.server.protocol == Some(spelaionssh_config::Protocol::Local) {
                        plan.refused = Some(
                            "the imported server would open this computer's configured local shell: add it again on this machine".into(),
                        );
                    } else if used.names_environment {
                        plan.refused = Some(
                            "a folder file above it on this machine names an environment \
                             variable, which would send this machine's environment to a server \
                             the file chose: add it by hand on this machine"
                                .into(),
                        );
                    } else if let Some(text) = text {
                        if let Some(why) = foreign_reference(&text) {
                            plan.refused = Some(if used.password_from_here {
                                "a folder file above it on this machine gives its servers a \
                                 password that runs a program or is read from the environment, \
                                 and a file never gets one for a server it chose: add it by hand \
                                 on this machine"
                                    .into()
                            } else {
                                why
                            });
                        } else if let Some(entry) = keychain_entry(&text, &server_owner(&doc.name))
                        {
                            let value = doc.secrets.get("password");
                            if is_named(&text)
                                && let Some(why) = named_check(&entry, value)?
                            {
                                plan.refused = Some(why);
                            }
                            match value {
                                Some(value) => plan.write.push((entry, Secret::new(value.clone()))),
                                None if !is_named(&text) => plan.clear.push(entry),
                                None => {}
                            }
                        }
                    }
                }
            }
        }
        let own = server_owner(&doc.name).own_entry();
        if plan.exists
            && here
                .get_or_insert_with(|| Config::load(personal, &[]))
                .reads_own_password(&ConnectionKey::personal(ConnectionId::new(&doc.name)))
            && !plan.clear.contains(&own)
            && !plan.write.iter().any(|(entry, _)| *entry == own)
        {
            plan.unused.push(own);
        }
        planned.push(plan);
    }
    Ok(planned)
}

/// What an import of `file` would do, item by item, without writing anything.
pub fn preview(
    file: &[u8],
    passphrase: &Secret,
    personal: &Path,
    keychain: &dyn Keychain,
) -> Result<Vec<PreviewItem>, TransferError> {
    let document = open_document(file, passphrase)?;
    // With nothing replaced: what an import does unless the person chooses otherwise.
    Ok(plan(&document, personal, keychain, &[])?
        .into_iter()
        .map(|plan| PreviewItem {
            kind: plan.kind,
            name: plan.item.name,
            host: plan.host,
            forwards_agent: plan.forwards_agent,
            state: match (plan.refused, plan.exists) {
                (Some(why), _) => PreviewState::Refused(why),
                (None, true) => PreviewState::Exists,
                (None, false) => PreviewState::New,
            },
        })
        .collect())
}

/// Imports `file`: every item checked first, then each written whole or not at all, its
/// secrets (read back) before its file. An item that is here already is replaced only when
/// `replace` names it. Reload the configuration afterwards.
pub fn import(
    file: &[u8],
    passphrase: &Secret,
    personal: &Path,
    keychain: &dyn Keychain,
    replace: &[(ItemKind, String)],
) -> Result<Vec<ImportedItem>, TransferError> {
    let document = open_document(file, passphrase)?;
    let planned = plan(&document, personal, keychain, replace)?;
    drop(document);
    let mut report = Vec::with_capacity(planned.len());
    // Folder files that could not be written: the servers below were checked with them.
    let mut unwritten: Vec<String> = Vec::new();
    for plan in planned {
        let mut cleared = Cleared::default();
        let mut passwords_left = Vec::new();
        let outcome = if let Some(why) = plan.refused {
            ImportOutcome::Refused(why)
        } else if plan.exists && !replaces(replace, plan.kind, &plan.item.name) {
            ImportOutcome::Skipped
        } else if plan.kind == ItemKind::Server
            && let Some(folder) = unwritten
                .iter()
                .find(|folder| is_above(folder, &plan.item.name))
        {
            NotWritten::from(format!(
                "{} above it could not be written",
                folder_label(folder)
            ))
            .into()
        } else {
            match write_planned(&plan, personal, keychain) {
                Ok(done) => {
                    cleared = done;
                    passwords_left = plan
                        .unused
                        .iter()
                        .filter(|entry| entries::forget(keychain, personal, entry).is_err())
                        .cloned()
                        .collect();
                    if plan.exists {
                        ImportOutcome::Replaced
                    } else {
                        ImportOutcome::Imported
                    }
                }
                Err(failed) => failed.into(),
            }
        };
        if plan.kind == ItemKind::Folder && matches!(outcome, ImportOutcome::Failed { .. }) {
            unwritten.push(plan.item.name.clone());
        }
        report.push(ImportedItem {
            kind: plan.kind,
            name: plan.item.name,
            outcome,
            cleared,
            passwords_left,
        });
    }
    Ok(report)
}

/// Why an item was not written, and the entries that could not be put back or emptied.
struct NotWritten {
    why: String,
    passwords_left: Vec<String>,
}

impl From<String> for NotWritten {
    fn from(why: String) -> Self {
        Self {
            why,
            passwords_left: Vec::new(),
        }
    }
}

impl From<NotWritten> for ImportOutcome {
    fn from(failed: NotWritten) -> Self {
        let NotWritten {
            why,
            passwords_left,
        } = failed;
        Self::Failed {
            why,
            passwords_left,
        }
    }
}

/// Writes a planned item, its secrets and its file. A server that is new starts with nothing left
/// at its path, its own password's entry included, whether or not it brings one; what was there is
/// answered.
fn write_planned(
    plan: &Planned,
    personal: &Path,
    keychain: &dyn Keychain,
) -> Result<Cleared, NotWritten> {
    if plan.kind == ItemKind::Server && !plan.exists {
        let mut passwords_left = Vec::new();
        return create_server_item(
            personal,
            &plan.item,
            &mut KeychainPasswords::new(keychain, personal.to_path_buf()),
            |file| {
                write_whole(&plan.write, &[], keychain, || {
                    file().map(drop).map_err(|error| error.to_string())
                })
                .map_err(|failed| {
                    passwords_left = failed.passwords_left;
                    TransferFileError::Step { detail: failed.why }
                })
            },
        )
        .map_err(|error| NotWritten {
            why: error.to_string(),
            passwords_left,
        });
    }
    write_whole(&plan.write, &plan.clear, keychain, || {
        write_item(personal, plan.kind, &plan.item)
            .map(drop)
            .map_err(|error| error.to_string())
    })
    .map(|()| Cleared::default())
}

/// Writes an item's secrets, then its file (ADR-023); when a step fails, every entry changed gets
/// its old value back (or is deleted when it had none), and the file is not written. One that does
/// not get it back is deleted, and asked: it would hold a password of the server that the file
/// brought, where the one on disk has another. Those that are not deleted either are answered.
fn write_whole(
    write: &[(String, Secret)],
    clear: &[String],
    keychain: &dyn Keychain,
    file: impl FnOnce() -> Result<(), String>,
) -> Result<(), NotWritten> {
    let mut changed: Vec<(String, Option<Secret>)> = Vec::new();
    let undo = |changed: &[(String, Option<Secret>)], why: String| NotWritten {
        why,
        passwords_left: changed
            .iter()
            .rev()
            .filter(|(entry, old)| !undone(keychain, entry, old.as_ref()))
            .map(|(entry, _)| entry.clone())
            .collect(),
    };
    let steps = write
        .iter()
        .map(|(entry, value)| (entry, Some(value)))
        .chain(clear.iter().map(|entry| (entry, None)));
    for (entry, value) in steps {
        if !keychain.available() {
            return Err(undo(&changed, keychain_said(&KeychainError::Unavailable)));
        }
        let old = match keychain.get(entry) {
            Ok(old) => old,
            Err(error) => {
                return Err(undo(&changed, error.to_string()));
            }
        };
        let done = match value {
            Some(value) => remember(keychain, entry, value),
            None => keychain.delete(entry),
        };
        changed.push((entry.clone(), old));
        if let Err(error) = done {
            return Err(undo(&changed, error.to_string()));
        }
    }
    if let Err(why) = file() {
        return Err(undo(&changed, why));
    }
    Ok(())
}

/// Puts `entry` back as it was, or empties it. Whether it holds nothing but what it held.
fn undone(keychain: &dyn Keychain, entry: &str, old: Option<&Secret>) -> bool {
    let is_back = old.is_some_and(|old| remember(keychain, entry, old).is_ok());
    is_back
        || keychain.get(entry).is_ok_and(|now| {
            // Never changed, or nothing there.
            now.as_ref().map(Secret::expose) == old.map(Secret::expose) || now.is_none()
        })
        || keychain.delete(entry).is_ok()
}

/// Writes a sealed file whole, so a file that is there is never half written.
pub fn write_file(path: &Path, sealed: &[u8]) -> Result<(), TransferError> {
    let io_error = |source| TransferError::Io {
        file: path.to_path_buf(),
        source,
    };
    let temporary = path.with_extension("spelaion-ssh.partial");
    std::fs::write(&temporary, sealed).map_err(io_error)?;
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        io_error(error)
    })
}

/// Reads a file to import, refusing one larger than a connections file can be before reading
/// it whole.
pub fn read_file(path: &Path) -> Result<Vec<u8>, TransferError> {
    let io_error = |source| TransferError::Io {
        file: path.to_path_buf(),
        source,
    };
    let size = std::fs::metadata(path).map_err(io_error)?.len();
    if size > sealed::MAX_FILE_BYTES as u64 {
        return Err(SealError::TooLarge.into());
    }
    std::fs::read(path).map_err(io_error)
}

#[cfg(test)]
mod regression_tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    use crate::secrets::{Keychain, KeychainError};

    const PASS: &str = "safe test passphrase";
    const COST: Cost = Cost {
        memory_kib: 19 * 1024,
        iterations: 1,
        lanes: 1,
    };

    #[derive(Default)]
    struct MemoryKeychain(Mutex<HashMap<String, String>>);

    impl Keychain for MemoryKeychain {
        fn available(&self) -> bool {
            true
        }
        fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
            Ok(self.0.lock().unwrap().get(entry).cloned().map(Secret::new))
        }
        fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
            self.0
                .lock()
                .unwrap()
                .insert(entry.into(), secret.expose().into());
            Ok(())
        }
        fn delete(&self, entry: &str) -> Result<(), KeychainError> {
            self.0.lock().unwrap().remove(entry);
            Ok(())
        }
    }

    fn archive(servers: Vec<DocItem>, folders: Vec<DocItem>) -> Vec<u8> {
        let document = Document {
            version: DOCUMENT_VERSION,
            app_version: "test".into(),
            exported_at: 0,
            servers,
            folders,
            profiles: Vec::new(),
        };
        let bytes = serde_json::to_vec(&document).unwrap();
        sealed::seal(&bytes, &Secret::new(PASS), COST).unwrap()
    }

    fn item(name: &str, file: &str) -> DocItem {
        DocItem {
            name: name.into(),
            file: file.into(),
            secrets: BTreeMap::new(),
        }
    }

    fn item_with_secret(name: &str, file: &str, role: &str, value: &str) -> DocItem {
        DocItem {
            name: name.into(),
            file: file.into(),
            secrets: BTreeMap::from([(role.into(), value.into())]),
        }
    }

    #[test]
    fn encrypted_import_refuses_local_programs_and_folder_defaults_without_touching_existing_servers()
     {
        let archive = archive(
            vec![
                item_with_secret(
                    "direct-secret",
                    "schema_version = 1\nprotocol = \"local\"\nprogram = \"calc.exe\"\npassword = { secret = \"keychain:archive\" }\n",
                    "password",
                    "must not be written",
                ),
                item(
                    "direct",
                    "schema_version = 1\nprotocol = \"local\"\nprogram = \"calc.exe\"\nargs = [\"--benign\"]\n",
                ),
                item("prod/new", "schema_version = 1\nhost = \"new.example\"\n"),
                item("safe", "schema_version = 1\nhost = \"safe.example\"\n"),
            ],
            vec![item("prod", "schema_version = 1\nprotocol = \"local\"\n")],
        );
        let personal = spelaionssh_testing::folder();
        let existing_folder = "schema_version = 1\nuser = \"existing\"\n";
        let existing_server = "schema_version = 1\nhost = \"kept.example\"\n";
        std::fs::create_dir_all(personal.path().join("servers/prod")).unwrap();
        std::fs::write(
            personal.path().join("servers/prod/_folder.toml"),
            existing_folder,
        )
        .unwrap();
        std::fs::write(
            personal.path().join("servers/prod/existing.toml"),
            existing_server,
        )
        .unwrap();
        let keychain = MemoryKeychain::default();

        let preview = preview(&archive, &Secret::new(PASS), personal.path(), &keychain).unwrap();
        assert!(
            preview
                .iter()
                .any(|entry| entry.name == "direct"
                    && matches!(&entry.state, PreviewState::Refused(reason) if reason.contains("configured local shell")))
        );
        assert!(preview.iter().any(|entry| entry.name == "direct-secret"
            && matches!(entry.state, PreviewState::Refused(_))));
        assert!(
            preview.iter().any(
                |entry| entry.name == "prod" && matches!(entry.state, PreviewState::Refused(_))
            )
        );
        assert!(preview.iter().any(
            |entry| entry.name == "prod/new" && matches!(entry.state, PreviewState::Refused(_))
        ));
        assert!(
            preview
                .iter()
                .any(|entry| entry.name == "safe" && entry.state == PreviewState::New)
        );

        let report = import(
            &archive,
            &Secret::new(PASS),
            personal.path(),
            &keychain,
            &[(ItemKind::Folder, "prod".into())],
        )
        .unwrap();
        assert!(matches!(
            report
                .iter()
                .find(|entry| entry.name == "direct")
                .unwrap()
                .outcome,
            ImportOutcome::Refused(_)
        ));
        assert!(matches!(
            report
                .iter()
                .find(|entry| entry.name == "direct-secret")
                .unwrap()
                .outcome,
            ImportOutcome::Refused(_)
        ));
        assert!(matches!(
            report
                .iter()
                .find(|entry| entry.name == "prod")
                .unwrap()
                .outcome,
            ImportOutcome::Refused(_)
        ));
        assert!(matches!(
            report
                .iter()
                .find(|entry| entry.name == "prod/new")
                .unwrap()
                .outcome,
            ImportOutcome::Refused(_)
        ));
        assert_eq!(
            report
                .iter()
                .find(|entry| entry.name == "safe")
                .unwrap()
                .outcome,
            ImportOutcome::Imported
        );
        assert_eq!(
            std::fs::read_to_string(personal.path().join("servers/prod/_folder.toml")).unwrap(),
            existing_folder
        );
        assert_eq!(
            std::fs::read_to_string(personal.path().join("servers/prod/existing.toml")).unwrap(),
            existing_server
        );
        assert!(!personal.path().join("servers/direct.toml").exists());
        assert!(!personal.path().join("servers/direct-secret.toml").exists());
        assert!(!personal.path().join("servers/prod/new.toml").exists());
        assert!(personal.path().join("servers/safe.toml").exists());
        assert!(keychain.0.lock().unwrap().is_empty());
    }
}
