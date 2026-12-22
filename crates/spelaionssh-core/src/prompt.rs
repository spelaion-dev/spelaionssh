//! The questions a session asks the person while it connects, as data a window can show
//! (ADR-007): an unknown server's key, a key's passphrase, a password, a keyboard-interactive
//! question, a second connection (ADR-021), a team folder's first ask to run one of the
//! person's tools before connecting (ADR-018).
//!
//! An adapter that has a person in front of it (the desktop app) does not implement
//! [`Interaction`] itself: it asks [`Prompts::interaction`] for one, giving it an [`Asker`]
//! that only shows a [`Prompt`] to the person. The answer comes back through
//! [`Prompts::answer`], and it is here, not in the adapter, that it is checked against the
//! question it answers:
//!
//! - only an unknown server's key, a second connection or a tool to run before connecting can
//!   be accepted, and only with
//!   [`Answer::Accept`]; only a question for a secret takes a secret, and only as a [`Secret`];
//!   an answer that does not fit its question cancels it;
//! - only the owner of a question (the window that opened the session) can answer it;
//! - a changed or revoked key never becomes a question at all: the transport refuses it before
//!   anything is asked, so there is nothing an answer could accept;
//! - a question nobody can see (its window is gone) is cancelled, and one whose session
//!   stopped waiting (closed while it connected) is withdrawn from its window.
//!
//! No secret is kept here: the one in an answer goes straight to the transport.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use serde::Serialize;
use spelaion_transport::{
    AnotherConnection, HostInfo, Interaction, KeyPassphraseAnswer, PasswordAnswer, Secret,
    SecretRequest, ToolBeforeConnecting,
};
use tokio::sync::oneshot;

use crate::secrets::{Keychain, KeychainError, remember};
use crate::unlocked::UnlockedKeys;

/// A question of this run of the core. Never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct PromptId(pub u64);

/// A question waiting for the person, naming the connection that asks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Prompt {
    pub id: PromptId,
    /// The connection being opened, as the person knows it.
    pub connection: String,
    pub question: Question,
}

/// What is asked. Every `hop` is 0-based, the position of the hop in the route; a direct
/// connection has only hop 0, the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Question {
    /// A server whose key no `known_hosts` holds (AUTH-4): accepting it stores its key in the
    /// app's own file. A changed or revoked key is never asked.
    UnknownHost {
        hop: usize,
        host: String,
        port: u16,
        algorithm: String,
        /// `SHA256:…`, as OpenSSH shows it.
        fingerprint: String,
        /// The key is a post-quantum hybrid one (ADR-029): the question says so beside its
        /// type.
        post_quantum: bool,
    },
    /// The passphrase of a private key file; `retry` when the one given before was wrong.
    /// `can_keep`: the window may offer to keep the key unlocked until the app closes (the
    /// default there); the answer is then [`Answer::SecretUntilClosed`]. `can_remember`: it may
    /// also offer to remember it in the system keychain (unticked; SpelaionDB's ADR-090); the
    /// answer is then [`Answer::SecretToRemember`].
    KeyPassphrase {
        hop: usize,
        key_file: PathBuf,
        retry: bool,
        can_keep: bool,
        can_remember: bool,
    },
    Password {
        hop: usize,
        user: String,
        host: String,
        /// The window may offer to remember it in the system keychain: the server's password
        /// reference is the keychain. The answer is then [`Answer::SecretToRemember`].
        can_remember: bool,
    },
    /// The password of the route's proxy.
    ProxyPassword { user: String, host: String },
    /// A keyboard-interactive question, typically a one-time code. `echo` says whether what is
    /// typed may be shown.
    Challenge {
        hop: usize,
        host: String,
        instructions: String,
        prompt: String,
        echo: bool,
    },
    /// The server refused one more session on the connection: opening a second connection of
    /// the same route logs in again (ADR-021).
    AnotherConnection {
        host: String,
        port: u16,
        user: String,
        limit: usize,
    },
    /// A team folder asks, for the first time, for one of the person's own tools to run before
    /// its server connects (ADR-018): accepting it lets that folder run that tool from then on.
    ToolBeforeConnecting {
        tool: String,
        program: String,
        folder: PathBuf,
    },
}

impl Question {
    fn unknown_host(host: &HostInfo) -> Self {
        Question::UnknownHost {
            hop: host.hop,
            host: host.host.clone(),
            port: host.port,
            algorithm: host.algorithm.clone(),
            fingerprint: host.fingerprint.clone(),
            post_quantum: host.post_quantum,
        }
    }

    fn secret(request: &SecretRequest) -> Self {
        match request {
            SecretRequest::KeyPassphrase {
                hop,
                path,
                retry,
                can_remember,
            } => Question::KeyPassphrase {
                hop: *hop,
                key_file: path.clone(),
                retry: *retry,
                can_keep: *can_remember,
                // Only an interaction with a keychain offers it (`Asking::ask_key_passphrase`).
                can_remember: false,
            },
            SecretRequest::Password {
                hop,
                user,
                host,
                can_remember,
            } => Question::Password {
                hop: *hop,
                user: user.clone(),
                host: host.clone(),
                can_remember: *can_remember,
            },
            SecretRequest::ProxyPassword { user, host } => Question::ProxyPassword {
                user: user.clone(),
                host: host.clone(),
            },
            SecretRequest::Challenge {
                hop,
                host,
                instructions,
                prompt,
                echo,
            } => Question::Challenge {
                hop: *hop,
                host: host.clone(),
                instructions: instructions.clone(),
                prompt: prompt.clone(),
                echo: *echo,
            },
        }
    }

