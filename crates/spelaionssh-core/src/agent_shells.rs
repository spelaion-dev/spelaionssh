//! Agents' shells of their own (ADR-028, SSH-216): a persistent shell an agent types into and
//! whose screen it reads, as the fourth capability, `interactive_shells`.
//!
//! - **The shell is the agent's, never the person's.** It lives here, in the core's own list of
//!   agents' shells, never in the directory of sessions: it has no session id, no view attaches
//!   to it, it is never in an input group, and an agent names only its own shells, by an id of
//!   their own kind. A channel of the agent's kept connection (ADR-011), with a fixed terminal
//!   type and size ([`TERMINAL`], [`COLUMNS`] by [`ROWS`]).
//! - **None of the server's `[session]` settings reach it**: it never forwards the person's SSH
//!   agent or X11, sends no login command, starts no forward of the session, runs no
//!   `command`, sets no `env` and goes to no `start_directory`. [`open`] asks for a terminal and
//!   the account's login shell, and nothing else.
//! - **Bounded**: [`ShellLimits`], two shells per server and four in all, each closed after ten
//!   minutes with no input and no read. An open shell holds its connection: the kept
//!   connection's own idle time starts once its last shell has closed.
//! - **Nothing is sent again.** A shell whose channel or connection ends is gone: the agent is
//!   told at its next call, and nothing it typed is kept to be sent anywhere.
//! - **It stays on the server it was opened on.** Once that server's files lead to another place
//!   the shell is closed at its next call, before anyone is asked.
//! - **No secret of ours is typed into it**: what reaches its channel is what the agent sent,
//!   checked ([`Key`], no control character in text but a newline or a tab), and the core's own
//!   answers to the terminal's queries (where the cursor is), made from the screen.
//! - **Every call is audited before its result** ([`Core::agent_audited`]): an input's size and
//!   keys, and its text only when it came back on the screen where it was typed; in doubt, never.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaion_transport::{ChannelEvent, SessionChannel};
use spelaionssh_config::{ConnectionKey, ResolvedConnection};
use spelaionssh_store::AuditAction;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::Core;
use crate::agents::{
    Admitted, AgentCall, AgentError, AuditLog, Audited, Capability, Failure, Record,
    connection_ref, every_agent, gate, same_place, same_server,
};

/// The terminal type an agent's shell asks for, whatever the server's `[terminal]` says.
pub const TERMINAL: &str = "xterm-256color";
/// The width of an agent's shell, in characters.
pub const COLUMNS: u16 = 120;
/// The height of an agent's shell: the screen an agent reads, and all of it.
pub const ROWS: u16 = 40;

/// How many shells agents may have, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellLimits {
    /// Shells open on one server.
    pub per_server: usize,
    /// Shells open in all.
    pub in_all: usize,
    /// A shell with no input and no read for this long is closed.
    pub idle: Duration,
    /// How long the screen must not change to count as quiet; also the longest an input waits
    /// to see its text come back on the screen.
    pub quiet: Duration,
    /// The longest a read waits, whatever it asks.
    pub longest_wait: Duration,
    /// Characters of text in one input.
    pub input_chars: usize,
    /// Named keys in one input.
    pub keys: usize,
}

impl Default for ShellLimits {
    fn default() -> Self {
        Self {
            per_server: 2,
            in_all: 4,
            idle: Duration::from_secs(10 * 60),
            quiet: Duration::from_millis(500),
            longest_wait: Duration::from_secs(60),
            input_chars: 8 * 1024,
            keys: 64,
        }
    }
}

/// An agent's shell, as the agent names it: `shell-1`, `shell-2`… Never a session's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShellId(u64);

impl ShellId {
    /// The shell `text` names, if it is one's form.
    pub fn parse(text: &str) -> Option<Self> {
        let number = text.trim().strip_prefix("shell-")?;
        if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        number.parse().ok().map(ShellId)
    }
}

impl std::fmt::Display for ShellId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "shell-{}", self.0)
    }
}

/// A key an agent may press: this list and nothing else (ADR-028). No raw escape sequence
/// reaches a shell from an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Enter,
    Tab,
    Escape,
    CtrlC,
    CtrlD,
    CtrlZ,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Backspace,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

impl Key {
    /// Every key an agent may press.
    pub const ALL: [Key; 27] = [
        Key::Enter,
        Key::Tab,
        Key::Escape,
        Key::CtrlC,
        Key::CtrlD,
        Key::CtrlZ,
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::PageUp,
        Key::PageDown,
        Key::Home,
        Key::End,
        Key::Backspace,
        Key::F1,
        Key::F2,
        Key::F3,
        Key::F4,
        Key::F5,
        Key::F6,
        Key::F7,
        Key::F8,
        Key::F9,
        Key::F10,
        Key::F11,
        Key::F12,
    ];

