//! The keys and agents page (AUTH-9, SSH-135): the person's key files and the agents the app
//! finds, translated for the page. What crosses is paths, algorithms, public fingerprints and
//! the comments an agent keeps: never a private key, never a passphrase. The rules (which keys
//! are listed, how a key is loaded into an agent) are the core's and the transport's.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::expand_home;
use spelaionssh_core::keys::{KeyEntry, canonical};
use spelaionssh_core::{
    AgentKey, AgentKind, AgentState, KeyCurve, KeyDescription, KeyFile, KeyFileFormat, KeyFormats,
    KeyKind, NewKey, OpensshKdf, PpkKdf, PublicFormat, RSA_SIZES, Secret, add_key_file,
    agent_state, change_comment, change_passphrase, default_comment, generate, load_key,
    public_line, save_as_openssh, save_as_ppk, save_public_key,
};
use spelaionssh_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::error::{CmdResult, CommandError};
use crate::prompts::SecretText;
use crate::sessions::Sessions;

/// An agent the app looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AgentKindItem {
    /// The agent of `$SSH_AUTH_SOCK` (Linux, macOS).
    SshAgent,
    /// Windows' OpenSSH agent (the `ssh-agent` service).
    OpenSsh,
    Pageant,
}

impl From<AgentKind> for AgentKindItem {
    fn from(kind: AgentKind) -> Self {
        match kind {
            AgentKind::SshAgent => Self::SshAgent,
            AgentKind::OpenSsh => Self::OpenSsh,
            AgentKind::Pageant => Self::Pageant,
        }
    }
}

impl From<AgentKindItem> for AgentKind {
    fn from(kind: AgentKindItem) -> Self {
        match kind {
            AgentKindItem::SshAgent => Self::SshAgent,
            AgentKindItem::OpenSsh => Self::OpenSsh,
            AgentKindItem::Pageant => Self::Pageant,
        }
    }
}

/// A key file's public part, or why the page cannot show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum KeyFileItem {
    Read {
        algorithm: String,
        /// "Ed25519", "ECDSA P-384", "RSA 3072", "ML-DSA-44 + Ed25519".
        key_type: String,
        fingerprint: String,
        /// A post-quantum hybrid key (ADR-029): Pageant and KeePassXC cannot hold it.
        hybrid: bool,
    },
    Missing,
    Unreadable,
}

/// A key file, as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyItem {
    pub path: String,
    pub file: KeyFileItem,
    /// The servers that name it, by name.
    pub servers: Vec<String>,
    /// Tried when a server names no key.
    pub default: bool,
    /// The person added it to the page: it can be removed from the list.
    pub added: bool,
    /// Unlocked until the app closes now.
    pub unlocked: bool,
    /// Its passphrase is remembered in the system keychain: it can be forgotten.
    pub in_keychain: bool,
    /// The agents that hold it now, by its fingerprint.
    pub in_agents: Vec<AgentKindItem>,
}

/// A key an agent holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentKeyItem {
    pub algorithm: String,
    pub fingerprint: String,
    pub comment: String,
    pub certificate: bool,
}

/// What an agent said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum AgentStateItem {
    Answering { keys: Vec<AgentKeyItem> },
    NotRunning { why: String },
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentItem {
    pub kind: AgentKindItem,
    pub state: AgentStateItem,
}

/// The whole page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeysPage {
    pub keys: Vec<KeyItem>,
    pub agents: Vec<AgentItem>,
}

fn agent_key(key: &AgentKey) -> AgentKeyItem {
    AgentKeyItem {
        algorithm: key.algorithm.clone(),
        fingerprint: key.fingerprint.clone(),
        comment: key.comment.clone(),
        certificate: key.certificate,
    }
}

fn agent_state_item(state: AgentState) -> AgentStateItem {
    match state {
        AgentState::Answering { keys } => AgentStateItem::Answering {
            keys: keys.iter().map(agent_key).collect(),
        },
        AgentState::NotRunning { why } => AgentStateItem::NotRunning { why },
        AgentState::Failed { message } => AgentStateItem::Failed { message },
    }
}