    fn another_connection(request: &AnotherConnection) -> Self {
        Question::AnotherConnection {
            host: request.host.clone(),
            port: request.port,
            user: request.user.clone(),
            limit: request.limit,
        }
    }

    fn tool_before_connecting(request: &ToolBeforeConnecting) -> Self {
        Question::ToolBeforeConnecting {
            tool: request.tool.clone(),
            program: request.program.clone(),
            folder: request.folder.clone(),
        }
    }

    /// What the question takes: a yes, or a secret, which may be to remember.
    fn takes(&self) -> Takes {
        match self {
            Question::UnknownHost { .. }
            | Question::AnotherConnection { .. }
            | Question::ToolBeforeConnecting { .. } => Takes::Accept,
            Question::Password {
                can_remember: true, ..
            } => Takes::SecretMayBeRemembered,
            Question::KeyPassphrase {
                can_keep: true,
                can_remember: true,
                ..
            } => Takes::SecretMayBeKeptOrRemembered,
            Question::KeyPassphrase {
                can_keep: true,
                can_remember: false,
                ..
            } => Takes::SecretMayBeKept,
            Question::KeyPassphrase {
                can_keep: false, ..
            }
            | Question::Password {
                can_remember: false,
                ..
            }
            | Question::ProxyPassword { .. }
            | Question::Challenge { .. } => Takes::Secret,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Takes {
    Accept,
    Secret,
    SecretMayBeRemembered,
    SecretMayBeKept,
    /// A key's passphrase, kept until the app closes or remembered in the keychain.
    SecretMayBeKeptOrRemembered,
}

/// The person's answer. Not serializable: it may hold a secret.
pub enum Answer {
    /// No, or cancel: whatever was being opened fails, as cancelled or not confirmed.
    Cancel,
    /// Trust the unknown server's key, or open the second connection.
    Accept,
    /// The secret asked for.
    Secret(Secret),
    /// The password asked for, to be remembered in the system keychain once the server accepts
    /// it: only for a question that offers it (`can_remember`).
    SecretToRemember(Secret),
    /// A key's passphrase, the key to be kept unlocked until the app closes once it unlocked
    /// it: only for a question that offers it (`can_keep`).
    SecretUntilClosed(Secret),
}

impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Answer::Cancel => f.write_str("Cancel"),
            Answer::Accept => f.write_str("Accept"),
            Answer::Secret(_) => f.write_str("Secret(***)"),
            Answer::SecretToRemember(_) => f.write_str("SecretToRemember(***)"),
            Answer::SecretUntilClosed(_) => f.write_str("SecretUntilClosed(***)"),
        }
    }
}

/// Why an answer was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AnswerError {
    /// No such question is waiting for this owner: answered already, withdrawn, or another
    /// window's.
    #[error("the question is no longer waiting")]
    Gone,
    /// The answer does not fit the question (a yes to a password, a secret to a server's key):
    /// the question was cancelled.
    #[error("the answer does not fit the question, which was cancelled")]
    DoesNotFit,
}

/// Nobody can see the question any more (its window is gone).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("nobody can see the question")]
pub struct AskerGone;

/// Shows questions to a person: the adapter's side, which decides nothing.
pub trait Asker: Send + Sync {
    /// Shows `prompt`. An error cancels it.
    fn ask(&self, prompt: &Prompt) -> Result<(), AskerGone>;
    /// The question is no longer waiting: its session stopped waiting for it (closed while it
    /// connected), or its owner's questions were cancelled. Not called for one that was
    /// answered.
    fn withdraw(&self, id: PromptId);
}

/// The questions waiting for an answer, for every session of the core. Cloning it shares them.
#[derive(Clone, Default)]
pub struct Prompts {
    shared: Arc<Mutex<Waiting>>,
    /// Keys unlocked until the app closes (SSH-134), for every session's interaction.
    unlocked: UnlockedKeys,
    /// Where a key's passphrase may be remembered (SSH-163, SpelaionDB's ADR-090): the desktop
    /// app's system keychain. `None` for the MCP server and the command line, which never read
    /// a remembered passphrase.
    keychain: Option<Arc<dyn Keychain>>,
}

#[derive(Default)]
struct Waiting {
    next: u64,
    questions: HashMap<PromptId, Pending>,
}

/// A question waiting: whose it is, what it asks, and where its answer goes.
struct Pending {
    owner: String,
    prompt: Prompt,
    asker: Arc<dyn Asker>,
    reply: oneshot::Sender<Answer>,
}

impl Prompts {
    pub fn new() -> Self {
        Self::default()
    }

    /// Questions whose key passphrases may be remembered in `keychain`: the desktop app's.
    pub fn with_keychain(keychain: Arc<dyn Keychain>) -> Self {
        Self {
            keychain: Some(keychain),
            ..Self::default()
        }
    }

    fn keychain(&self) -> Option<&dyn Keychain> {
        self.keychain
            .as_deref()
            .filter(|keychain| keychain.available())
    }

