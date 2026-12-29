//! The person's own X server (SSH-133, ADR-018): started and stopped for them, as WinSSHTerm
//! does with VcXsrv.
//!
//! It is one more of the person's tools: only their settings name its program and arguments,
//! never a team folder, and it runs from that list, never a shell line. The app downloads and
//! installs nothing. It is started by the settings page's Start, when the app starts, or when
//! the first session with X11 forwarding opens and no X server answers, as the settings say.
//! Starting is not waited on forever: a display that does not answer within
//! [`START_LIMIT`] is the session's "no X server" notice, and what was started is stopped.
//!
//! Only what the app started is ever stopped: an X server that was already running is left
//! alone. The started one is stopped by the settings page's Stop, when the app closes
//! ([`XServer::stop`]), and when the core is dropped.

use std::sync::Arc;
use std::time::{Duration, Instant};

use spelaion_transport::X11Display;
use spelaionssh_config::{XServerSettings, XServerStart};
use tokio::sync::Mutex;

use crate::session::LifeId;
use crate::under_way::{Going, Starts, Work};

/// How long a started X server is given to answer at its display.
pub const START_LIMIT: Duration = Duration::from_secs(10);

/// How long a display is given to answer when only asked whether it does.
const ANSWER_NOW: Duration = Duration::from_millis(500);

/// How often a starting X server's display is tried.
const TRY_EVERY: Duration = Duration::from_millis(200);

/// The display when neither the settings nor the app's `DISPLAY` names one, and an X server is
/// set: the one VcXsrv and XQuartz take by default.
const DEFAULT_DISPLAY: &str = ":0";

/// What the person's X server is doing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XServerState {
    /// No program is set, and nothing answers at the display.
    NotSet,
    /// Nothing answers at the display.
    Off,
    /// The X server the app started answers.
    Started,
    /// An X server the app did not start answers: the app leaves it alone.
    AlreadyRunning,
}

/// The X server's state, at which display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XServerStatus {
    /// `None` when there is none to try: no display set, no `DISPLAY` and no program.
    pub display: Option<String>,
    pub state: XServerState,
}

/// What a session with X11 forwarding gets from the X server before it asks the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ForSession {
    /// The settings do not have the app start one: the session checks its display itself.
    NotStarted,
    /// An X server answers at `display`.
    Answers { display: String },
    /// It was started, or tried, and does not answer: the session goes on without X11.
    Unavailable { display: String, why: String },
}

/// The person's X server, shared by the core and its sessions. Cloning it shares it.
#[derive(Clone, Default)]
pub struct XServer {
    inner: Arc<Mutex<Inner>>,
    /// Where the one the app started is under way.
    starts: Starts,
}

#[derive(Default)]
struct Inner {
    settings: XServerSettings,
    /// The settings' `connection.x11_display`; empty for none.
    display: String,
    /// What the app started, while it runs. Killed when dropped.
    child: Option<Started>,
}

/// An X server the app started. It is under way until this is dropped.
struct Started {
    child: tokio::process::Child,
    _going: Going,
}

impl Inner {
    /// The display to start and try: the settings', else the app's `DISPLAY`, else `:0` when
    /// an X server is set.
    fn display(&self) -> Option<String> {
        let set = self.display.trim();
        if !set.is_empty() {
            return Some(set.to_owned());
        }
        if let Ok(display) = std::env::var("DISPLAY")
            && !display.trim().is_empty()
        {
            return Some(display.trim().to_owned());
        }
        (!self.settings.program.trim().is_empty()).then(|| DEFAULT_DISPLAY.to_owned())
    }

    /// Forgets the started X server if it ended on its own.
    fn reap(&mut self) {
        if let Some(started) = &mut self.child
            && !matches!(started.child.try_wait(), Ok(None))
        {
            self.child = None;
        }
    }
}

impl XServer {
    /// With what it starts told in `starts`.
    pub(crate) fn new(starts: Starts) -> Self {
        Self {
            inner: Arc::default(),
            starts,
        }
    }

    /// Forgets the one the app started if it ended on its own. While it is being started or
    /// asked for, whoever does it sees that.
    pub(crate) fn forget_ended(&self) {
        if let Ok(mut inner) = self.inner.try_lock() {
            inner.reap();
        }
    }

