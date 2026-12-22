//! System notifications (SSH-307, TERM-15; ADR-039), over `notify-rust`: the one place of the
//! app that raises one. What a notification may say is a closed list, [`Notice`]: the name of
//! what it is about, and a sentence of the app's own. A session's output, a command line or a
//! secret has no way in, because people see notifications on locked and shared screens.
//!
//! Whether to raise one is the caller's to decide, and so is its setting and that setting's
//! default: a session's notices are off until asked for ([`notify_session`]), an agent's call
//! waiting is on by default (ADR-039). A computer with no notification service, or one that refuses, changes nothing for
//! the person's sessions: the failure goes to the app's standard error and nowhere else.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, Manager, State};

use crate::error::CmdResult;
use crate::sessions::{SessionIdItem, Sessions, core};

/// What a system notification can say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Notice {
    /// Something happened in a session the person is not looking at.
    Session { name: String, what: ToldItem },
    /// An agent's call waits for the person's approval (ADR-039, SSH-318).
    Approval {
        /// The agent's client, as it named itself.
        client: String,
        /// The server or the cluster entry, as the person sees it: never the container or the
        /// pod, which the agent named.
        server: String,
        asks: Asks,
    },
}

/// What kind of call waits, with nothing of what it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asks {
    RunCommand,
    WriteFile,
    SendInput,
}

/// What there is to tell of a session, as `src/tell.ts` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ToldItem {
    /// What ran in it ended, or it did.
    Finished,
    /// It went quiet, which is not the same as finished.
    Quiet,
    /// Its connection was lost.
    Lost,
}

/// The language the interface is shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum InterfaceLanguageItem {
    #[default]
    En,
    Es,
}

/// What the notifications of this run share.
#[derive(Default)]
pub(crate) struct Notifications {
    /// The one the page shows, told by it: only the page knows the system's languages.
    language: Mutex<InterfaceLanguageItem>,
    /// Linux's last ones. Some notification services (GNOME's) take a notification away when
    /// the connection that sent it closes, and its handle is what keeps that open.
    #[cfg(target_os = "linux")]
    shown: Mutex<std::collections::VecDeque<notify_rust::NotificationHandle>>,
}

/// How many of Linux's notifications are kept from going away.
#[cfg(target_os = "linux")]
const KEPT: usize = 8;

/// The texts, which the page's own checks keep in both languages.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Texts {
    finished: String,
    quiet: String,
    lost: String,
    run_command: String,
    write_file: String,
    send_input: String,
}

fn texts(language: InterfaceLanguageItem) -> Result<Texts, serde_json::Error> {
    serde_json::from_str(match language {
        InterfaceLanguageItem::En => include_str!("../../src/locales/en/notifications.json"),
        InterfaceLanguageItem::Es => include_str!("../../src/locales/es/notifications.json"),
    })
}

/// A notification's two parts, as plain text. The name of what it is about is in the title, and
/// an agent's call waiting is said there whole, with no body.
#[derive(Debug, PartialEq, Eq)]
struct Message {
    title: String,
    body: String,
}

fn message(notice: Notice, texts: Texts) -> Message {
    match notice {
        Notice::Session { name, what } => Message {
            title: one_line(&name, NAME_CHARS),
            body: match what {
                ToldItem::Finished => texts.finished,
                ToldItem::Quiet => texts.quiet,
                ToldItem::Lost => texts.lost,
            },
        },
        Notice::Approval {
            client,
            server,
            asks,
        } => Message {
            title: named(
                &match asks {
                    Asks::RunCommand => texts.run_command,
                    Asks::WriteFile => texts.write_file,
                    Asks::SendInput => texts.send_input,
                },
                &one_line(&client, CLIENT_CHARS),
                &one_line(&server, NAME_CHARS),
            ),
            body: String::new(),
        },
    }
}

/// The longest name shown, in characters: the systems cut a title much sooner.
const NAME_CHARS: usize = 100;

/// The longest name of an agent's client: it is the agent's own word, and what it asks and on
/// which server come after it.
const CLIENT_CHARS: usize = 60;