    /// Whether a passphrase is remembered in the keychain for the key file at `key` (as given;
    /// its canonical path names the entry). Nothing of the passphrase leaves.
    pub fn passphrase_in_keychain(&self, key: &Path) -> bool {
        self.keychain().is_some_and(|keychain| {
            matches!(
                keychain.get(&key_passphrase_entry(&canonical(key))),
                Ok(Some(_))
            )
        })
    }

    /// "Forget passphrase": deletes the key's entry from the keychain. The next connection that
    /// needs the key asks for it.
    pub fn forget_passphrase_in_keychain(&self, key: &Path) -> Result<(), KeychainError> {
        match self.keychain() {
            Some(keychain) => keychain.delete(&key_passphrase_entry(&canonical(key))),
            None => Err(KeychainError::Unavailable),
        }
    }

    /// The keys unlocked until the app closes: what "Lock keys" and its setting act on.
    pub fn unlocked_keys(&self) -> &UnlockedKeys {
        &self.unlocked
    }

    /// An [`Interaction`] for one session: its questions name `connection`, go to `asker`, and
    /// only `owner` (the window that opens the session) may answer them.
    pub fn interaction(
        &self,
        owner: impl Into<String>,
        connection: impl Into<String>,
        asker: Arc<dyn Asker>,
    ) -> Arc<dyn Interaction> {
        Arc::new(Asking {
            prompts: self.clone(),
            owner: owner.into(),
            connection: connection.into(),
            asker,
            keys: Mutex::new(HashMap::new()),
        })
    }

    /// Answers the question `id`, if it is `owner`'s and still waiting. An answer that does not
    /// fit the question cancels it.
    pub fn answer(&self, owner: &str, id: PromptId, answer: Answer) -> Result<(), AnswerError> {
        let waiting = {
            let mut shared = self.lock();
            match shared.questions.get(&id) {
                Some(question) if question.owner == owner => shared.questions.remove(&id),
                Some(_) | None => None,
            }
        };
        let Some(waiting) = waiting else {
            return Err(AnswerError::Gone);
        };
        let fits = matches!(
            (waiting.prompt.question.takes(), &answer),
            (_, Answer::Cancel)
                | (Takes::Accept, Answer::Accept)
                | (Takes::Secret, Answer::Secret(_))
                | (
                    Takes::SecretMayBeRemembered,
                    Answer::Secret(_) | Answer::SecretToRemember(_)
                )
                | (
                    Takes::SecretMayBeKept,
                    Answer::Secret(_) | Answer::SecretUntilClosed(_)
                )
                | (
                    Takes::SecretMayBeKeptOrRemembered,
                    Answer::Secret(_) | Answer::SecretUntilClosed(_) | Answer::SecretToRemember(_)
                )
        );
        let _ = waiting
            .reply
            .send(if fits { answer } else { Answer::Cancel });
        if fits {
            Ok(())
        } else {
            Err(AnswerError::DoesNotFit)
        }
    }

    /// `owner`'s questions still waiting, oldest first: for a window that shows them again
    /// (its page reloaded).
    pub fn pending(&self, owner: &str) -> Vec<Prompt> {
        let mut prompts: Vec<Prompt> = self
            .lock()
            .questions
            .values()
            .filter(|question| question.owner == owner)
            .map(|question| question.prompt.clone())
            .collect();
        prompts.sort_by_key(|prompt| prompt.id);
        prompts
    }

    /// Cancels every question of `owner` (its window closed).
    pub fn cancel_owner(&self, owner: &str) {
        let cancelled: Vec<Pending> = {
            let mut shared = self.lock();
            let ids: Vec<PromptId> = shared
                .questions
                .iter()
                .filter(|(_, question)| question.owner == owner)
                .map(|(id, _)| *id)
                .collect();
            ids.iter()
                .filter_map(|id| shared.questions.remove(id))
                .collect()
        };
        for question in cancelled {
            question.asker.withdraw(question.prompt.id);
            // Dropping `reply` answers the waiting session with a cancel.
        }
    }

    fn lock(&self) -> MutexGuard<'_, Waiting> {
        // Nothing here panics while holding the lock; if something did, the map is still whole.
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks `question` and waits for its answer. A cancel when nobody can see it, when its
    /// owner's questions are cancelled, or when the answer does not fit.
    async fn ask(
        &self,
        owner: &str,
        connection: &str,
        asker: &Arc<dyn Asker>,
        question: Question,
    ) -> Answer {
        let (reply, answered) = oneshot::channel();
        let prompt = {
            let mut shared = self.lock();
            shared.next += 1;
            let prompt = Prompt {
                id: PromptId(shared.next),
                connection: connection.to_string(),
                question,
            };
            shared.questions.insert(
                prompt.id,
                Pending {
                    owner: owner.to_string(),
                    prompt: prompt.clone(),
                    asker: asker.clone(),
                    reply,
                },
            );
            prompt
        };
        // Withdraws the question if this wait is dropped (the session was closed) before it is
        // answered.
        let guard = Withdraw {
            prompts: self,
            id: prompt.id,
        };
        if asker.ask(&prompt).is_err() {
            self.lock().questions.remove(&prompt.id);
            return Answer::Cancel;
        }
        let answer = answered.await.unwrap_or(Answer::Cancel);
        drop(guard);
        answer
    }
}