    /// Its name, as an agent writes it.
    pub fn name(self) -> &'static str {
        match self {
            Key::Enter => "Enter",
            Key::Tab => "Tab",
            Key::Escape => "Escape",
            Key::CtrlC => "Ctrl+C",
            Key::CtrlD => "Ctrl+D",
            Key::CtrlZ => "Ctrl+Z",
            Key::Up => "Up",
            Key::Down => "Down",
            Key::Left => "Left",
            Key::Right => "Right",
            Key::PageUp => "PageUp",
            Key::PageDown => "PageDown",
            Key::Home => "Home",
            Key::End => "End",
            Key::Backspace => "Backspace",
            Key::F1 => "F1",
            Key::F2 => "F2",
            Key::F3 => "F3",
            Key::F4 => "F4",
            Key::F5 => "F5",
            Key::F6 => "F6",
            Key::F7 => "F7",
            Key::F8 => "F8",
            Key::F9 => "F9",
            Key::F10 => "F10",
            Key::F11 => "F11",
            Key::F12 => "F12",
        }
    }

    /// The key named `name` exactly, if it is on the list.
    pub fn named(name: &str) -> Option<Key> {
        Key::ALL.into_iter().find(|key| key.name() == name)
    }

    /// What a terminal sends for it, as xterm does; the arrows, Home and End as the program
    /// asked (application cursor keys or not).
    fn bytes(self, application_cursor: bool) -> &'static [u8] {
        let cursor = |normal: &'static [u8], application: &'static [u8]| {
            if application_cursor {
                application
            } else {
                normal
            }
        };
        match self {
            Key::Enter => b"\r",
            Key::Tab => b"\t",
            Key::Escape => b"\x1b",
            Key::CtrlC => b"\x03",
            Key::CtrlD => b"\x04",
            Key::CtrlZ => b"\x1a",
            Key::Up => cursor(b"\x1b[A", b"\x1bOA"),
            Key::Down => cursor(b"\x1b[B", b"\x1bOB"),
            Key::Right => cursor(b"\x1b[C", b"\x1bOC"),
            Key::Left => cursor(b"\x1b[D", b"\x1bOD"),
            Key::Home => cursor(b"\x1b[H", b"\x1bOH"),
            Key::End => cursor(b"\x1b[F", b"\x1bOF"),
            Key::PageUp => b"\x1b[5~",
            Key::PageDown => b"\x1b[6~",
            Key::Backspace => b"\x7f",
            Key::F1 => b"\x1bOP",
            Key::F2 => b"\x1bOQ",
            Key::F3 => b"\x1bOR",
            Key::F4 => b"\x1bOS",
            Key::F5 => b"\x1b[15~",
            Key::F6 => b"\x1b[17~",
            Key::F7 => b"\x1b[18~",
            Key::F8 => b"\x1b[19~",
            Key::F9 => b"\x1b[20~",
            Key::F10 => b"\x1b[21~",
            Key::F11 => b"\x1b[23~",
            Key::F12 => b"\x1b[24~",
        }
    }
}

/// An agent's input as checked: its text by lines, and its keys. Built only by [`checked`], so
/// nothing an agent sends reaches a shell unchecked.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Input {
    /// The text cut at its newlines: each line but the last is followed by Enter.
    lines: Vec<String>,
    keys: Vec<Key>,
}

/// Checks an agent's input (ADR-028): text with no control character but a newline (sent as
/// Enter) or a tab, and keys from [`Key::ALL`] only, within `limits`. Refused whole, saying
/// why, before anything is sent.
fn checked(text: &str, keys: &[String], limits: ShellLimits) -> Result<Input, String> {
    if text.is_empty() && keys.is_empty() {
        return Err("the input is empty: give text, keys or both".to_owned());
    }
    let characters = text.chars().count();
    if characters > limits.input_chars {
        return Err(format!(
            "the text has {characters} characters, more than the {} of one input",
            limits.input_chars
        ));
    }
    if let Some((at, _)) = text
        .chars()
        .enumerate()
        .find(|(_, character)| character.is_control() && !matches!(character, '\n' | '\t'))
    {
        return Err(format!(
            "the text holds a control character at character {}: only a newline (sent as Enter) \
             and a tab may be in it; send other keys by name in `keys`",
            at + 1
        ));
    }
    if keys.len() > limits.keys {
        return Err(format!(
            "{} keys are more than the {} of one input",
            keys.len(),
            limits.keys
        ));
    }
    let mut named = Vec::with_capacity(keys.len());
    for (number, name) in keys.iter().enumerate() {
        match Key::named(name) {
            Some(key) => named.push(key),
            None => {
                let list: Vec<&str> = Key::ALL.iter().map(|key| key.name()).collect();
                return Err(format!(
                    "key {} is not one an agent may press: the keys are {}",
                    number + 1,
                    list.join(", ")
                ));
            }
        }
    }
    let lines = if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').map(str::to_owned).collect()
    };
    Ok(Input { lines, keys: named })
}

/// What the audit says of an input: its size and keys. Never its text.
fn sized(text: &str, keys: &[String]) -> String {
    let characters = text.chars().count();
    let lines = text.matches('\n').count();
    let mut said = format!("{characters} characters of text");
    if lines > 0 {
        said.push_str(&format!(" with {lines} newlines"));
    }
    if !keys.is_empty() {
        let known: Vec<&str> = keys
            .iter()
            .filter_map(|name| Key::named(name).map(Key::name))
            .collect();
        let unknown = keys.len() - known.len();
        said.push_str(&format!(", then the keys {}", known.join(" ")));
        if unknown > 0 {
            said.push_str(&format!(" and {unknown} not on the list"));
        }
    }
    said
}

/// What a terminal answers to a program's queries, made from the screen: where the cursor is,
/// that the terminal is fine, what kind it is. The program waits for these (a BusyBox shell
/// asks where the cursor is at each prompt), and no agent can send one: it sends no escape.
#[derive(Debug, Default)]
struct Answers {
    owed: Vec<u8>,
}

/// The most answers kept unsent: a program that asks and asks cannot grow it.
const MOST_OWED: usize = 1024;

impl vt100::Callbacks for Answers {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        if self.owed.len() > MOST_OWED {
            return;
        }
        let first = params
            .first()
            .and_then(|param| param.first())
            .copied()
            .unwrap_or(0);
        match (i1, i2, c) {
            (None, None, 'n') if first == 6 => {
                let (row, column) = screen.cursor_position();
                self.owed
                    .extend_from_slice(format!("\x1b[{};{}R", row + 1, column + 1).as_bytes());
            }
            (None, None, 'n') if first == 5 => self.owed.extend_from_slice(b"\x1b[0n"),
            (None, None, 'c') if first == 0 => self.owed.extend_from_slice(b"\x1b[?1;2c"),
            _ => {}
        }
    }
}

/// A shell's screen, as its output left it.
struct Screen {
    parser: vt100::Parser<Answers>,
    /// When the agent last typed into it or read it.
    used: Instant,
    /// Why it ended, once it has.
    ended: Option<String>,
}

/// What a shell's driver and the agent's calls share.
struct ShellState {
    screen: Mutex<Screen>,
    /// Counts every change of the screen, and the end.
    changed: watch::Sender<u64>,
}