/// A name on one line and of at most `most` characters. It may come from a team's file or from an
/// agent, so none of its characters turns the direction of the text around it either.
fn one_line(name: &str, most: usize) -> String {
    let turns = |c: char| matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let mut line: String = name
        .chars()
        .filter(|c| !turns(*c))
        .map(|c| if breaks(c) { ' ' } else { c })
        .collect();
    if let Some((cut, _)) = line.char_indices().nth(most) {
        line.truncate(cut);
        line.push('…');
    }
    line
}

/// `text` with its `{{client}}` and `{{server}}` filled in. A name that holds one of them is shown
/// as it is, never filled in itself.
fn named(text: &str, client: &str, server: &str) -> String {
    text.split("{{client}}")
        .map(|part| part.replace("{{server}}", server))
        .collect::<Vec<_>>()
        .join(client)
}

/// Shows `notice` as a system notification, in the interface's language. It returns at once:
/// the system may take its time, and what it answers changes nothing here. In a test that keeps
/// the app off the person's screen it shows nothing (SSH-326).
pub(crate) fn raise(app: &AppHandle, notice: Notice) {
    if crate::windows::offscreen() {
        return;
    }
    let app = app.clone();
    // Reaching the system waits for its answer, so never on a thread the sessions use.
    tauri::async_runtime::spawn_blocking(move || {
        let notifications = app.state::<Notifications>();
        let language = notifications
            .language
            .lock()
            .map(|language| *language)
            .unwrap_or_default();
        let shown = texts(language)
            .map_err(|error| error.to_string())
            .and_then(|texts| {
                show(&message(notice, texts), &app.config().identifier)
                    .map_err(|error| error.to_string())
            });
        match shown {
            Ok(handle) => notifications.keep(handle),
            // Only what the system said: neither the name nor the text.
            Err(error) => eprintln!("the system showed no notification: {error}"),
        }
    });
}

/// Hands `message` to the system. `identifier` is the app's own, under which its installer
/// registers it: Windows shows nothing from a build that was never installed.
fn show(
    message: &Message,
    identifier: &str,
) -> Result<notify_rust::NotificationHandle, notify_rust::error::Error> {
    let mut notification = notify_rust::Notification::new();
    notification.summary(&message.title).body(&message.body);
    #[cfg(target_os = "linux")]
    {
        let _ = identifier;
        notification
            .body(&unmarked(&message.body))
            .appname("SpelaionSSH")
            .auto_icon();
    }
    #[cfg(windows)]
    notification.app_id(identifier);
    // Without it the crate asks the person where an application is. It is set once a run; again
    // it is refused, and changes nothing.
    #[cfg(target_os = "macos")]
    let _ = notify_rust::set_application(identifier);
    notification.show()
}