/// Removes a question still waiting when its session stops waiting for it, and tells its asker.
struct Withdraw<'a> {
    prompts: &'a Prompts,
    id: PromptId,
}

impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        let waiting = self.prompts.lock().questions.remove(&self.id);
        if let Some(question) = waiting {
            question.asker.withdraw(self.id);
        }
    }
}

/// The [`Interaction`] of [`Prompts::interaction`].
struct Asking {
    prompts: Prompts,
    owner: String,
    connection: String,
    asker: Arc<dyn Asker>,
    /// For each key file (its canonical path) this interaction asked or found a passphrase for:
    /// where it goes once it unlocked the key, or where it came from.
    keys: Mutex<HashMap<PathBuf, KeptIn>>,
}

/// Where a key's passphrase is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeptIn {
    /// Unlocked until the app closes (SSH-134).
    Memory,
    /// The system keychain, and until the app closes too (SSH-163).
    Keychain,
}

/// A key passphrase's keychain entry: `key:<canonical path>`, SpelaionDB's (ADR-090).
fn key_passphrase_entry(canonical: &Path) -> String {
    spelaionssh_config::key_passphrase_entry(canonical)
}

/// The path the transport names a key by: its canonical one.
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl Asking {
    async fn ask(&self, question: Question) -> Answer {
        self.prompts
            .ask(&self.owner, &self.connection, &self.asker, question)
            .await
    }
}

#[async_trait]
impl Interaction for Asking {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        matches!(self.ask(Question::unknown_host(host)).await, Answer::Accept)
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<Secret> {
        match self.ask(Question::secret(request)).await {
            Answer::Secret(secret)
            | Answer::SecretToRemember(secret)
            | Answer::SecretUntilClosed(secret) => Some(secret),
            Answer::Cancel | Answer::Accept => None,
        }
    }

    /// The person chose how long the key stays unlocked: until the app closes (the window's
    /// default), remembered in the keychain too (where there is one; unticked), or for this
    /// connection alone. Nothing is kept before the passphrase unlocked the key.
    async fn ask_key_passphrase(&self, request: &SecretRequest) -> Option<KeyPassphraseAnswer> {
        let mut question = Question::secret(request);
        if let Question::KeyPassphrase {
            can_keep: true,
            can_remember,
            ..
        } = &mut question
        {
            *can_remember = self.prompts.keychain().is_some();
        }
        let path = match request {
            SecretRequest::KeyPassphrase { path, .. } => canonical(path),
            SecretRequest::Password { .. }
            | SecretRequest::ProxyPassword { .. }
            | SecretRequest::Challenge { .. } => PathBuf::new(),
        };
        let keep = |passphrase, kept_in| {
            self.keys
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(path.clone(), kept_in);
            Some(KeyPassphraseAnswer {
                passphrase,
                remember: true,
            })
        };
        match self.ask(question).await {
            Answer::SecretUntilClosed(passphrase) => keep(passphrase, KeptIn::Memory),
            Answer::SecretToRemember(passphrase) => keep(passphrase, KeptIn::Keychain),
            Answer::Secret(passphrase) => Some(KeyPassphraseAnswer {
                passphrase,
                remember: false,
            }),
            Answer::Cancel | Answer::Accept => None,
        }
    }

    /// Keys are kept unlocked in this process's memory (SSH-134).
    fn passphrases_kept(&self) -> bool {
        true
    }

    /// Unlocked until the app closes first, then the keychain's entry (read before asking).
    async fn remembered_passphrase(&self, key: &Path) -> Option<Secret> {
        let (passphrase, kept_in) = match self.prompts.unlocked.passphrase(key) {
            Some(passphrase) => (passphrase, KeptIn::Memory),
            None => {
                let keychain = self.prompts.keychain()?;
                let passphrase = keychain.get(&key_passphrase_entry(key)).ok().flatten()?;
                (passphrase, KeptIn::Keychain)
            }
        };
        self.keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(key.to_path_buf(), kept_in);
        Some(passphrase)
    }

    /// Called once the passphrase unlocked the key, when the person chose to keep it: until the
    /// app closes, and in the keychain when that was the choice (written and read back; a
    /// keychain that fails keeps nothing there, and the key stays unlocked until the app
    /// closes all the same).
    async fn remember_passphrase(&self, key: &Path, passphrase: &Secret) {
        self.prompts.unlocked.keep(key, passphrase);
        let kept_in = self
            .keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(key)
            .copied();
        if kept_in == Some(KeptIn::Keychain)
            && let Some(keychain) = self.prompts.keychain()
        {
            let _ = remember(keychain, &key_passphrase_entry(key), passphrase);
        }
    }

    /// The passphrase found no longer unlocks the key (it changed): forgotten where it came
    /// from, the keychain's entry deleted, and the person is asked.
    async fn forget_passphrase(&self, key: &Path) {
        let kept_in = self
            .keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(key);
        self.prompts.unlocked.forget(key);
        if kept_in == Some(KeptIn::Keychain)
            && let Some(keychain) = self.prompts.keychain()
        {
            let _ = keychain.delete(&key_passphrase_entry(key));
        }
    }

