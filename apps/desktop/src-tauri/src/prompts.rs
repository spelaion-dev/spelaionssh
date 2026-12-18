//! Prompts in the window (SSH-22, ADR-007): the questions a session asks while it connects
//! (an unknown server's key, a key's passphrase, a password, a keyboard-interactive question, a
//! second connection), shown as dialogs in the window that opened the session.
//!
//! The core's `Prompts` decides everything: what is asked, which answer fits which question,
//! who may answer. This module only carries a question to its window ([`WindowAsker`], the
//! `PromptEvent` emitted to that window alone) and the person's answer back
//! ([`answer_prompt`]). A secret typed in a dialog arrives as [`SecretText`], which becomes a
//! `Secret` as it is read from the request and is never printed, stored or sent anywhere but to
//! the core. A changed host key is never a question: it is the session's failure, shown in its
//! tab, and nothing here could accept it.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};
use specta::Type;
use spelaionssh_core::{
    Answer, AnswerError, Asker, AskerGone, Interaction, Prompt, PromptId, Prompts, Question, Secret,
};
use spelaionssh_desktop_macros::command;
use tauri::{Manager, State, WebviewWindow};
use tauri_specta::Event;

use crate::error::{CmdResult, CommandError};
use crate::sessions::Sessions;

/// A question's id on the page. Exact up to 2^53, far past any run of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct PromptIdItem(#[specta(type = u32)] pub u64);

fn small(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// What is asked. Every `hop` is 0-based, as the core counts it; the page shows it from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum QuestionItem {
    /// A server whose key no `known_hosts` holds: accepting it stores the key in the app's own
    /// file.
    UnknownHost {
        hop: u32,
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        /// The key is a post-quantum hybrid one (ADR-029): the question says so.
        post_quantum: bool,
    },
    KeyPassphrase {
        hop: u32,
        key_file: String,
        retry: bool,
        /// The window offers to keep the key unlocked until the app closes (checked by
        /// default); the answer is then `secretUntilClosed`.
        can_keep: bool,
        /// The window offers to remember it in the system keychain too (unticked); the answer
        /// is then `secretToRemember`.
        can_remember: bool,
    },
    Password {
        hop: u32,
        user: String,
        host: String,
        /// The window may offer to remember it in the system keychain; the answer is then
        /// `secretToRemember`.
        can_remember: bool,
    },
    ProxyPassword {
        user: String,
        host: String,
    },
    /// A keyboard-interactive question; `echo` says whether what is typed may be shown.
    Challenge {
        hop: u32,
        host: String,
        instructions: String,
        prompt: String,
        echo: bool,
    },
    AnotherConnection {
        host: String,
        port: u16,
        user: String,
        limit: u32,
    },
    /// A team folder asks, for the first time, to run the person's own tool `tool` (which
    /// starts `program`) before its server connects (ADR-018): accepting lets that folder run
    /// that tool from then on.
    ToolBeforeConnecting {
        tool: String,
        program: String,
        folder: String,
    },
}

impl From<&Question> for QuestionItem {
    fn from(question: &Question) -> Self {
        match question {
            Question::UnknownHost {
                hop,
                host,
                port,
                algorithm,
                fingerprint,
                post_quantum,
            } => Self::UnknownHost {
                hop: small(*hop),
                host: host.clone(),
                port: *port,
                algorithm: algorithm.clone(),
                fingerprint: fingerprint.clone(),
                post_quantum: *post_quantum,
            },
            Question::KeyPassphrase {
                hop,
                key_file,
                retry,
                can_keep,
                can_remember,
            } => Self::KeyPassphrase {
                hop: small(*hop),
                key_file: key_file.display().to_string(),
                retry: *retry,
                can_keep: *can_keep,
                can_remember: *can_remember,
            },
            Question::Password {
                hop,
                user,
                host,
                can_remember,
            } => Self::Password {
                hop: small(*hop),
                user: user.clone(),
                host: host.clone(),
                can_remember: *can_remember,
            },
            Question::ProxyPassword { user, host } => Self::ProxyPassword {
                user: user.clone(),
                host: host.clone(),
            },
            Question::Challenge {
                hop,
                host,
                instructions,
                prompt,
                echo,
            } => Self::Challenge {
                hop: small(*hop),
                host: host.clone(),
                instructions: instructions.clone(),
                prompt: prompt.clone(),
                echo: *echo,
            },
            Question::AnotherConnection {
                host,
                port,
                user,
                limit,
            } => Self::AnotherConnection {
                host: host.clone(),
                port: *port,
                user: user.clone(),
                limit: small(*limit),
            },
            Question::ToolBeforeConnecting {
                tool,
                program,
                folder,
            } => Self::ToolBeforeConnecting {
                tool: tool.clone(),
                program: program.clone(),
                folder: folder.display().to_string(),
            },
        }
    }
}