    /// The settings now: its program, its arguments, when to start it, and the display. What
    /// was started goes on running until stopped.
    pub async fn set(&self, settings: XServerSettings, display: String) {
        let mut inner = self.inner.lock().await;
        inner.settings = settings;
        inner.display = display;
    }

    /// Whether an X server answers, and whether the app started it.
    pub async fn status(&self) -> XServerStatus {
        let mut inner = self.inner.lock().await;
        inner.reap();
        let Some(text) = inner.display() else {
            return XServerStatus {
                display: None,
                state: XServerState::NotSet,
            };
        };
        let answers = match X11Display::parse(&text) {
            Ok(display) => display.answers(ANSWER_NOW).await.is_ok(),
            Err(_) => false,
        };
        let state = match (answers, inner.child.is_some()) {
            (true, true) => XServerState::Started,
            (true, false) => XServerState::AlreadyRunning,
            (false, _) if inner.settings.program.trim().is_empty() => XServerState::NotSet,
            (false, _) => XServerState::Off,
        };
        XServerStatus {
            display: Some(text),
            state,
        }
    }

    /// Starts the X server unless one answers at the display, and waits until it answers, for
    /// at most [`START_LIMIT`]. `Err` says why there is none, in the person's terms; one that
    /// started and did not answer is stopped.
    pub async fn start(&self) -> Result<XServerStatus, String> {
        let mut inner = self.inner.lock().await;
        start_locked(&mut inner, &self.starts, None).await
    }

    /// Starts it when the settings say so with the app (`with_app`); otherwise nothing.
    pub async fn start_with_app(&self) -> Option<Result<XServerStatus, String>> {
        let mut inner = self.inner.lock().await;
        if inner.settings.start != XServerStart::WithApp || inner.settings.program.trim().is_empty()
        {
            return None;
        }
        Some(start_locked(&mut inner, &self.starts, None).await)
    }

    /// Stops the X server the app started, if it runs; one it did not start is left alone.
    /// Returns whether it stopped one.
    pub async fn stop(&self) -> bool {
        let mut inner = self.inner.lock().await;
        inner.reap();
        let Some(mut started) = inner.child.take() else {
            return false;
        };
        let _ = started.child.kill().await;
        true
    }

    /// For a session with X11 forwarding (SSH-72): an X server answering at the display,
    /// started first when the settings have the app start one. `life` is the session's.
    pub(crate) async fn for_session(&self, life: Option<LifeId>) -> ForSession {
        let mut inner = self.inner.lock().await;
        let starts = match inner.settings.start {
            XServerStart::Never => false,
            XServerStart::WithApp | XServerStart::FirstSession => {
                !inner.settings.program.trim().is_empty()
            }
        };
        if !starts {
            return ForSession::NotStarted;
        }
        match start_locked(&mut inner, &self.starts, life).await {
            Ok(XServerStatus {
                display: Some(display),
                ..
            }) => ForSession::Answers { display },
            Ok(XServerStatus { display: None, .. }) => ForSession::NotStarted,
            Err(why) => ForSession::Unavailable {
                display: inner
                    .display()
                    .unwrap_or_else(|| DEFAULT_DISPLAY.to_owned()),
                why,
            },
        }
    }
}