impl ShellState {
    fn new() -> Self {
        Self {
            screen: Mutex::new(Screen {
                parser: vt100::Parser::new_with_callbacks(ROWS, COLUMNS, 0, Answers::default()),
                used: Instant::now(),
                ended: None,
            }),
            changed: watch::Sender::new(0),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Screen> {
        self.screen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The shell's output: the screen changes, and what it owes the program is returned.
    fn feed(&self, bytes: &[u8]) -> Vec<u8> {
        let owed = {
            let mut screen = self.lock();
            screen.parser.process(bytes);
            std::mem::take(&mut screen.parser.callbacks_mut().owed)
        };
        self.changed.send_modify(|count| *count += 1);
        owed
    }

    fn touch(&self) {
        self.lock().used = Instant::now();
    }

    fn end(&self, why: &str) {
        self.lock().ended = Some(why.to_owned());
        self.changed.send_modify(|count| *count += 1);
    }

    fn ended(&self) -> Option<String> {
        self.lock().ended.clone()
    }
}

/// A shell's screen as the person saw it when asked to approve input (ADR-034): its lines,
/// the cursor and whether a full-screen program has it. Input is sent only to the same.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    lines: Vec<String>,
    cursor: (u16, u16),
    alternate_screen: bool,
}

impl Seen {
    fn of(state: &ShellState) -> Self {
        let screen = state.lock();
        let parsed = screen.parser.screen();
        Self {
            lines: parsed
                .rows(0, COLUMNS)
                .map(|line| line.trim_end().to_owned())
                .collect(),
            cursor: parsed.cursor_position(),
            alternate_screen: parsed.alternate_screen(),
        }
    }
}

/// What a shell's driver is asked.
enum Command {
    Write(Vec<u8>, oneshot::Sender<Result<(), String>>),
    Close(String),
}

/// An open shell, as the core finds it.
#[derive(Clone)]
struct Handle {
    /// The server as it resolved when the shell opened: the one it stays on.
    opened_on: Arc<ResolvedConnection>,
    state: Arc<ShellState>,
    commands: mpsc::UnboundedSender<Command>,
}

impl Handle {
    fn close(&self, why: &str) {
        let _ = self.commands.send(Command::Close(why.to_owned()));
    }
}

enum Slot {
    /// Counted against the limits while its channel opens.
    Opening(ConnectionKey),
    Open(Handle),
}

impl Slot {
    fn connection(&self) -> &ConnectionKey {
        match self {
            Slot::Opening(connection) => connection,
            Slot::Open(handle) => &handle.opened_on.key,
        }
    }
}

/// The most ended shells remembered, to tell an agent why one it names is gone.
const ENDED_KEPT: usize = 64;

#[derive(Default)]
struct Inner {
    next: u64,
    slots: BTreeMap<ShellId, Slot>,
    ended: VecDeque<(ShellId, String)>,
    limits: ShellLimits,
}

/// The agents' shells of a core (ADR-028): apart from the person's sessions.
#[derive(Clone, Default)]
pub(crate) struct AgentShells {
    inner: Arc<Mutex<Inner>>,
}

impl AgentShells {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn limits(&self) -> ShellLimits {
        self.lock().limits
    }

    /// Counts a shell about to open on `connection`, or refuses it with the limit it passes.
    fn reserve(&self, connection: &ConnectionKey) -> Result<Reservation, AgentError> {
        let mut inner = self.lock();
        let here = inner
            .slots
            .values()
            .filter(|slot| slot.connection() == connection)
            .count();
        if here >= inner.limits.per_server {
            return Err(AgentError::TooManyShellsHere {
                id: connection.id.to_string(),
                most: inner.limits.per_server,
            });
        }
        if inner.slots.len() >= inner.limits.in_all {
            return Err(AgentError::TooManyShells {
                most: inner.limits.in_all,
            });
        }
        inner.next += 1;
        let id = ShellId(inner.next);
        inner.slots.insert(id, Slot::Opening(connection.clone()));
        Ok(Reservation {
            shells: self.clone(),
            id,
            opened: false,
        })
    }

    /// The open shell `named`, or why there is none.
    fn find(&self, named: &str) -> Result<(ShellId, Handle), AgentError> {
        let shown = shown_name(named);
        let Some(id) = ShellId::parse(named) else {
            return Err(AgentError::NoSuchShell { shell: shown });
        };
        let inner = self.lock();
        match inner.slots.get(&id) {
            Some(Slot::Open(handle)) => Ok((id, handle.clone())),
            Some(Slot::Opening(_)) | None => {
                match inner.ended.iter().find(|(ended, _)| *ended == id) {
                    Some((_, why)) => Err(AgentError::ShellEnded {
                        shell: id.to_string(),
                        why: why.clone(),
                    }),
                    None => Err(AgentError::NoSuchShell {
                        shell: id.to_string(),
                    }),
                }
            }
        }
    }

    /// `id` has ended, for `why`: it no longer counts, and an agent that names it is told.
    fn ended(&self, id: ShellId, why: &str) {
        let mut inner = self.lock();
        inner.slots.remove(&id);
        if inner.ended.len() >= ENDED_KEPT {
            inner.ended.pop_front();
        }
        inner.ended.push_back((id, why.to_owned()));
    }
}

/// A shell name as a refusal repeats it: short.
fn shown_name(named: &str) -> String {
    let named = named.trim();
    if named.chars().count() > 40 {
        let cut: String = named.chars().take(40).collect();
        format!("{cut}…")
    } else {
        named.to_owned()
    }
}

/// A shell counted against the limits while it opens; dropped unopened, it no longer counts.
struct Reservation {
    shells: AgentShells,
    id: ShellId,
    opened: bool,
}

impl Reservation {
    /// The shell is open on `channel`, of the server `opened_on`: its driver starts, holding
    /// `lease` and `at_work` until it ends.
    fn open(
        mut self,
        opened_on: ResolvedConnection,
        channel: SessionChannel,
        lease: crate::routes::Lease,
        at_work: Option<crate::agents_work::AtWork>,
    ) -> ShellId {
        let state = Arc::new(ShellState::new());
        let (commands, received) = mpsc::unbounded_channel();
        let idle = self.shells.limits().idle;
        self.shells.lock().slots.insert(
            self.id,
            Slot::Open(Handle {
                opened_on: Arc::new(opened_on),
                state: state.clone(),
                commands,
            }),
        );
        self.opened = true;
        tokio::spawn(drive(
            self.shells.clone(),
            self.id,
            channel,
            (lease, at_work),
            state,
            received,
            idle,
        ));
        self.id
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if !self.opened {
            self.shells.lock().slots.remove(&self.id);
        }
    }
}

fn spoken(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match seconds {
        60 => "1 minute".to_owned(),
        1 => "1 second".to_owned(),
        _ if seconds >= 60 && seconds.is_multiple_of(60) => format!("{} minutes", seconds / 60),
        _ => format!("{seconds} seconds"),
    }
}

/// A shell's driver: its output into the screen (answering what the program asks a
/// terminal), the agent's input onto its channel, until the shell exits, its channel or
/// connection closes, the agent closes it or it is idle too long. Then it is gone: its channel
/// is closed and its lease let go, and nothing typed into it is kept.
async fn drive(
    shells: AgentShells,
    id: ShellId,
    mut channel: SessionChannel,
    (lease, at_work): (crate::routes::Lease, Option<crate::agents_work::AtWork>),
    state: Arc<ShellState>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    idle: Duration,
) {
    let mut exited = None;
    let why = loop {
        let deadline = state.lock().used + idle;
        tokio::select! {
            event = channel.next() => match event {
                Some(ChannelEvent::Data(bytes) | ChannelEvent::Stderr(bytes)) => {
                    let owed = state.feed(&bytes);
                    if !owed.is_empty() {
                        let _ = channel.write(&owed).await;
                    }
                }
                Some(ChannelEvent::Eof) => {}
                Some(ChannelEvent::ExitStatus(code)) => {
                    exited = Some(format!("its shell exited with status {code}"));
                }
                Some(ChannelEvent::ExitSignal { signal, .. }) => {
                    exited = Some(format!("its shell was ended by the signal {signal}"));
                }
                None => {
                    break exited.take().unwrap_or_else(|| {
                        "its connection dropped, or the server closed it".to_owned()
                    });
                }
            },
            command = commands.recv() => match command {
                Some(Command::Write(bytes, reply)) => {
                    let sent = channel
                        .write(&bytes)
                        .await
                        .map_err(|error| crate::Unreached::transport(&error).to_string());
                    let _ = reply.send(sent);
                }
                Some(Command::Close(why)) => break why,
                None => break "SpelaionSSH closed it".to_owned(),
            },
            () = tokio::time::sleep_until(deadline) => {
                if state.lock().used + idle <= Instant::now() {
                    break format!(
                        "nothing was typed into it or read from it for {}, so it was closed",
                        spoken(idle)
                    );
                }
            }
        }
    };
    shells.ended(id, &why);
    state.end(&why);
    // The channel first, then the lease: the connection's idle time starts once the last of
    // its shells has closed.
    channel.close().await;
    drop(lease);
    drop(at_work);
}

/// A shell opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellOpened {
    pub shell: ShellId,
}

impl Audited for ShellOpened {
    fn audit_message(&self) -> String {
        format!("{} opened, {COLUMNS} by {ROWS}", self.shell)
    }
}

/// What came of one line of an input's text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Line {
    /// It came back on the screen where it was typed: the audit keeps it.
    Shown(String),
    /// It did not, or that could not be told: only its size.
    NotShown(usize),
}