/// The page from the core's keys and what each agent said.
fn page(keys: Vec<KeyEntry>, agents: Vec<(AgentKind, AgentState)>) -> KeysPage {
    let agents: Vec<AgentItem> = agents
        .into_iter()
        .map(|(kind, state)| AgentItem {
            kind: kind.into(),
            state: agent_state_item(state),
        })
        .collect();
    let keys = keys
        .into_iter()
        .map(|entry| {
            let file = match entry.file {
                KeyFile::Read {
                    algorithm,
                    key_type,
                    fingerprint,
                    hybrid,
                } => KeyFileItem::Read {
                    algorithm,
                    key_type,
                    fingerprint,
                    hybrid,
                },
                KeyFile::Missing => KeyFileItem::Missing,
                KeyFile::Unreadable => KeyFileItem::Unreadable,
            };
            let in_agents = match &file {
                KeyFileItem::Read { fingerprint, .. } => agents
                    .iter()
                    .filter(|agent| match &agent.state {
                        AgentStateItem::Answering { keys } => {
                            keys.iter().any(|key| &key.fingerprint == fingerprint)
                        }
                        AgentStateItem::NotRunning { .. } | AgentStateItem::Failed { .. } => false,
                    })
                    .map(|agent| agent.kind)
                    .collect(),
                KeyFileItem::Missing | KeyFileItem::Unreadable => Vec::new(),
            };
            KeyItem {
                path: entry.path.display().to_string(),
                file,
                servers: entry.servers,
                default: entry.default,
                added: entry.added,
                unlocked: entry.unlocked,
                in_keychain: entry.in_keychain,
                in_agents,
            }
        })
        .collect();
    KeysPage { keys, agents }
}

/// The page's keys, with the files as they are now, and every agent of this system.
#[command]
pub async fn keys_page(state: State<'_, Option<Sessions>>) -> CmdResult<KeysPage> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let keys = sessions.keys_now()?;
    let mut agents = Vec::new();
    for kind in AgentKind::on_this_system() {
        agents.push((kind, agent_state(kind).await));
    }
    Ok(page(keys, agents))
}

/// Locks one key unlocked until the app closes: the next connection that names it asks for its
/// passphrase again. Returns whether it was unlocked.
#[command]
pub async fn lock_key(path: String, state: State<'_, Option<Sessions>>) -> CmdResult<bool> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let unlocked = sessions.prompts.unlocked_keys();
    let key = canonical(Path::new(&path));
    let was = unlocked.is_unlocked(&key);
    unlocked.forget(&key);
    Ok(was)
}

/// Adds a key file to the page's list (`ssh/keys.toml`), as typed (`~/` is the home folder).
#[command]
pub async fn add_key(path: String) -> CmdResult<()> {
    let personal = spelaionssh_config::personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    spelaionssh_config::add_key_file(&personal, &path)
        .map(|_| ())
        .map_err(|error| crate::reasons::not_saved(crate::reasons::added_keys(error)))
}

/// Removes a key file the person added from the page's list; the file itself is not touched.
#[command]
pub async fn remove_key(path: String) -> CmdResult<()> {
    let personal = spelaionssh_config::personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    spelaionssh_config::remove_key_file(&personal, Path::new(&path))
        .map(|_| ())
        .map_err(|error| crate::reasons::not_saved(crate::reasons::added_keys(error)))
}

/// "Forget passphrase": deletes the key's passphrase from the system keychain. The next
/// connection that needs the key asks for it.
#[command]
pub async fn forget_key_passphrase(
    path: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    sessions
        .prompts
        .forget_passphrase_in_keychain(Path::new(&path))
        .map_err(|error| crate::reasons::not_saved(crate::reasons::keychain(error)))
}

/// Loads one of the page's keys into `agent`, asking in this window for its passphrase if it
/// has one. The page asked the person first, naming the agent. Only a key the page lists can be
/// loaded.
#[command]
pub async fn load_key_into_agent(
    path: String,
    agent: AgentKindItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let path = PathBuf::from(path);
    if !sessions.keys_now()?.iter().any(|entry| entry.path == path) {
        return Err(CommandError::KeyNotLoaded {
            reason: crate::reasons::ReasonItem::KeyNotListed {
                path: path.display().to_string(),
            },
        });
    }
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, name);
    add_key_file(agent.into(), &path, &interaction)
        .await
        .map_err(|error| crate::reasons::agent(error).into_error(crate::reasons::key_not_loaded))
}