    async fn ask_password(&self, request: &SecretRequest) -> Option<PasswordAnswer> {
        match self.ask(Question::secret(request)).await {
            Answer::Secret(password) => Some(PasswordAnswer {
                password,
                remember: false,
            }),
            Answer::SecretToRemember(password) => Some(PasswordAnswer {
                password,
                remember: true,
            }),
            // Not offered for a password; taken as for this connection only.
            Answer::SecretUntilClosed(password) => Some(PasswordAnswer {
                password,
                remember: false,
            }),
            Answer::Cancel | Answer::Accept => None,
        }
    }

    async fn confirm_another_connection(&self, request: &AnotherConnection) -> bool {
        matches!(
            self.ask(Question::another_connection(request)).await,
            Answer::Accept
        )
    }

    async fn confirm_tool_before_connecting(&self, request: &ToolBeforeConnecting) -> bool {
        matches!(
            self.ask(Question::tool_before_connecting(request)).await,
            Answer::Accept
        )
    }

    /// The window's sessions offer the person a host key their server proves (ADR-029).
    fn gains_host_keys(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::sync::mpsc;

    use super::*;

    /// Shows each question by sending it to the test, and records what was withdrawn.
    struct Window {
        shown: mpsc::UnboundedSender<Prompt>,
        withdrawn: Mutex<Vec<PromptId>>,
        gone: bool,
    }

    impl Window {
        fn new() -> (Arc<Window>, mpsc::UnboundedReceiver<Prompt>) {
            let (shown, receiver) = mpsc::unbounded_channel();
            (
                Arc::new(Window {
                    shown,
                    withdrawn: Mutex::new(Vec::new()),
                    gone: false,
                }),
                receiver,
            )
        }

        fn withdrawn(&self) -> Vec<PromptId> {
            self.withdrawn
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    impl Asker for Window {
        fn ask(&self, prompt: &Prompt) -> Result<(), AskerGone> {
            if self.gone {
                return Err(AskerGone);
            }
            self.shown.send(prompt.clone()).map_err(|_| AskerGone)
        }

        fn withdraw(&self, id: PromptId) {
            self.withdrawn
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(id);
        }
    }

    fn host() -> HostInfo {
        HostInfo {
            hop: 1,
            host: "web-1".into(),
            port: 22,
            algorithm: "ssh-ed25519".into(),
            fingerprint: "SHA256:abc".into(),
            post_quantum: false,
        }
    }

    fn password() -> SecretRequest {
        SecretRequest::Password {
            hop: 0,
            user: "ops".into(),
            host: "web-1".into(),
            can_remember: false,
        }
    }

    fn passphrase() -> SecretRequest {
        SecretRequest::KeyPassphrase {
            hop: 0,
            path: PathBuf::from("/home/ops/.ssh/id_ed25519"),
            retry: true,
            can_remember: false,
        }
    }

    fn another() -> AnotherConnection {
        AnotherConnection {
            host: "web-1".into(),
            port: 22,
            user: "ops".into(),
            limit: 10,
        }
    }

    async fn shown(receiver: &mut mpsc::UnboundedReceiver<Prompt>) -> Prompt {
        tokio::time::timeout(Duration::from_secs(5), receiver.recv())
            .await
            .expect("a question in time")
            .expect("the window is there")
    }

    #[tokio::test]
    async fn an_unknown_host_is_asked_naming_the_connection_and_trusted_only_with_accept() {
        let prompts = Prompts::new();
        let (window, mut questions) = Window::new();
        let interaction = prompts.interaction("main", "Web 1", window.clone());

        let asking = tokio::spawn({
            let interaction = interaction.clone();
            async move { interaction.confirm_unknown_host(&host()).await }
        });
        let prompt = shown(&mut questions).await;
        assert_eq!(prompt.connection, "Web 1");
        assert_eq!(prompt.question, Question::unknown_host(&host()));
        assert_eq!(prompts.pending("main"), vec![prompt.clone()]);
        assert_eq!(prompts.answer("main", prompt.id, Answer::Accept), Ok(()));
        assert!(asking.await.expect("no panic"));
        assert!(prompts.pending("main").is_empty());
        // Answered: nothing to withdraw.
        assert!(window.withdrawn().is_empty());

        let asking = tokio::spawn({
            let interaction = interaction.clone();
            async move { interaction.confirm_unknown_host(&host()).await }
        });
        let prompt = shown(&mut questions).await;
        assert_eq!(prompts.answer("main", prompt.id, Answer::Cancel), Ok(()));
        assert!(!asking.await.expect("no panic"));
    }

    #[tokio::test]
    async fn an_answer_that_does_not_fit_its_question_cancels_it() {
        let prompts = Prompts::new();
        let (window, mut questions) = Window::new();
        let interaction = prompts.interaction("main", "Web 1", window);

        // A secret is not a yes to a server's key, nor to a second connection.
        for confirm_host in [true, false] {
            let asking = tokio::spawn({
                let interaction = interaction.clone();
                async move {
                    if confirm_host {
                        interaction.confirm_unknown_host(&host()).await
                    } else {
                        interaction.confirm_another_connection(&another()).await
                    }
                }
            });
            let prompt = shown(&mut questions).await;
            assert_eq!(
                prompts.answer("main", prompt.id, Answer::Secret(Secret::new("yes"))),
                Err(AnswerError::DoesNotFit)
            );
            assert!(!asking.await.expect("no panic"));
        }

        // A yes is not a password, nor a passphrase.
        for request in [password(), passphrase()] {
            let asking = tokio::spawn({
                let interaction = interaction.clone();
                async move { interaction.ask_secret(&request).await }
            });
            let prompt = shown(&mut questions).await;
            assert_eq!(
                prompts.answer("main", prompt.id, Answer::Accept),
                Err(AnswerError::DoesNotFit)
            );
            assert!(asking.await.expect("no panic").is_none());
        }
        assert!(prompts.pending("main").is_empty());
    }

    #[tokio::test]
    async fn a_secret_answers_a_password_or_a_passphrase_once() {
        let prompts = Prompts::new();
        let (window, mut questions) = Window::new();
        let interaction = prompts.interaction("main", "Web 1", window);

        for request in [password(), passphrase()] {
            let asking = tokio::spawn({
                let interaction = interaction.clone();
                async move { interaction.ask_secret(&request).await }
            });
            let prompt = shown(&mut questions).await;
            assert_eq!(
                prompts.answer("main", prompt.id, Answer::Secret(Secret::new("s3cret"))),
                Ok(())
            );
            assert_eq!(
                asking
                    .await
                    .expect("no panic")
                    .map(|s| s.expose().to_string()),
                Some("s3cret".into())
            );
            // Answered once: a second answer finds nothing.
            assert_eq!(
                prompts.answer("main", prompt.id, Answer::Secret(Secret::new("again"))),
                Err(AnswerError::Gone)
            );
        }
        let asking = tokio::spawn({
            let interaction = interaction.clone();
            async move { interaction.ask_secret(&passphrase()).await }
        });
        let prompt = shown(&mut questions).await;
        assert_eq!(
            prompt.question,
            Question::KeyPassphrase {
                hop: 0,
                key_file: PathBuf::from("/home/ops/.ssh/id_ed25519"),
                retry: true,
                can_keep: false,
                can_remember: false,
            }
        );
        assert_eq!(prompts.answer("main", prompt.id, Answer::Cancel), Ok(()));
        assert!(asking.await.expect("no panic").is_none());
    }

    /// A key's passphrase answered "until the app closes" is kept by the core once it unlocked
    /// the key, and every later session's interaction finds it without asking; "Lock keys"
    /// forgets it, and the next one asks again. For this connection alone, nothing is kept.
    #[tokio::test]
    async fn a_key_unlocked_until_the_app_closes_serves_every_session_until_locked() {
        let prompts = Prompts::new();
        let (window, mut questions) = Window::new();
        let first = prompts.interaction("main", "web-1", window.clone());
        let second = prompts.interaction("main", "web-2", window);
        let key = PathBuf::from("/home/ops/.ssh/id_ed25519");
        let request = SecretRequest::KeyPassphrase {
            hop: 0,
            path: key.clone(),
            retry: false,
            can_remember: first.passphrases_kept(),
        };
        assert!(first.passphrases_kept(), "the window offers to keep keys");

        // Asked once, answered "until the app closes".
        let asking = tokio::spawn({
            let first = first.clone();
            let request = request.clone();
            async move { first.ask_key_passphrase(&request).await }
        });
        let prompt = shown(&mut questions).await;
        assert!(matches!(
            prompt.question,
            Question::KeyPassphrase { can_keep: true, .. }
        ));
        assert_eq!(
            prompts.answer(
                "main",
                prompt.id,
                Answer::SecretUntilClosed(Secret::new("open-sesame"))
            ),
            Ok(())
        );
        let answer = asking.await.expect("no panic").expect("answered");
        assert!(answer.remember, "kept, once it unlocks the key");
        // The transport keeps it only after it unlocked the key.
        first.remember_passphrase(&key, &answer.passphrase).await;

        // Another session finds it with no question.
        assert_eq!(
            second
                .remembered_passphrase(&key)
                .await
                .expect("unlocked")
                .expose(),
            "open-sesame"
        );
        assert_eq!(prompts.unlocked_keys().count(), 1);

        // "Lock keys": forgotten, for every session.
        assert_eq!(prompts.unlocked_keys().lock_all(), 1);
        assert!(second.remembered_passphrase(&key).await.is_none());
        assert!(first.remembered_passphrase(&key).await.is_none());

        // For this connection alone: not to be kept.
        let asking = tokio::spawn({
            let second = second.clone();
            async move { second.ask_key_passphrase(&request).await }
        });
        let prompt = shown(&mut questions).await;
        assert_eq!(
            prompts.answer(
                "main",
                prompt.id,
                Answer::Secret(Secret::new("open-sesame"))
            ),
            Ok(())
        );
        assert!(!asking.await.expect("no panic").expect("answered").remember);
        assert_eq!(
            format!(
                "{:?}",
                Answer::SecretUntilClosed(Secret::new("open-sesame"))
            ),
            "SecretUntilClosed(***)"
        );
    }

    /// "Remember it" answers only a password question that offers it; anywhere else it does
    /// not fit, and the question is cancelled rather than a secret kept where nobody offered.
    #[tokio::test]
    async fn a_password_is_remembered_only_where_the_question_offers_it() {
        let prompts = Prompts::new();
        let (window, mut questions) = Window::new();
        let interaction = prompts.interaction("main", "Web 1", window);
        let offering = SecretRequest::Password {
            hop: 0,
            user: "ops".into(),
            host: "web-1".into(),
            can_remember: true,
        };

        let asking = tokio::spawn({
            let interaction = interaction.clone();
            let request = offering.clone();
            async move { interaction.ask_password(&request).await }
        });
        let prompt = shown(&mut questions).await;
        assert!(matches!(
            prompt.question,
            Question::Password {
                can_remember: true,
                ..
            }
        ));
        assert_eq!(
            prompts.answer(
                "main",
                prompt.id,
                Answer::SecretToRemember(Secret::new("s3cret"))
            ),
            Ok(())
        );
        let answer = asking.await.expect("no panic").expect("answered");
        assert_eq!(
            (answer.password.expose(), answer.remember),
            ("s3cret", true)
        );

        // Not offered: the same answer does not fit, and cancels.
        for request in [password(), passphrase()] {
            let asking = tokio::spawn({
                let interaction = interaction.clone();
                async move { interaction.ask_password(&request).await }
            });
            let prompt = shown(&mut questions).await;
            assert_eq!(
                prompts.answer(
                    "main",
                    prompt.id,
                    Answer::SecretToRemember(Secret::new("s3cret"))
                ),
                Err(AnswerError::DoesNotFit)
            );
            assert!(asking.await.expect("no panic").is_none());
        }
        assert_eq!(
            format!("{:?}", Answer::SecretToRemember(Secret::new("s3cret"))),
            "SecretToRemember(***)"
        );
    }

    #[tokio::test]
    async fn only_the_window_that_asked_can_answer() {
        let prompts = Prompts::new();
        let (window, mut questions) = Window::new();
        let interaction = prompts.interaction("main", "Web 1", window);
        let asking = tokio::spawn(async move { interaction.confirm_unknown_host(&host()).await });
        let prompt = shown(&mut questions).await;

        assert!(prompts.pending("other").is_empty());
        assert_eq!(
            prompts.answer("other", prompt.id, Answer::Accept),
            Err(AnswerError::Gone)
        );
        // Still waiting for its own window.
        assert_eq!(prompts.pending("main").len(), 1);
        assert_eq!(prompts.answer("main", prompt.id, Answer::Cancel), Ok(()));
        assert!(!asking.await.expect("no panic"));
    }

    #[tokio::test]
    async fn a_question_nobody_can_see_is_cancelled() {
        let prompts = Prompts::new();
        let (shown, _questions) = mpsc::unbounded_channel();
        let window = Arc::new(Window {
            shown,
            withdrawn: Mutex::new(Vec::new()),
            gone: true,
        });
        let interaction = prompts.interaction("main", "Web 1", window);
        assert!(!interaction.confirm_unknown_host(&host()).await);
        assert!(interaction.ask_secret(&password()).await.is_none());
        assert!(prompts.pending("main").is_empty());
    }

    #[tokio::test]
    async fn closing_a_window_cancels_and_withdraws_its_questions_only() {
        let prompts = Prompts::new();
        let (main, mut main_questions) = Window::new();
        let (other, mut other_questions) = Window::new();
        let in_main = prompts.interaction("main", "Web 1", main.clone());
        let in_other = prompts.interaction("other", "Web 2", other.clone());
        let main_asking = tokio::spawn(async move { in_main.ask_secret(&password()).await });
        let other_asking = tokio::spawn(async move { in_other.ask_secret(&password()).await });
        let main_prompt = shown(&mut main_questions).await;
        let other_prompt = shown(&mut other_questions).await;

        prompts.cancel_owner("main");
        assert!(main_asking.await.expect("no panic").is_none());
        assert_eq!(main.withdrawn(), vec![main_prompt.id]);
        assert!(other.withdrawn().is_empty());
        assert_eq!(prompts.pending("other"), vec![other_prompt.clone()]);

        assert_eq!(
            prompts.answer("other", other_prompt.id, Answer::Secret(Secret::new("pw"))),
            Ok(())
        );
        assert!(other_asking.await.expect("no panic").is_some());
    }

    #[tokio::test]
    async fn a_session_that_stops_waiting_withdraws_its_question() {
        let prompts = Prompts::new();
        let (window, mut questions) = Window::new();
        let interaction = prompts.interaction("main", "Web 1", window.clone());
        let asking = tokio::spawn(async move { interaction.ask_secret(&password()).await });
        let prompt = shown(&mut questions).await;
        asking.abort();
        let _ = asking.await;
        assert_eq!(window.withdrawn(), vec![prompt.id]);
        assert!(prompts.pending("main").is_empty());
        assert_eq!(
            prompts.answer("main", prompt.id, Answer::Secret(Secret::new("late"))),
            Err(AnswerError::Gone)
        );
    }

    #[tokio::test]
    async fn every_question_has_an_id_of_its_own() {
        let prompts = Prompts::new();
        let (window, mut questions) = Window::new();
        let interaction = prompts.interaction("main", "Web 1", window);
        let count = Arc::new(AtomicUsize::new(0));
        let mut asking = Vec::new();
        for _ in 0..3 {
            let interaction = interaction.clone();
            let count = count.clone();
            asking.push(tokio::spawn(async move {
                if interaction.confirm_another_connection(&another()).await {
                    count.fetch_add(1, Ordering::SeqCst);
                }
            }));
        }
        let mut ids = Vec::new();
        for _ in 0..3 {
            ids.push(shown(&mut questions).await.id);
        }
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3);
        for id in ids {
            assert_eq!(prompts.answer("main", id, Answer::Accept), Ok(()));
        }
        for task in asking {
            task.await.expect("no panic");
        }
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn an_answer_never_prints_its_secret() {
        let answer = Answer::Secret(Secret::new("hunter2"));
        assert_eq!(format!("{answer:?}"), "Secret(***)");
    }

    /// A keychain in memory, for the tests: its entries, and whether it is there at all.
    #[derive(Default)]
    struct MemoryKeychain {
        entries: Mutex<HashMap<String, String>>,
    }

    impl Keychain for MemoryKeychain {
        fn available(&self) -> bool {
            true
        }
        fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
            Ok(self.entries.lock().unwrap().get(entry).map(Secret::new))
        }
        fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
            self.entries
                .lock()
                .unwrap()
                .insert(entry.into(), secret.expose().into());
            Ok(())
        }
        fn delete(&self, entry: &str) -> Result<(), KeychainError> {
            self.entries.lock().unwrap().remove(entry);
            Ok(())
        }
    }

    /// SSH-163 (SpelaionDB's ADR-090): a key's passphrase answered "remember in the keychain"
    /// is written to `key:<canonical path>` once it unlocked the key, found by the next start's
    /// interactions with no question, and "Forget" deletes the entry. One that no longer
    /// unlocks the key is deleted from the keychain. Without a keychain (the MCP server) the
    /// question does not offer it, and nothing is read.
    #[tokio::test]
    async fn a_passphrase_remembered_in_the_keychain_serves_after_a_restart_until_forgotten() {
        let keychain = Arc::new(MemoryKeychain::default());
        let key =
            std::env::temp_dir().join(format!("spelaion-keychain-key-{}", std::process::id()));
        std::fs::write(&key, "a key").unwrap();
        let canonical_key = canonical(&key);
        let entry = format!("key:{}", canonical_key.display());
        let request = SecretRequest::KeyPassphrase {
            hop: 0,
            path: key.clone(),
            retry: false,
            can_remember: true,
        };

        let prompts = Prompts::with_keychain(keychain.clone());
        let (window, mut questions) = Window::new();
        let first = prompts.interaction("main", "web-1", window);
        let asking = tokio::spawn({
            let first = first.clone();
            let request = request.clone();
            async move { first.ask_key_passphrase(&request).await }
        });
        let prompt = shown(&mut questions).await;
        assert!(matches!(
            prompt.question,
            Question::KeyPassphrase {
                can_keep: true,
                can_remember: true,
                ..
            }
        ));
        prompts
            .answer(
                "main",
                prompt.id,
                Answer::SecretToRemember(Secret::new("open-sesame")),
            )
            .unwrap();
        let answer = asking.await.unwrap().expect("answered");
        assert!(answer.remember);
        assert!(
            keychain.entries.lock().unwrap().is_empty(),
            "nothing before it unlocked the key"
        );
        first
            .remember_passphrase(&canonical_key, &answer.passphrase)
            .await;
        assert_eq!(
            keychain
                .entries
                .lock()
                .unwrap()
                .get(&entry)
                .map(String::as_str),
            Some("open-sesame")
        );

        // The next start: nothing unlocked in memory, the keychain answers, nobody is asked.
        let restarted = Prompts::with_keychain(keychain.clone());
        assert!(restarted.passphrase_in_keychain(&key));
        let (window, _questions) = Window::new();
        let second = restarted.interaction("main", "web-2", window);
        assert_eq!(
            second
                .remembered_passphrase(&canonical_key)
                .await
                .expect("from the keychain")
                .expose(),
            "open-sesame"
        );
        // It no longer unlocks the key (the key changed): deleted from the keychain.
        second.forget_passphrase(&canonical_key).await;
        assert!(!restarted.passphrase_in_keychain(&key));

        // "Forget passphrase" on the page.
        keychain
            .entries
            .lock()
            .unwrap()
            .insert(entry.clone(), "open-sesame".into());
        restarted.forget_passphrase_in_keychain(&key).unwrap();
        assert!(keychain.entries.lock().unwrap().get(&entry).is_none());

        // Without a keychain: not offered, never read.
        keychain
            .entries
            .lock()
            .unwrap()
            .insert(entry.clone(), "open-sesame".into());
        let bare = Prompts::new();
        let (window, mut questions) = Window::new();
        let third = bare.interaction("main", "web-3", window);
        assert!(third.remembered_passphrase(&canonical_key).await.is_none());
        let asking = tokio::spawn({
            let third = third.clone();
            async move { third.ask_key_passphrase(&request).await }
        });
        let prompt = shown(&mut questions).await;
        assert!(matches!(
            prompt.question,
            Question::KeyPassphrase {
                can_remember: false,
                ..
            }
        ));
        assert_eq!(
            bare.answer(
                "main",
                prompt.id,
                Answer::SecretToRemember(Secret::new("x"))
            ),
            Err(AnswerError::DoesNotFit),
            "a keychain answer to a question that did not offer it is refused"
        );
        assert!(asking.await.unwrap().is_none());
        let _ = std::fs::remove_file(&key);
    }
}