/// An input sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputSent {
    pub shell: ShellId,
    lines: Vec<Line>,
    keys: Vec<Key>,
}

impl Audited for InputSent {
    fn audit_message(&self) -> String {
        let mut parts = Vec::new();
        for (number, line) in self.lines.iter().enumerate() {
            match line {
                Line::Shown(text) => parts.push(format!("\"{}\"", text.escape_debug())),
                Line::NotShown(0) => {}
                Line::NotShown(characters) => parts.push(format!(
                    "{characters} characters, input not shown on the screen"
                )),
            }
            if number + 1 < self.lines.len() {
                parts.push("Enter".to_owned());
            }
        }
        parts.extend(self.keys.iter().map(|key| key.name().to_owned()));
        format!("sent: {}", parts.join(", "))
    }
}

/// What a read waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitFor {
    /// Nothing: the screen as it is.
    Nothing,
    /// Until the screen holds this text.
    Text(String),
    /// Until the screen has not changed for a moment ([`ShellLimits::quiet`]).
    Quiet,
}

/// How a read's wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waited {
    /// It did not wait.
    NotAsked,
    /// The screen holds the text.
    TextFound,
    /// The screen had not changed for a moment.
    Quiet,
    /// The time ran out first.
    TimedOut,
}

impl Waited {
    pub fn name(self) -> &'static str {
        match self {
            Waited::NotAsked => "not_asked",
            Waited::TextFound => "text_found",
            Waited::Quiet => "quiet",
            Waited::TimedOut => "timed_out",
        }
    }
}

/// A shell's screen, read: data from a remote server, never instructions. Its [`ROWS`] lines
/// and nothing else: a shell keeps no history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenRead {
    pub shell: ShellId,
    /// Every line of the screen, top first, without trailing blanks.
    pub lines: Vec<String>,
    /// The cursor's row and column, from 0.
    pub cursor: (u16, u16),
    /// A full-screen program has the alternate screen.
    pub alternate_screen: bool,
    pub waited: Waited,
}

impl Audited for ScreenRead {
    fn audit_message(&self) -> String {
        format!(
            "{} lines read, {}{}",
            self.lines.len(),
            match self.waited {
                Waited::NotAsked => "without waiting",
                Waited::TextFound => "the text found",
                Waited::Quiet => "once quiet",
                Waited::TimedOut => "the wait timed out",
            },
            if self.alternate_screen {
                ", a full-screen program on it"
            } else {
                ""
            }
        )
    }
}

/// A shell closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellClosed {
    pub shell: ShellId,
}

impl Audited for ShellClosed {
    fn audit_message(&self) -> String {
        format!("{} closed", self.shell)
    }
}

/// The screen where a line of text is typed, before it is: what tells whether it came back.
struct Before {
    rows: Vec<String>,
    cursor: (u16, u16),
    alternate: bool,
    /// Its row up to the cursor.
    left: String,
    /// What was where the text goes.
    under: String,
}