/// Linux's notification services read the body, and only the body, as markup: without this a name
/// in it could be a link or a picture.
#[cfg(target_os = "linux")]
fn unmarked(body: &str) -> String {
    body.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl Notifications {
    #[cfg(target_os = "linux")]
    fn keep(&self, handle: notify_rust::NotificationHandle) {
        if let Ok(mut shown) = self.shown.lock() {
            shown.push_back(handle);
            if shown.len() > KEPT {
                shown.pop_front();
            }
        }
    }

    /// Nothing to keep. On macOS letting the handle go is what sends the notification.
    #[cfg(not(target_os = "linux"))]
    fn keep(&self, handle: notify_rust::NotificationHandle) {
        drop(handle);
    }
}

/// The page shows the interface in `language`: the notifications follow it.
#[command]
pub fn set_interface_language(
    language: InterfaceLanguageItem,
    notifications: State<'_, Notifications>,
) {
    if let Ok(mut current) = notifications.language.lock() {
        *current = language;
    }
}

/// `what` happened in `session`, which the person is not looking at: a system notification
/// says so, if their settings ask for them. The page says only which session and what; the name
/// is the core's, and there is nothing else to say.
#[command]
pub async fn notify_session(
    session: SessionIdItem,
    what: ToldItem,
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    if !crate::settings::current().notices.system {
        return Ok(());
    }
    let name = core(&state)?
        .sessions()
        .into_iter()
        .find(|summary| summary.session.0 == session.0)
        .map(|summary| summary.name);
    if let Some(name) = name {
        raise(&app, Notice::Session { name, what });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANGUAGES: [InterfaceLanguageItem; 2] =
        [InterfaceLanguageItem::En, InterfaceLanguageItem::Es];
    const TOLD: [ToldItem; 3] = [ToldItem::Finished, ToldItem::Quiet, ToldItem::Lost];

    fn of(name: &str, what: ToldItem, language: InterfaceLanguageItem) -> Message {
        let notice = Notice::Session {
            name: name.into(),
            what,
        };
        message(notice, texts(language).unwrap())
    }

    #[test]
    fn it_names_the_server_and_says_what_happened_in_the_interfaces_language() {
        let english = of("web-1", ToldItem::Finished, InterfaceLanguageItem::En);
        assert_eq!(english.title, "web-1");
        assert_eq!(english.body, "What was running has finished.");
        let spanish = of("web-1", ToldItem::Finished, InterfaceLanguageItem::Es);
        assert_eq!(spanish.title, "web-1");
        assert_ne!(spanish.body, english.body);
    }

    #[test]
    fn each_thing_told_has_words_of_its_own_and_quiet_is_not_said_as_finished() {
        for language in LANGUAGES {
            let bodies = TOLD.map(|what| of("web-1", what, language).body);
            assert!(bodies.iter().all(|body| !body.trim().is_empty()));
            assert_ne!(bodies[0], bodies[1]);
            assert_ne!(bodies[1], bodies[2]);
            assert_ne!(bodies[0], bodies[2]);
        }
    }

    #[test]
    fn a_sessions_name_is_the_title_and_never_part_of_the_body() {
        for language in LANGUAGES {
            for what in TOLD {
                let odd = of("<b>prod</b>", what, language);
                assert_eq!(odd.title, "<b>prod</b>");
                assert_eq!(odd.body, of("web-1", what, language).body);
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn nothing_in_a_body_is_markup() {
        assert_eq!(
            unmarked("<a href='x'>R&D</a> &lt;"),
            "&lt;a href='x'&gt;R&amp;D&lt;/a&gt; &amp;lt;"
        );
    }

    #[test]
    fn a_name_stays_on_one_line_and_is_cut_when_too_long() {
        assert_eq!(one_line("web\n1\u{1b}[31m", 100), "web 1 [31m");
        assert_eq!(one_line("web\u{202e}1\u{2028}", 100), "web1 ");
        assert_eq!(one_line(&"é".repeat(100), 100), "é".repeat(100));
        assert_eq!(
            one_line(&"é".repeat(101), 100),
            format!("{}…", "é".repeat(100))
        );
    }

    /// The whole notification of a call waiting, as the app would show it.
    fn waiting(client: &str, server: &str, asks: Asks, language: InterfaceLanguageItem) -> Message {
        let notice = Notice::Approval {
            client: client.into(),
            server: server.into(),
            asks,
        };
        message(notice, texts(language).unwrap())
    }

    #[test]
    fn a_call_waiting_says_who_asks_for_what_and_where_and_nothing_else() {
        let (en, es) = (InterfaceLanguageItem::En, InterfaceLanguageItem::Es);
        for (asks, language, said) in [
            (
                Asks::RunCommand,
                en,
                "Claude Code asks to run a command on web-1",
            ),
            (
                Asks::WriteFile,
                en,
                "Claude Code asks to write a file on web-1",
            ),
            (
                Asks::SendInput,
                en,
                "Claude Code asks to type into its shell on web-1",
            ),
            (
                Asks::RunCommand,
                es,
                "Claude Code pide ejecutar un comando en web-1",
            ),
            (
                Asks::WriteFile,
                es,
                "Claude Code pide escribir un archivo en web-1",
            ),
            (
                Asks::SendInput,
                es,
                "Claude Code pide escribir en su shell de web-1",
            ),
        ] {
            let shown = waiting("Claude Code", "web-1", asks, language);
            assert_eq!((shown.title.as_str(), shown.body.as_str()), (said, ""));
        }
    }

    #[test]
    fn a_client_cannot_make_its_notification_say_another_thing() {
        let long = waiting(
            &"x".repeat(200),
            "web-1",
            Asks::RunCommand,
            InterfaceLanguageItem::En,
        );
        assert_eq!(
            long.title,
            format!("{}… asks to run a command on web-1", "x".repeat(60))
        );
        let odd = waiting(
            "a\n{{server}}\u{202e}",
            "{{client}}",
            Asks::RunCommand,
            InterfaceLanguageItem::En,
        );
        assert_eq!(
            odd.title,
            "a {{server}} asks to run a command on {{client}}"
        );
    }
}
