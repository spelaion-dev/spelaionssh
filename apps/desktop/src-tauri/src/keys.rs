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
    AgentError, AgentKey, AgentKind, AgentState, KeyFile, Secret, add_key_file, agent_state,
    change_passphrase, generate_key, public_line, save_as_openssh,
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
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KeyFileItem {
    Read {
        algorithm: String,
        fingerprint: String,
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
                    fingerprint,
                } => KeyFileItem::Read {
                    algorithm,
                    fingerprint,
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
        .map_err(|error| CommandError::NotSaved {
            detail: error.to_string(),
        })
}

/// Removes a key file the person added from the page's list; the file itself is not touched.
#[command]
pub async fn remove_key(path: String) -> CmdResult<()> {
    let personal = spelaionssh_config::personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    spelaionssh_config::remove_key_file(&personal, Path::new(&path))
        .map(|_| ())
        .map_err(|error| CommandError::NotSaved {
            detail: error.to_string(),
        })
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
        .map_err(|error| CommandError::NotSaved {
            detail: error.to_string(),
        })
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
            detail: format!("{} is not one of the keys listed", path.display()),
        });
    }
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, name);
    match add_key_file(agent.into(), &path, &interaction).await {
        Ok(()) => Ok(()),
        Err(AgentError::Cancelled) => Err(CommandError::PromptCancelled),
        Err(error) => Err(CommandError::KeyNotLoaded {
            detail: error.to_string(),
        }),
    }
}

/// A key file could not be made or changed: the transport's reason, which never holds a
/// passphrase or a key.
fn key_file_failed(error: spelaionssh_core::KeyFileError) -> CommandError {
    CommandError::NotSaved {
        detail: error.to_string(),
    }
}

/// A passphrase the page sent, or none: an empty one is none.
fn passphrase(text: Option<SecretText>) -> Option<Secret> {
    text.map(SecretText::into_secret)
        .filter(|secret| !secret.expose().is_empty())
}

/// Where "Generate a key…" proposes to write: the first of `~/.ssh/id_ed25519`,
/// `~/.ssh/id_ed25519_2`… that does not exist, as the person reads it.
#[command]
pub async fn suggested_key_path() -> CmdResult<String> {
    let taken = |shown: &str| {
        let path = expand_home(shown);
        let mut public = path.clone().into_os_string();
        public.push(".pub");
        path.exists() || PathBuf::from(public).exists()
    };
    let first = "~/.ssh/id_ed25519".to_owned();
    if !taken(&first) {
        return Ok(first);
    }
    Ok((2..1000)
        .map(|n| format!("~/.ssh/id_ed25519_{n}"))
        .find(|shown| !taken(shown))
        .unwrap_or(first))
}

/// A key made and written: its private file's path as written, and its public line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MadeKeyItem {
    pub path: String,
    pub public_line: String,
}

/// "Generate a key…" (AUTH-9): a new Ed25519 key at `path` (`~/` is the home folder), with
/// `passphrase` or none, and its `.pub` beside it. Nothing existing is written over. The key is
/// added to the page's list.
#[command]
pub async fn generate_key_file(
    path: String,
    passphrase: Option<SecretText>,
    comment: String,
) -> CmdResult<MadeKeyItem> {
    let file = expand_home(path.trim());
    let passphrase = self::passphrase(passphrase);
    let comment: String = comment.chars().filter(|c| !c.is_control()).collect();
    if let Some(folder) = file
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        make_private_folder(folder)?;
    }
    let line = generate_key(&file, passphrase.as_ref(), comment.trim()).map_err(key_file_failed)?;
    remember_on_page(&file)?;
    Ok(MadeKeyItem {
        path: file.display().to_string(),
        public_line: line,
    })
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
        .map_err(|error| CommandError::NotSaved {
            detail: format!("{}: {error}", folder.display()),
        })
}

/// Lists a key file on the page, unless it is listed already.
fn remember_on_page(file: &Path) -> CmdResult<()> {
    let personal = spelaionssh_config::personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    spelaionssh_config::add_key_file(&personal, &file.display().to_string())
        .map(|_| ())
        .map_err(|error| CommandError::NotSaved {
            detail: error.to_string(),
        })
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
        .map_err(|error| CommandError::NotSaved {
            detail: error.to_string(),
        })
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
                fingerprint: FINGERPRINT.into()
            }
        );
        assert_eq!(item.servers, ["Web"]);
        assert_eq!(item.in_agents, [AgentKindItem::SshAgent]);
        assert!(!json.contains("PRIVATE KEY"), "{json}");
        for line in PRIVATE.lines().filter(|line| !line.starts_with("-----")) {
            assert!(!json.contains(line), "{line} in {json}");
        }
    }
}