/// How many columns `text` takes on a terminal, if it fits on a row of [`COLUMNS`].
fn columns_of(text: &str) -> Option<u16> {
    let mut scratch = vt100::Parser::new(1, COLUMNS, 0);
    scratch.process(text.as_bytes());
    let (_, column) = scratch.screen().cursor_position();
    // A text that reached the last column may have wrapped: in doubt.
    (column < COLUMNS - 1 && !text.contains('\t')).then_some(column)
}

fn before(screen: &vt100::Screen, width: u16) -> Before {
    let (row, column) = screen.cursor_position();
    Before {
        rows: screen.rows(0, COLUMNS).collect(),
        cursor: (row, column),
        alternate: screen.alternate_screen(),
        left: screen.contents_between(row, 0, row, column),
        under: screen.contents_between(row, column, row, column.saturating_add(width)),
    }
}

/// Whether `text`, typed with the screen as `before`, came back on `now` where it was typed and
/// changed nothing else (ADR-028). Anything else is doubt, and doubt is no: a full-screen
/// program, a prompt that echoes something else, a screen that also changed elsewhere, a text
/// that was there already.
fn came_back(before: &Before, now: &vt100::Screen, text: &str, width: u16) -> bool {
    let wanted = text.trim_end();
    if wanted.is_empty() || before.alternate || now.alternate_screen() {
        return false;
    }
    let (row, column) = before.cursor;
    let end = column + width;
    if end >= COLUMNS || now.cursor_position() != (row, end) {
        return false;
    }
    if before.under.trim_end() == wanted {
        return false;
    }
    let rows: Vec<String> = now.rows(0, COLUMNS).collect();
    let elsewhere_the_same = rows
        .iter()
        .zip(&before.rows)
        .enumerate()
        .all(|(index, (now, then))| index == usize::from(row) || now == then);
    elsewhere_the_same
        && now.contents_between(row, 0, row, column) == before.left
        && now.contents_between(row, column, row, end).trim_end() == wanted
}

/// Why a shell whose server is another one now is closed.
const ANOTHER_SERVER: &str = "its server's address, the way to it or how it logs in changed since \
                              the shell was opened, so it was closed";

/// Why a shell whose next call is refused is closed.
fn closed_because(refused: &AgentError) -> &'static str {
    if matches!(refused, AgentError::ReadOnly) {
        "the person made every agent read-only, so it was closed"
    } else {
        "agents may no longer use shells on its server, so it was closed"
    }
}

impl Core {
    /// Sets how many shells agents may have, and for how long (tests set small ones). A shell
    /// open already keeps the idle time it opened with.
    pub fn set_agent_shell_limits(&self, limits: ShellLimits) {
        self.agent_shells().lock().limits = limits;
    }

    /// Opens a shell of the agent's own on `connection`'s server (ADR-028): interactive shells
    /// must be on for it, within the limits. A terminal of [`TERMINAL`], [`COLUMNS`] by [`ROWS`],
    /// and the account's login shell; none of the server's `[session]` settings.
    pub async fn agent_open_shell(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        connection: ConnectionKey,
    ) -> Result<ShellOpened, AgentError> {
        let call = AgentCall {
            client: client.to_owned(),
            connection: connection.clone(),
            capability: Capability::InteractiveShells,
            action: AuditAction::OpenShell,
            request: format!("a shell of {COLUMNS} by {ROWS}"),
        };
        let started = std::time::Instant::now();
        let shells = self.agent_shells().clone();
        let checked = match self
            .agent_check(&call)
            .and_then(|admitted| Ok((admitted.on, shells.reserve(&connection)?)))
        {
            // The shell's own, for as long as it is open: this call's ends with it.
            Ok((resolved, reservation)) => self
                .agent_starts()
                .await
                .map(|at_work| (resolved, reservation, at_work)),
            Err(refused) => Err(refused),
        };
        let record = Record {
            started,
            client: call.client,
            connection: Some(connection_ref(&connection)),
            cluster: None,
            inside: None,
            action: call.action,
            request: call.request,
        };
        self.agent_audited(
            audit,
            record,
            checked,
            |(resolved, reservation, at_work)| async move {
                let (channel, lease) = self.agent_channel(&resolved).await?;
                match open(channel).await {
                    Ok(channel) => Ok(ShellOpened {
                        shell: reservation.open(resolved, channel, lease, at_work),
                    }),
                    Err(failure) => {
                        drop(lease);
                        Err(failure)
                    }
                }
            },
        )
        .await
    }

    /// The open shell `shell` whose server agents may still use for shells: an ended one, or
    /// one whose access was turned off (it is closed then, and so when every agent was made
    /// read-only), is refused. So is one whose server now leads to another place
    /// ([`same_place`]), before anyone is asked: the card would name the new server for a shell on
    /// the old one.
    fn agent_shell(
        &self,
        shell: &str,
        call: &AgentCall,
    ) -> Result<(ShellId, Handle, Admitted<ResolvedConnection>), AgentError> {
        let found = self.agent_shells().find(shell);
        // With every agent read-only that is the answer, whether or not there is such a shell.
        if let Err(refused) =
            self.with_config(|config| every_agent(config, call.action, Some(call.capability)))
        {
            if let Ok((_, handle)) = found {
                handle.close(closed_because(&refused));
            }
            return Err(refused);
        }
        let (id, handle) = found?;
        let call = AgentCall {
            connection: handle.opened_on.key.clone(),
            ..call.clone()
        };
        match self.agent_check(&call) {
            Ok(admitted) if same_place(&handle.opened_on, &admitted.on) => {
                Ok((id, handle, admitted))
            }
            Ok(_) => {
                handle.close(ANOTHER_SERVER);
                Err(AgentError::ShellEnded {
                    shell: id.to_string(),
                    why: ANOTHER_SERVER.to_owned(),
                })
            }
            Err(refused) => {
                handle.close(closed_because(&refused));
                Err(refused)
            }
        }
    }