/// A key file could not be made or changed: the transport's reason, which never holds a
/// passphrase or a key.
fn key_file_failed(error: spelaionssh_core::KeyFileError) -> CommandError {
    crate::reasons::not_saved(crate::reasons::key_file(error))
}

/// A passphrase the page sent, or none: an empty one is none.
fn passphrase(text: Option<SecretText>) -> Option<Secret> {
    text.map(SecretText::into_secret)
        .filter(|secret| !secret.expose().is_empty())
}

/// The names "Generate a key…" proposes, by the key's type, as `ssh-keygen` names them.
const KEY_STEMS: [&str; 4] = ["id_ed25519", "id_ecdsa", "id_rsa", "id_mldsa44_ed25519"];

/// Where "Generate a key…" proposes to write a key named `stem` (`id_ed25519`, `id_ecdsa`,
/// `id_rsa` or `id_mldsa44_ed25519`, by its type): the first of `~/.ssh/<stem>`, `~/.ssh/<stem>_2`… that does not
/// exist, with its `.pub`, `.ppk` and `.rfc4716.pub`, as the person reads it. Another stem is
/// taken as `id_ed25519`.
#[command]
pub async fn suggested_key_path(stem: String) -> CmdResult<String> {
    Ok(suggested_path(&stem, |shown| {
        let path = expand_home(shown);
        [".pub", ".ppk", ".rfc4716.pub"].iter().any(|suffix| {
            let mut other = path.clone().into_os_string();
            other.push(suffix);
            PathBuf::from(other).exists()
        }) || path.exists()
    }))
}

fn suggested_path(stem: &str, taken: impl Fn(&str) -> bool) -> String {
    let stem = KEY_STEMS
        .iter()
        .find(|known| **known == stem)
        .copied()
        .unwrap_or(KEY_STEMS[0]);
    let first = format!("~/.ssh/{stem}");
    if !taken(&first) {
        return first;
    }
    (2..1000)
        .map(|n| format!("~/.ssh/{stem}_{n}"))
        .find(|shown| !taken(shown))
        .unwrap_or(first)
}

/// What "Generate a key…" proposes, and the bounds of its advanced settings: the core's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyDefaultsItem {
    /// `user@host` of this machine.
    pub comment: String,
    pub rsa_sizes: Vec<u32>,
    pub bcrypt_rounds: u32,
    pub max_bcrypt_rounds: u32,
    pub argon2_memory_kib: u32,
    pub max_argon2_memory_kib: u32,
    pub max_argon2_passes: u32,
    pub argon2_parallelism: u32,
    pub max_argon2_parallelism: u32,
}

#[command]
pub async fn key_generator_defaults() -> CmdResult<KeyDefaultsItem> {
    Ok(KeyDefaultsItem {
        comment: default_comment(),
        rsa_sizes: RSA_SIZES.to_vec(),
        bcrypt_rounds: OpensshKdf::DEFAULT_ROUNDS,
        max_bcrypt_rounds: OpensshKdf::MAX_ROUNDS,
        argon2_memory_kib: PpkKdf::DEFAULT_MEMORY_KIB,
        max_argon2_memory_kib: PpkKdf::MAX_MEMORY_KIB,
        max_argon2_passes: PpkKdf::MAX_PASSES,
        argon2_parallelism: PpkKdf::DEFAULT_PARALLELISM,
        max_argon2_parallelism: PpkKdf::MAX_PARALLELISM,
    })
}