/// A question waiting for the person, naming the connection that asks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PromptItem {
    pub id: PromptIdItem,
    pub connection: String,
    pub question: QuestionItem,
}

impl From<&Prompt> for PromptItem {
    fn from(prompt: &Prompt) -> Self {
        Self {
            id: PromptIdItem(prompt.id.0),
            connection: prompt.connection.clone(),
            question: QuestionItem::from(&prompt.question),
        }
    }
}

/// What the core asks this window, or stops asking it. Emitted to the window that opened the
/// session, and to no other.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum PromptEvent {
    Asked {
        prompt: PromptItem,
    },
    /// No longer waiting: its session was closed while it asked.
    Withdrawn {
        id: PromptIdItem,
    },
}

/// A secret typed in a dialog. It becomes a `Secret` as the request is read; it prints as `***`
/// and cannot be serialized, so it never goes back to the page, into an event or a log.
#[derive(Type)]
#[specta(transparent)]
pub struct SecretText(#[specta(type = String)] Secret);

impl SecretText {
    /// The secret, for the core.
    pub(crate) fn into_secret(self) -> Secret {
        self.0
    }
}

impl<'de> Deserialize<'de> for SecretText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|text| SecretText(Secret::new(text)))
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// The person's answer. Which answer fits which question is the core's to check: one that does
/// not fit cancels the question.
#[derive(Debug, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AnswerItem {
    Cancel,
    /// Trust the unknown server's key, or open the second connection.
    Accept,
    Secret {
        secret: SecretText,
    },
    /// A password to remember in the system keychain once the server accepts it: only for a
    /// question that offers it (`canRemember`).
    SecretToRemember {
        secret: SecretText,
    },
    /// A key's passphrase, the key kept unlocked until the app closes once it unlocked it:
    /// only for a question that offers it (`canKeep`).
    SecretUntilClosed {
        secret: SecretText,
    },
}

impl From<AnswerItem> for Answer {
    fn from(answer: AnswerItem) -> Self {
        match answer {
            AnswerItem::Cancel => Answer::Cancel,
            AnswerItem::Accept => Answer::Accept,
            AnswerItem::Secret { secret } => Answer::Secret(secret.0),
            AnswerItem::SecretToRemember { secret } => Answer::SecretToRemember(secret.0),
            AnswerItem::SecretUntilClosed { secret } => Answer::SecretUntilClosed(secret.0),
        }
    }
}

/// Shows a session's questions in the window that opened it. A window that is gone sees
/// nothing: its questions are cancelled.
struct WindowAsker {
    app: tauri::AppHandle,
    window: String,
}

impl Asker for WindowAsker {
    fn ask(&self, prompt: &Prompt) -> Result<(), AskerGone> {
        if self.app.get_webview_window(&self.window).is_none() {
            return Err(AskerGone);
        }
        PromptEvent::Asked {
            prompt: PromptItem::from(prompt),
        }
        .emit_to(&self.app, self.window.as_str())
        .map_err(|_| AskerGone)
    }

    fn withdraw(&self, id: PromptId) {
        let _ = PromptEvent::Withdrawn {
            id: PromptIdItem(id.0),
        }
        .emit_to(&self.app, self.window.as_str());
    }
}