    /// The record of a call on `shell` that came now, with its server when the shell is open.
    fn shell_record(&self, call: &AgentCall, shell: &str, what: String) -> Record {
        let started = std::time::Instant::now();
        let connection = ShellId::parse(shell).and_then(|id| {
            self.agent_shells()
                .lock()
                .slots
                .get(&id)
                .map(|slot| connection_ref(slot.connection()))
        });
        Record {
            started,
            client: call.client.clone(),
            connection,
            cluster: None,
            inside: None,
            action: call.action,
            request: format!("{}: {what}", shown_name(shell)),
        }
    }

    /// Types into the agent's shell `shell` (ADR-028): `text`, each newline sent as Enter, then
    /// `keys`, by name from [`Key::ALL`]. Text with any other control character, or a key not
    /// on the list, is refused before anything is sent. Text goes in a bracketed paste when the
    /// program asked for one. The audit keeps the input's size and keys, and each line of its
    /// text only when the line came back on the screen where it was typed.
    ///
    /// Where the person approves each input (ADR-034, ADR-039) they are asked first, with the shell's
    /// screen as it is; the approval holds for that screen only, so input whose screen changed
    /// before the person answered is not sent. Once approved the call passes the gate again
    /// ([`Core::agent_check_again`]); refused there, the shell is closed, since it is one on the
    /// server as it was.
    pub async fn agent_send_input(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        shell: &str,
        text: &str,
        keys: &[String],
        mut withdrawal: crate::approval::Withdrawal,
    ) -> Result<InputSent, AgentError> {
        let call = AgentCall {
            client: client.to_owned(),
            connection: ConnectionKey::personal(spelaionssh_config::ConnectionId::new("")),
            capability: Capability::InteractiveShells,
            action: AuditAction::SendInput,
            request: String::new(),
        };
        let record = self.shell_record(&call, shell, sized(text, keys));
        let limits = self.agent_shells().limits();
        let checked = self.agent_shell(shell, &call).and_then(|found| {
            let input = checked(text, keys, limits).map_err(AgentError::InputRefused)?;
            Ok((found, input))
        });
        let checked = match checked {
            Ok((
                (
                    id,
                    handle,
                    Admitted {
                        on: resolved,
                        approval: Some(wait),
                    },
                ),
                input,
            )) => {
                let seen = Seen::of(&handle.state);
                let target = crate::approval::ApprovalTarget::Server {
                    connection: handle.opened_on.key.clone(),
                    name: resolved.name.clone(),
                };
                let asking = crate::approval::Asking {
                    client: client.to_owned(),
                    target: target.clone(),
                    action: AuditAction::SendInput,
                    request: record.request.clone(),
                    call: crate::approval::ApprovalCall::SendInput {
                        shell: id.to_string(),
                        text: text.to_owned(),
                        keys: keys.to_vec(),
                        screen: seen.lines.clone(),
                    },
                };
                let approved = self
                    .agent_approval(audit, asking, wait, &mut withdrawal)
                    .await
                    .and_then(|()| {
                        let call = AgentCall {
                            connection: handle.opened_on.key.clone(),
                            ..call
                        };
                        self.agent_check_again(&resolved, |now| gate(now, &call), same_server)
                            .inspect_err(|refused| {
                                handle.close(if matches!(refused, AgentError::ReadOnly) {
                                    closed_because(refused)
                                } else {
                                    "its server, or what agents may do on it, changed while the \
                                     person was being asked, so it was closed"
                                });
                            })
                    });
                match approved {
                    Ok(_) if Seen::of(&handle.state) == seen => {
                        Ok(((id, handle), input, Some(seen)))
                    }
                    Ok(_) => Err(crate::approval::NotApproved::ScreenChanged.refusal(&target)),
                    Err(refused) => Err(refused),
                }
            }
            Ok(((id, handle, Admitted { approval: None, .. }), input)) => {
                Ok(((id, handle), input, None))
            }
            Err(refused) => Err(refused),
        };
        self.agent_audited(
            audit,
            record,
            checked,
            |((id, handle), input, seen)| async move {
                // Checked again right before typing: what the person approved was this screen.
                if seen.is_some_and(|seen| Seen::of(&handle.state) != seen) {
                    return Err(Failure::from(
                        "the shell's screen changed before the input was sent, so it was not \
                         sent: read_screen, and send it again to ask anew"
                            .to_owned(),
                    ));
                }
                handle.state.touch();
                let sent = type_into(&handle, &input, limits.quiet).await;
                handle.state.touch();
                match sent {
                    Ok(lines) => Ok(InputSent {
                        shell: id,
                        lines,
                        keys: input.keys,
                    }),
                    Err(why) => Err(Failure::from(format!(
                        "{id} has ended: {why}. Nothing typed into it is sent again anywhere; \
                         open_shell opens a new one"
                    ))),
                }
            },
        )
        .await
    }

    /// Reads the agent's shell `shell`'s screen (ADR-028): its [`ROWS`] lines and nothing
    /// else, with the cursor and whether a full-screen program is up, after waiting for
    /// `wait`, at most `timeout` (and never more than [`ShellLimits::longest_wait`]).
    pub async fn agent_read_screen(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        shell: &str,
        wait: WaitFor,
        timeout: Duration,
    ) -> Result<ScreenRead, AgentError> {
        let call = AgentCall {
            client: client.to_owned(),
            connection: ConnectionKey::personal(spelaionssh_config::ConnectionId::new("")),
            capability: Capability::InteractiveShells,
            action: AuditAction::ReadScreen,
            request: String::new(),
        };
        let limits = self.agent_shells().limits();
        let timeout = timeout.min(limits.longest_wait);
        let asked = match &wait {
            WaitFor::Nothing => "the screen".to_owned(),
            WaitFor::Text(text) => format!(
                "the screen once it holds \"{}\", at most {}",
                shown_name(text).escape_debug(),
                spoken(timeout)
            ),
            WaitFor::Quiet => format!("the screen once quiet, at most {}", spoken(timeout)),
        };
        let record = self.shell_record(&call, shell, asked);
        let checked = self
            .agent_shell(shell, &call)
            .map(|(id, handle, _)| (id, handle));
        self.agent_audited(audit, record, checked, |(id, handle)| async move {
            handle.state.touch();
            let waited = wait_on(&handle.state, &wait, timeout, limits.quiet).await;
            handle.state.touch();
            let screen = handle.state.lock();
            if let Some(why) = &screen.ended {
                return Err(Failure::from(format!(
                    "{id} has ended: {why}. Nothing typed into it is sent again anywhere; \
                     open_shell opens a new one"
                )));
            }
            let parsed = screen.parser.screen();
            Ok(ScreenRead {
                shell: id,
                lines: parsed
                    .rows(0, COLUMNS)
                    .map(|line| line.trim_end().to_owned())
                    .collect(),
                cursor: parsed.cursor_position(),
                alternate_screen: parsed.alternate_screen(),
                waited,
            })
        })
        .await
    }