/// "Browse…": the system's dialog to choose a file to open (`save: false`) or to write
/// (`save: true`), starting at `start` (`~/` is the home folder). `None` when the person closed
/// it. The path chosen goes back to the field, where the person sees it before anything is done.
#[command]
pub async fn browse_key_file(
    start: String,
    save: bool,
    window: WebviewWindow,
) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let start = expand_home(start.trim());
    let mut dialog = window.dialog().file().set_parent(&window);
    let folder = if start.is_dir() {
        Some(start.clone())
    } else {
        start.parent().map(Path::to_path_buf)
    };
    if let Some(folder) = folder.filter(|folder| folder.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    if save
        && !start.is_dir()
        && let Some(name) = start.file_name()
    {
        dialog = dialog.set_file_name(name.to_string_lossy());
    }
    let chosen = tauri::async_runtime::spawn_blocking(move || {
        if save {
            dialog.blocking_save_file()
        } else {
            dialog.blocking_pick_file()
        }
    })
    .await
    .map_err(|error| {
        crate::reasons::not_saved(crate::reasons::io(
            &start,
            &std::io::Error::other(error.to_string()),
        ))
    })?;
    Ok(chosen
        .and_then(|file| file.into_path().ok())
        .map(|path| path.display().to_string()))
}

/// An ECDSA key's curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum KeyCurveItem {
    P256,
    P384,
    P521,
}

impl From<KeyCurveItem> for KeyCurve {
    fn from(curve: KeyCurveItem) -> Self {
        match curve {
            KeyCurveItem::P256 => Self::P256,
            KeyCurveItem::P384 => Self::P384,
            KeyCurveItem::P521 => Self::P521,
        }
    }
}

/// The kind of key to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KeyKindItem {
    Ed25519,
    Ecdsa {
        curve: KeyCurveItem,
    },
    Rsa {
        bits: u32,
    },
    /// `ssh-mldsa44-ed25519`, the post-quantum hybrid key (ADR-029).
    Mldsa44Ed25519,
}

impl From<KeyKindItem> for KeyKind {
    fn from(kind: KeyKindItem) -> Self {
        match kind {
            KeyKindItem::Ed25519 => Self::Ed25519,
            KeyKindItem::Ecdsa { curve } => Self::Ecdsa(curve.into()),
            KeyKindItem::Rsa { bits } => Self::Rsa { bits },
            KeyKindItem::Mldsa44Ed25519 => Self::MlDsa44Ed25519,
        }
    }
}

/// The files to save a new key as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyFormatsItem {
    pub openssh: bool,
    pub ppk: bool,
    pub public_openssh: bool,
    pub public_rfc4716: bool,
}

/// What "Generate a key…" asks for, past the path and the passphrase.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NewKeyItem {
    pub kind: KeyKindItem,
    pub comment: String,
    pub formats: KeyFormatsItem,
    pub bcrypt_rounds: u32,
    pub argon2_memory_kib: u32,
    /// `null`: the passes that take about 100 ms on this machine, as PuTTY chooses them.
    pub argon2_passes: Option<u32>,
    pub argon2_parallelism: u32,
}

impl From<NewKeyItem> for NewKey {
    fn from(item: NewKeyItem) -> Self {
        Self {
            kind: item.kind.into(),
            comment: item.comment,
            formats: KeyFormats {
                openssh: item.formats.openssh,
                ppk: item.formats.ppk,
                public_openssh: item.formats.public_openssh,
                public_rfc4716: item.formats.public_rfc4716,
            },
            openssh_kdf: OpensshKdf {
                rounds: item.bcrypt_rounds,
            },
            ppk_kdf: PpkKdf {
                memory_kib: item.argon2_memory_kib,
                passes: item.argon2_passes,
                parallelism: item.argon2_parallelism,
            },
        }
    }
}

/// What can be shown of a key: its public parts only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyDescriptionItem {
    /// "Ed25519", "ECDSA P-384", "RSA 3072", "ML-DSA-44 + Ed25519".
    pub key_type: String,
    /// A post-quantum hybrid key (ADR-029): Pageant and KeePassXC cannot hold it, and PuTTY's
    /// format has none.
    pub hybrid: bool,
    pub sha256: String,
    pub md5: String,
    pub randomart: String,
    pub public_line: String,
    pub comment: String,
}

impl From<KeyDescription> for KeyDescriptionItem {
    fn from(description: KeyDescription) -> Self {
        Self {
            hybrid: description.key_type.is_hybrid(),
            key_type: description.key_type.to_string(),
            sha256: description.sha256,
            md5: description.md5,
            randomart: description.randomart,
            public_line: description.public_line,
            comment: description.comment,
        }
    }
}

/// A key made and written: its private file's path as written, and its public line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MadeKeyItem {
    pub path: String,
    pub public_line: String,
}