/// Starts it for the session in its life `life`, or for the person. Not while an update of the app
/// is installed, unless it is for a session that was live before.
async fn start_locked(
    inner: &mut Inner,
    starts: &Starts,
    life: Option<LifeId>,
) -> Result<XServerStatus, String> {
    inner.reap();
    let Some(text) = inner.display() else {
        return Err(no_x_server(
            "no display is set in the settings, and the app has no DISPLAY",
        ));
    };
    let display = X11Display::parse(&text)?;
    if display.answers(ANSWER_NOW).await.is_ok() {
        let state = if inner.child.is_some() {
            XServerState::Started
        } else {
            XServerState::AlreadyRunning
        };
        return Ok(XServerStatus {
            display: Some(text),
            state,
        });
    }
    let program_text = inner.settings.program.trim().to_owned();
    if program_text.is_empty() {
        return Err(no_x_server(&format!("nothing answers at {text}")));
    }
    if inner.child.is_none() {
        let program = crate::tools::find_program(&program_text)
            .map_err(|why| format!("the X server of the settings: {why}"))?;
        let going = starts
            .start(|id| Work::XServer(id, life))
            .map_err(|refused| refused.to_string())?;
        // From its list of arguments: no shell reads them.
        let child = tokio::process::Command::new(&program)
            .args(&inner.settings.args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                format!(
                    "the X server {} could not start: {error}",
                    program.display()
                )
            })?;
        inner.child = Some(Started {
            child,
            _going: going,
        });
    }
    let deadline = Instant::now() + START_LIMIT;
    loop {
        if display.answers(ANSWER_NOW).await.is_ok() {
            return Ok(XServerStatus {
                display: Some(text),
                state: XServerState::Started,
            });
        }
        if let Some(started) = &mut inner.child
            && let Ok(Some(status)) = started.child.try_wait()
        {
            inner.child = None;
            return Err(match status.code() {
                Some(code) => format!(
                    "the X server {program_text} ended with exit status {code} before it answered \
                     at {text}"
                ),
                None => format!("the X server {program_text} ended before it answered at {text}"),
            });
        }
        if Instant::now() >= deadline {
            if let Some(mut started) = inner.child.take() {
                let _ = started.child.kill().await;
            }
            return Err(format!(
                "the X server {program_text} did not answer at {text} within {} s: it was stopped",
                START_LIMIT.as_secs()
            ));
        }
        tokio::time::sleep(TRY_EVERY).await;
    }
}

/// Why there is no X server, with what to do: the app installs none.
pub(crate) fn no_x_server(why: &str) -> String {
    format!(
        "{why}. Start an X server (VcXsrv on Windows, XQuartz on macOS, your desktop's on Linux), \
         or set one in the settings for the app to start"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn with_no_program_nothing_starts_and_the_message_says_what_to_install() {
        let server = XServer::default();
        // A display nothing listens on.
        server
            .set(XServerSettings::default(), "127.0.0.1:59".into())
            .await;
        assert_eq!(server.for_session(None).await, ForSession::NotStarted);
        let why = server.start().await.unwrap_err();
        assert!(why.contains("nothing answers at 127.0.0.1:59"), "{why}");
        assert!(why.contains("VcXsrv"), "{why}");
        assert_eq!(server.status().await.state, XServerState::NotSet);
        assert!(server.start_with_app().await.is_none());
        assert!(!server.stop().await);
    }

    /// The person was told of the session: it brings its X server, held or not (SSH-429).
    #[tokio::test]
    async fn while_an_update_is_installed_it_starts_only_for_a_session_live_before() {
        let starts = Starts::default();
        let server = XServer::new(starts.clone());
        // A program that ends at once, without having answered.
        let settings = XServerSettings {
            program: std::env::current_exe().unwrap().display().to_string(),
            args: vec!["--list".into()],
            start: XServerStart::FirstSession,
        };
        server.set(settings, "127.0.0.1:59".into()).await;
        starts.hold(true);
        let mut said = Vec::new();
        for life in [None, Some(LifeId(1))] {
            match server.for_session(life).await {
                ForSession::Unavailable { why, .. } => said.push(why),
                other => panic!("{other:?}"),
            }
        }
        assert!(said[0].contains("update"), "{said:?}");
        assert!(said[1].contains("before it answered"), "{said:?}");
        assert!(starts.going().is_empty());
    }

    #[tokio::test]
    async fn never_is_never_started_for_a_session() {
        let server = XServer::default();
        server
            .set(
                XServerSettings {
                    program: "spelaion-no-such-x-server".into(),
                    args: Vec::new(),
                    start: XServerStart::Never,
                },
                "127.0.0.1:59".into(),
            )
            .await;
        assert_eq!(server.for_session(None).await, ForSession::NotStarted);
        assert_eq!(server.status().await.state, XServerState::Off);
        let why = server.start().await.unwrap_err();
        assert!(why.contains("not on this machine"), "{why}");
    }
}