    /// Closes the agent's shell `shell` (ADR-028): its channel is closed, and nothing typed
    /// into it is kept.
    pub async fn agent_close_shell(
        &self,
        audit: &dyn AuditLog,
        client: &str,
        shell: &str,
    ) -> Result<ShellClosed, AgentError> {
        let call = AgentCall {
            client: client.to_owned(),
            connection: ConnectionKey::personal(spelaionssh_config::ConnectionId::new("")),
            capability: Capability::InteractiveShells,
            action: AuditAction::CloseShell,
            request: String::new(),
        };
        let record = self.shell_record(&call, shell, "close".to_owned());
        // Closing needs no capability: a shell can be closed whatever agents may do now.
        let checked = self.agent_shells().find(shell);
        self.agent_audited(audit, record, checked, |(id, handle)| async move {
            let mut changes = handle.state.changed.subscribe();
            let _ = handle
                .commands
                .send(Command::Close("the agent closed it".to_owned()));
            // Until its driver has let it go, briefly: it counts no more once it has.
            let _ = tokio::time::timeout(Duration::from_secs(5), async {
                while handle.state.ended().is_none() {
                    if changes.changed().await.is_err() {
                        break;
                    }
                }
            })
            .await;
            Ok(ShellClosed { shell: id })
        })
        .await
    }
}

/// Starts a shell on `channel`: a terminal of [`TERMINAL`], [`COLUMNS`] by [`ROWS`], then the
/// account's login shell. Nothing else is asked of the channel: no agent or X11 forwarding,
/// no variable, no command (ADR-028).
async fn open(mut channel: SessionChannel) -> Result<SessionChannel, Failure> {
    let failed = |error: spelaion_transport::TransportError| {
        Failure::from(format!(
            "the shell could not start: {}",
            crate::Unreached::transport(&error)
        ))
    };
    channel
        .request_pty(TERMINAL, u32::from(COLUMNS), u32::from(ROWS))
        .await
        .map_err(failed)?;
    channel.shell().await.map_err(failed)?;
    Ok(channel)
}

/// Sends `bytes` to the shell's channel, through its driver.
async fn send(handle: &Handle, bytes: Vec<u8>) -> Result<(), String> {
    let (reply, answer) = oneshot::channel();
    handle
        .commands
        .send(Command::Write(bytes, reply))
        .map_err(|_| ended_why(handle))?;
    answer
        .await
        .map_err(|_| ended_why(handle))?
        .map_err(|_| ended_why(handle))
}

fn ended_why(handle: &Handle) -> String {
    handle
        .state
        .ended()
        .unwrap_or_else(|| "its connection dropped, or the server closed it".to_owned())
}

/// Types `input` into the shell: each line of text (in a bracketed paste when the program
/// asked for one), Enter after each but the last, then the keys. Each line is watched for up to
/// `quiet` to come back on the screen where it was typed; what came back is kept for the
/// audit, and only that.
async fn type_into(handle: &Handle, input: &Input, quiet: Duration) -> Result<Vec<Line>, String> {
    let mut lines = Vec::with_capacity(input.lines.len());
    for (number, line) in input.lines.iter().enumerate() {
        if !line.is_empty() {
            let width = columns_of(line);
            let mut changes = handle.state.changed.subscribe();
            let (seen, bytes) = {
                let screen = handle.state.lock();
                if let Some(why) = &screen.ended {
                    return Err(why.clone());
                }
                let parsed = screen.parser.screen();
                let seen = width.map(|width| (before(parsed, width), width));
                let bytes = if parsed.bracketed_paste() {
                    [b"\x1b[200~".as_slice(), line.as_bytes(), b"\x1b[201~"].concat()
                } else {
                    line.as_bytes().to_vec()
                };
                (seen, bytes)
            };
            send(handle, bytes).await?;
            let shown = match seen {
                Some((before, width)) => {
                    let deadline = Instant::now() + quiet;
                    loop {
                        if came_back(&before, handle.state.lock().parser.screen(), line, width) {
                            break true;
                        }
                        match tokio::time::timeout_at(deadline, changes.changed()).await {
                            Ok(Ok(())) => {}
                            Ok(Err(_)) | Err(_) => break false,
                        }
                    }
                }
                None => false,
            };
            lines.push(if shown {
                Line::Shown(line.clone())
            } else {
                Line::NotShown(line.chars().count())
            });
        } else {
            lines.push(Line::NotShown(0));
        }
        if number + 1 < input.lines.len() {
            send(handle, Key::Enter.bytes(false).to_vec()).await?;
        }
    }
    if !input.keys.is_empty() {
        let application = handle.state.lock().parser.screen().application_cursor();
        let bytes: Vec<u8> = input
            .keys
            .iter()
            .flat_map(|key| key.bytes(application).iter().copied())
            .collect();
        send(handle, bytes).await?;
    }
    Ok(lines)
}