/// A new key: the files written, in order, and what it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedKeyItem {
    /// The private key's file the page lists: the OpenSSH one, or the PuTTY one alone.
    pub path: String,
    pub files: Vec<String>,
    pub description: KeyDescriptionItem,
}

/// "Generate a key…" (AUTH-9, SSH-265): a new key of `request`'s kind at `path` (`~/` is the
/// home folder), with `passphrase` or none, in the formats asked for. Nothing existing is
/// written over. The private file is added to the page's list.
#[command]
pub async fn generate_key_file(
    path: String,
    passphrase: Option<SecretText>,
    request: NewKeyItem,
) -> CmdResult<GeneratedKeyItem> {
    let file = expand_home(path.trim());
    let passphrase = self::passphrase(passphrase);
    if let Some(folder) = file
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        make_private_folder(folder)?;
    }
    let request = NewKey::from(request);
    let made = tauri::async_runtime::spawn_blocking(move || {
        generate(&file, passphrase.as_ref(), &request)
    })
    .await
    .map_err(|error| panicked(&error))?
    .map_err(key_file_failed)?;
    let listed = made.files.first().cloned().unwrap_or_default();
    remember_on_page(&listed)?;
    Ok(GeneratedKeyItem {
        path: listed.display().to_string(),
        files: made
            .files
            .iter()
            .map(|file| file.display().to_string())
            .collect(),
        description: made.description.into(),
    })
}

/// A blocking task of a command that ended without an answer.
fn panicked(error: &tauri::Error) -> CommandError {
    crate::reasons::not_saved(crate::reasons::key_file(
        spelaionssh_core::KeyFileError::Io {
            path: String::new(),
            message: error.to_string(),
        },
    ))
}

/// A key file's format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum KeyFileFormatItem {
    OpenSsh,
    Ppk,
    Other,
}

/// A key loaded to inspect or convert it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LoadedKeyItem {
    pub path: String,
    pub format: KeyFileFormatItem,
    pub encrypted: bool,
    pub description: KeyDescriptionItem,
}

/// "Load a key…" (SSH-265): reads the key at `path` (`~/` is the home folder; OpenSSH, PuTTY,
/// PEM or PKCS#8) with `passphrase`, and describes it. Nothing is written.
#[command]
pub async fn load_key_file(
    path: String,
    passphrase: Option<SecretText>,
) -> CmdResult<LoadedKeyItem> {
    let file = expand_home(path.trim());
    let passphrase = self::passphrase(passphrase);
    let shown = file.display().to_string();
    let loaded = tauri::async_runtime::spawn_blocking(move || load_key(&file, passphrase.as_ref()))
        .await
        .map_err(|error| panicked(&error))?
        .map_err(key_file_failed)?;
    Ok(LoadedKeyItem {
        path: shown,
        format: match loaded.format {
            KeyFileFormat::OpenSsh => KeyFileFormatItem::OpenSsh,
            KeyFileFormat::Ppk => KeyFileFormatItem::Ppk,
            KeyFileFormat::Other => KeyFileFormatItem::Other,
        },
        encrypted: loaded.encrypted,
        description: loaded.description.into(),
    })
}

/// "Change comment…": rewrites the key at `path` with `comment`, in its own format and with the
/// same passphrase, once `passphrase` opens it; its `.pub` too. The file is replaced only once
/// what was written reads back.
#[command]
pub async fn change_key_comment(
    path: String,
    passphrase: Option<SecretText>,
    comment: String,
) -> CmdResult<KeyDescriptionItem> {
    let passphrase = self::passphrase(passphrase);
    tauri::async_runtime::spawn_blocking(move || {
        change_comment(Path::new(&path), passphrase.as_ref(), &comment)
    })
    .await
    .map_err(|error| panicked(&error))?
    .map(KeyDescriptionItem::from)
    .map_err(key_file_failed)
}