/// The `Interaction` a session opened from `window` asks through: its questions are dialogs in
/// that window, naming `connection`, and only that window may answer them.
pub fn interaction(
    prompts: &Prompts,
    window: &WebviewWindow,
    connection: String,
) -> Arc<dyn Interaction> {
    let label = window.label().to_string();
    prompts.interaction(
        label.clone(),
        connection,
        Arc::new(WindowAsker {
            app: window.app_handle().clone(),
            window: label,
        }),
    )
}

fn prompts(state: &State<'_, Option<Sessions>>) -> CmdResult<Prompts> {
    state
        .as_ref()
        .map(|sessions| sessions.prompts.clone())
        .ok_or(CommandError::NoPersonalFolder)
}

/// Answers a question this window was asked.
#[command]
pub async fn answer_prompt(
    prompt: PromptIdItem,
    answer: AnswerItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    prompts(&state)?
        .answer(window.label(), PromptId(prompt.0), answer.into())
        .map_err(|error| match error {
            AnswerError::Gone => CommandError::PromptGone,
            AnswerError::DoesNotFit => CommandError::PromptCancelled,
        })
}

/// What "Lock keys" forgot: how many keys were unlocked, and how many typed passwords were kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct LockedItem {
    pub keys: u32,
    pub passwords: u32,
}

/// "Lock keys" (SSH-134, ADR-025): forgets every key unlocked until the app closes and every
/// typed password kept for a server's other connections, at once. The next connection that
/// needs one asks for it again.
#[command]
pub async fn lock_keys(state: State<'_, Option<Sessions>>) -> CmdResult<LockedItem> {
    let keys = prompts(&state)?.unlocked_keys().lock_all();
    let passwords = crate::sessions::core(&state)?
        .typed_passwords()
        .forget_all();
    Ok(LockedItem {
        keys: small(keys),
        passwords: small(passwords),
    })
}

/// How many typed passwords are kept for one server (ADR-025): its name, never a password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct KeptPasswordsItem {
    pub connection: crate::connections::ConnectionKeyItem,
    pub name: String,
    pub passwords: u32,
}

/// The typed passwords kept now, counted by server: each serves its server's other connections
/// while a connection it logged in is up.
#[command]
pub async fn typed_passwords(
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<KeptPasswordsItem>> {
    Ok(crate::sessions::core(&state)?
        .typed_passwords()
        .by_server()
        .into_iter()
        .map(|server| KeptPasswordsItem {
            connection: (&server.connection).into(),
            name: server.name,
            passwords: small(server.passwords),
        })
        .collect())
}

/// How many keys are unlocked until the app closes now.
#[command]
pub async fn unlocked_keys(state: State<'_, Option<Sessions>>) -> CmdResult<u32> {
    Ok(small(prompts(&state)?.unlocked_keys().count()))
}

/// The questions still waiting for this window, oldest first: for a page that starts again
/// (reloaded) while a session waits for an answer.
#[command]
pub async fn pending_prompts(
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<PromptItem>> {
    Ok(prompts(&state)?
        .pending(window.label())
        .iter()
        .map(PromptItem::from)
        .collect())
}

/// A window that is gone answers nothing: its questions are cancelled, and its sessions fail
/// as cancelled.
pub fn window_gone(window: &tauri::Window) {
    if let Some(sessions) = window.state::<Option<Sessions>>().as_ref() {
        sessions.prompts.cancel_owner(window.label());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_secret_becomes_a_secret_and_never_prints() {
        let answer: AnswerItem =
            serde_json::from_str(r#"{"kind":"secret","secret":"hunter2"}"#).expect("an answer");
        assert_eq!(format!("{answer:?}"), "Secret { secret: *** }");
        match Answer::from(answer) {
            Answer::Secret(secret) => assert_eq!(secret.expose(), "hunter2"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_answer_reads_as_the_page_writes_it() {
        for (text, expected) in [
            (r#"{"kind":"cancel"}"#, "Cancel"),
            (r#"{"kind":"accept"}"#, "Accept"),
        ] {
            let answer: AnswerItem = serde_json::from_str(text).expect("an answer");
            assert_eq!(format!("{:?}", Answer::from(answer)), expected);
        }
        // Nothing else is an answer.
        assert!(serde_json::from_str::<AnswerItem>(r#"{"kind":"trust"}"#).is_err());
    }
}