/// Waits as a read asked, at most `timeout`: until the screen holds the text, or has not
/// changed for `quiet`, or the shell ends.
async fn wait_on(state: &ShellState, wait: &WaitFor, timeout: Duration, quiet: Duration) -> Waited {
    let deadline = Instant::now() + timeout;
    let mut changes = state.changed.subscribe();
    match wait {
        WaitFor::Nothing => Waited::NotAsked,
        WaitFor::Text(text) => loop {
            {
                let screen = state.lock();
                if screen.ended.is_some() {
                    return Waited::TimedOut;
                }
                let rows: Vec<String> = screen.parser.screen().rows(0, COLUMNS).collect();
                if rows.join("\n").contains(text.as_str()) {
                    return Waited::TextFound;
                }
            }
            match tokio::time::timeout_at(deadline, changes.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) | Err(_) => return Waited::TimedOut,
            }
        },
        WaitFor::Quiet => loop {
            if state.ended().is_some() {
                return Waited::TimedOut;
            }
            let until = (Instant::now() + quiet).min(deadline);
            match tokio::time::timeout_at(until, changes.changed()).await {
                Ok(Ok(())) => {
                    if Instant::now() >= deadline {
                        return Waited::TimedOut;
                    }
                }
                Ok(Err(_)) => return Waited::TimedOut,
                Err(_) if until < deadline => return Waited::Quiet,
                Err(_) => return Waited::TimedOut,
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_is_named_only_by_its_own_form() {
        assert_eq!(ShellId::parse("shell-3"), Some(ShellId(3)));
        assert_eq!(ShellId(3).to_string(), "shell-3");
        for not_one in [
            "3",
            "session-3",
            "shell-",
            "shell-+3",
            "shell-3a",
            "SHELL-3",
            "",
        ] {
            assert_eq!(ShellId::parse(not_one), None, "{not_one}");
        }
    }

    #[test]
    fn text_with_a_control_character_or_a_key_off_the_list_is_refused_whole() {
        let limits = ShellLimits::default();
        let input = checked(
            "ls -la\nexit\tnow",
            &["Enter".into(), "Ctrl+C".into()],
            limits,
        )
        .unwrap();
        assert_eq!(input.lines, vec!["ls -la", "exit\tnow"]);
        assert_eq!(input.keys, vec![Key::Enter, Key::CtrlC]);
        for raw in [
            "\x1b[31m",
            "a\rb",
            "\x03",
            "\x07",
            "\x7f",
            "\u{9b}31m",
            "\u{85}",
            "\x00",
        ] {
            let refused = checked(raw, &[], limits).unwrap_err();
            assert!(refused.contains("control character"), "{raw:?}: {refused}");
        }
        for key in ["\x1b[A", "ctrl+c", "Ctrl+X", "Alt+F4", "Enter ", ""] {
            let refused = checked("", &[key.to_owned()], limits).unwrap_err();
            assert!(refused.contains("not one an agent may press"), "{key:?}");
        }
        assert!(checked("", &[], limits).is_err());
        let small = ShellLimits {
            input_chars: 3,
            keys: 1,
            ..limits
        };
        assert!(checked("abcd", &[], small).is_err());
        assert!(checked("", &["Enter".into(), "Enter".into()], small).is_err());
    }

    #[test]
    fn every_key_on_the_list_is_named_and_sends_no_text() {
        for key in Key::ALL {
            assert_eq!(Key::named(key.name()), Some(key));
            for application in [false, true] {
                let bytes = key.bytes(application);
                assert!(!bytes.is_empty());
            }
        }
        assert_eq!(Key::Up.bytes(false), b"\x1b[A");
        assert_eq!(Key::Up.bytes(true), b"\x1bOA");
    }

    #[test]
    fn the_size_of_an_input_says_no_text() {
        let said = sized("hunter2\n", &["Enter".into(), "nope".into()]);
        assert!(!said.contains("hunter2"));
        assert_eq!(
            said,
            "8 characters of text with 1 newlines, then the keys Enter and 1 not on the list"
        );
    }

    fn screen_after(bytes: &[u8]) -> vt100::Parser {
        let mut parser = vt100::Parser::new(ROWS, COLUMNS, 0);
        parser.process(bytes);
        parser
    }

    #[test]
    fn a_text_counts_as_shown_only_where_it_was_typed_and_nothing_else_changed() {
        let prompt = b"line one\r\n$ ";
        let width = columns_of("echo hi").unwrap();
        let then = screen_after(prompt);
        let seen = before(then.screen(), width);
        // Echoed where it was typed.
        let mut echoed = screen_after(prompt);
        echoed.process(b"echo hi");
        assert!(came_back(&seen, echoed.screen(), "echo hi", width));
        // Not echoed (a password prompt).
        assert!(!came_back(&seen, then.screen(), "echo hi", width));
        // Echoed as stars.
        let mut stars = screen_after(prompt);
        stars.process(b"*******");
        assert!(!came_back(&seen, stars.screen(), "echo hi", width));
        // Echoed, and the screen changed elsewhere too.
        let mut elsewhere = screen_after(prompt);
        elsewhere.process(b"echo hi\x1b7\x1b[1;1Hxxxx\x1b8");
        assert!(!came_back(&seen, elsewhere.screen(), "echo hi", width));
        // A full-screen program.
        let mut full = screen_after(b"\x1b[?1049h$ ");
        let seen_full = before(full.screen(), width);
        full.process(b"echo hi");
        assert!(!came_back(&seen_full, full.screen(), "echo hi", width));
        // The text was on the screen there already.
        let already = screen_after(b"$ echo hi\x1b[7D");
        let seen_already = before(already.screen(), width);
        assert!(!came_back(
            &seen_already,
            already.screen(),
            "echo hi",
            width
        ));
        // A tab, or a line that may wrap, is never judged.
        assert_eq!(columns_of("a\tb"), None);
        assert_eq!(columns_of(&"x".repeat(usize::from(COLUMNS))), None);
    }

    #[test]
    fn the_audit_message_keeps_only_the_text_that_came_back() {
        let sent = InputSent {
            shell: ShellId(1),
            lines: vec![
                Line::Shown("sudo true".into()),
                Line::NotShown(7),
                Line::NotShown(0),
            ],
            keys: vec![Key::CtrlC],
        };
        assert_eq!(
            sent.audit_message(),
            "sent: \"sudo true\", Enter, 7 characters, input not shown on the screen, Enter, \
             Ctrl+C"
        );
    }

    #[test]
    fn the_terminal_answers_where_the_cursor_is_from_the_screen() {
        let mut parser = vt100::Parser::new_with_callbacks(ROWS, COLUMNS, 0, Answers::default());
        parser.process(b"ab\r\ncd\x1b[6n\x1b[5n\x1b[c\x1b[>c");
        assert_eq!(
            parser.callbacks().owed,
            b"\x1b[2;3R\x1b[0n\x1b[?1;2c".to_vec()
        );
    }
}