/// "Save as PuTTY…": writes the key at `from` as a PuTTY key (version 3, PuTTY's Argon2
/// defaults) at `to` (`~/` is the home folder), with the same passphrase; nothing existing is
/// written over. The new file is added to the page's list.
#[command]
pub async fn save_key_as_ppk(
    from: String,
    passphrase: Option<SecretText>,
    to: String,
) -> CmdResult<MadeKeyItem> {
    let file = expand_home(to.trim());
    let passphrase = self::passphrase(passphrase);
    let written = file.clone();
    let description = tauri::async_runtime::spawn_blocking(move || {
        save_as_ppk(
            Path::new(&from),
            passphrase.as_ref(),
            &written,
            PpkKdf::default(),
        )
    })
    .await
    .map_err(|error| panicked(&error))?
    .map_err(key_file_failed)?;
    remember_on_page(&file)?;
    Ok(MadeKeyItem {
        path: file.display().to_string(),
        public_line: description.public_line,
    })
}

/// A public key's format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PublicFormatItem {
    OpenSsh,
    Rfc4716,
}

/// "Save public key as…": writes the public key `line` at `to` (`~/` is the home folder) in
/// `format`; nothing existing is written over. Returns the path written.
#[command]
pub async fn save_public_key_as(
    line: String,
    to: String,
    format: PublicFormatItem,
) -> CmdResult<String> {
    let file = expand_home(to.trim());
    let format = match format {
        PublicFormatItem::OpenSsh => PublicFormat::OpenSsh,
        PublicFormatItem::Rfc4716 => PublicFormat::Rfc4716,
    };
    save_public_key(&line, &file, format).map_err(key_file_failed)?;
    Ok(file.display().to_string())
}

/// Makes the folder a key goes in when it is missing: on Unix readable by its owner alone, as
/// `ssh` wants `~/.ssh`.
fn make_private_folder(folder: &Path) -> CmdResult<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(folder)
        .map_err(|error| crate::reasons::not_saved(crate::reasons::io(folder, &error)))
}

/// Lists a key file on the page, unless it is listed already.
fn remember_on_page(file: &Path) -> CmdResult<()> {
    let personal = spelaionssh_config::personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    spelaionssh_config::add_key_file(&personal, &file.display().to_string())
        .map(|_| ())
        .map_err(|error| crate::reasons::not_saved(crate::reasons::added_keys(error)))
}

/// "Copy public key": the key's public line (`ssh-ed25519 AAAA… comment`), read from its file
/// or its `.pub`. A key whose public half needs its passphrase is refused, saying so.
#[command]
pub async fn key_public_line(path: String) -> CmdResult<String> {
    public_line(Path::new(&path)).map_err(key_file_failed)
}

/// "Change passphrase…": rewrites the key with `next` (or none), once `current` opens it. The file
/// is replaced only once what was written reads back with the new one.
#[command]
pub async fn change_key_passphrase(
    path: String,
    current: Option<SecretText>,
    next: Option<SecretText>,
) -> CmdResult<()> {
    change_passphrase(
        Path::new(&path),
        passphrase(current).as_ref(),
        passphrase(next).as_ref(),
    )
    .map_err(key_file_failed)
}

/// "Save as OpenSSH…": writes a PuTTY `.ppk` key as an OpenSSH file at `to` (`~/` is the home
/// folder), with the same passphrase; nothing existing is written over. The new file is added to
/// the page's list.
#[command]
pub async fn save_key_as_openssh(
    from: String,
    passphrase: Option<SecretText>,
    to: String,
) -> CmdResult<MadeKeyItem> {
    let file = expand_home(to.trim());
    let line = save_as_openssh(
        Path::new(&from),
        self::passphrase(passphrase).as_ref(),
        &file,
    )
    .map_err(key_file_failed)?;
    remember_on_page(&file)?;
    Ok(MadeKeyItem {
        path: file.display().to_string(),
        public_line: line,
    })
}

/// "Install on a server…": adds the key's public line to the login account's
/// `authorized_keys` on `server`, once (`Core::install_public_key`). The page asked the person
/// first, naming the server and the account, twice on a guarded environment; this is a command
/// of the window only, never offered to an agent. Returns whether a line was added.
#[command]
pub async fn install_key_on_server(
    path: String,
    server: crate::connections::ConnectionKeyItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<bool> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let line = public_line(Path::new(&path)).map_err(key_file_failed)?;
    let core = sessions.reloaded_core()?;
    let key: spelaionssh_core::ConnectionKey = server.into();
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, key.id.to_string());
    core.install_public_key(&key, &line, interaction)
        .await
        .map_err(|error| crate::reasons::files(error).into_error(crate::reasons::not_saved))
}

#[cfg(test)]
mod tests {
    use super::*;
    use spelaionssh_core::keys::keys;
    use spelaionssh_core::{Config, Prompts};

    /// A throwaway key, made for this test only: no server accepts it.
    const PRIVATE: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACAWWekuWQ7nmB5ctxtB9idk86M6JxK/qtqtRacUyuZC3wAAAJDcTR1J3E0d
SQAAAAtzc2gtZWQyNTUxOQAAACAWWekuWQ7nmB5ctxtB9idk86M6JxK/qtqtRacUyuZC3w
AAAEBovqwECpAeVnvIj4w7vzwWeOhmFHfLqf3mv0ZRtWIeFxZZ6S5ZDueYHly3G0H2J2Tz
ozonEr+q2q1FpxTK5kLfAAAAB2ZpeHR1cmUBAgMEBQY=
-----END OPENSSH PRIVATE KEY-----
";
    const FINGERPRINT: &str = "SHA256:uHgbEYKU2vKt120g7TukYNWDsOS5v47hQTMo0Tt/il4";

    /// What crosses to the page holds the key's path and public fingerprint, and nothing of its
    /// private part: not a line of the file, not its header.
    #[test]
    fn no_private_key_material_crosses_to_the_page() {
        let dir = std::env::temp_dir().join(format!("spelaion-keys-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("servers")).unwrap();
        let key = dir.join("id_fixture");
        std::fs::write(&key, PRIVATE).unwrap();
        std::fs::write(
            dir.join("servers").join("web.toml"),
            format!(
                "schema_version = 1\nname = \"Web\"\nhost = \"h\"\nuser = \"u\"\n\
                 auth = [\"key\"]\nidentity_file = '{}'\n",
                key.display()
            ),
        )
        .unwrap();
        let config = Config::load(&dir, &[]);
        let agents = vec![(
            AgentKind::SshAgent,
            AgentState::Answering {
                keys: vec![AgentKey {
                    algorithm: "ssh-ed25519".into(),
                    fingerprint: FINGERPRINT.into(),
                    comment: "fixture".into(),
                    certificate: false,
                }],
            },
        )];
        let shown = page(keys(&config, &Prompts::new()), agents);
        let json = serde_json::to_string(&shown).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        let item = shown
            .keys
            .iter()
            .find(|item| item.path == key.display().to_string())
            .expect("the key is listed");
        assert_eq!(
            item.file,
            KeyFileItem::Read {
                algorithm: "ssh-ed25519".into(),
                key_type: "Ed25519".into(),
                fingerprint: FINGERPRINT.into(),
                hybrid: false,
            }
        );
        assert_eq!(item.servers, ["Web"]);
        assert_eq!(item.in_agents, [AgentKindItem::SshAgent]);
        assert!(!json.contains("PRIVATE KEY"), "{json}");
        for line in PRIVATE.lines().filter(|line| !line.starts_with("-----")) {
            assert!(!json.contains(line), "{line} in {json}");
        }
    }

    #[test]
    fn a_new_key_is_proposed_by_its_type_and_never_over_a_file_that_exists() {
        let none = |_: &str| false;
        assert_eq!(suggested_path("id_ed25519", none), "~/.ssh/id_ed25519");
        assert_eq!(suggested_path("id_ecdsa", none), "~/.ssh/id_ecdsa");
        assert_eq!(suggested_path("id_rsa", none), "~/.ssh/id_rsa");
        assert_eq!(
            suggested_path("id_mldsa44_ed25519", none),
            "~/.ssh/id_mldsa44_ed25519"
        );
        assert_eq!(
            suggested_path("../../etc/passwd", none),
            "~/.ssh/id_ed25519",
            "a stem the page sends is one of the four, or Ed25519's"
        );
        let taken = ["~/.ssh/id_rsa", "~/.ssh/id_rsa_2"];
        assert_eq!(
            suggested_path("id_rsa", |shown| taken.contains(&shown)),
            "~/.ssh/id_rsa_3"
        );
    }
}
