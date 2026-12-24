//! The person's preferences: `ssh/settings.toml` of the personal folder (SSH-48, ADR-017).
//! SpelaionSSH's own file, never shared with SpelaionDB, written only by the app. It holds no
//! secret and never turns agent access on (`agents.toml` does). The programs it names (the X
//! server, `kubectl`, the editor) are the person's own: no team folder has a file like it.
//!
//! Every field may be left out, and then has its default; a file that does not exist is every
//! default. A file that does not load is a problem to show, and the defaults apply until it is
//! fixed: it is never rewritten, so nothing in it is lost.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use spelaion_files::edit::merge_tables;
use toml_edit::DocumentMut;

use crate::atomic;
use crate::highlight::{HighlightRule, highlight_problem, ready_highlight_rules};
use crate::log::SessionLogSettings;
use crate::problem::{FileProblem, ProblemKind};

/// The `schema_version` of the settings file this version reads and writes.
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

/// The address of the settings file's JSON Schema, in its `#:schema` comment.
pub const SETTINGS_SCHEMA_URL: &str = "https://spelaion.dev/schema/ssh/settings.schema.json";

/// The settings file, under the personal folder.
pub const SETTINGS_FILE: &str = "ssh/settings.toml";

/// The interface sizes, in percent, as SpelaionDB has them.
pub const INTERFACE_SIZES: [u16; 5] = [90, 100, 110, 125, 150];

/// The terminal's font sizes, in pixels.
pub const FONT_SIZES: std::ops::RangeInclusive<u16> = 6..=72;

/// The most lines of scrollback a terminal keeps.
pub const MAX_SCROLLBACK: u32 = 1_000_000;

/// The longest keepalive interval, in seconds.
pub const MAX_KEEPALIVE_INTERVAL: u32 = 3_600;

/// The longest time a key unlocked until the app closes may go unused before it is locked, in
/// minutes: a day.
pub const MAX_LOCK_UNUSED_KEYS_AFTER: u32 = 1_440;

/// What opening several servers at once may be set to ask above (SSH-138): from 1 to 500.
pub const OPEN_ASK_ABOVE: std::ops::RangeInclusive<u32> = 1..=500;

/// The longest window title pattern, in characters.
pub const MAX_WINDOW_TITLE: usize = 200;

/// The placeholders of the window title's pattern: built only from the server's own
/// configuration, never from what a server sends (SSH-23).
pub const WINDOW_TITLE_PLACEHOLDERS: [&str; 3] = ["{name}", "{user}", "{host}"];

/// Where the settings file of the personal folder `personal` is.
pub fn settings_path(personal: &Path) -> PathBuf {
    personal.join(SETTINGS_FILE)
}

/// `ssh/settings.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "SpelaionSSH settings")]
pub struct Settings {
    /// The version of this file's format. A file of a newer version is refused, never
    /// rewritten.
    #[schemars(range(min = 1, max = 1))]
    pub schema_version: u32,
    #[serde(default)]
    pub appearance: Appearance,
    /// The terminal's defaults; a folder or a server may override some of them (TERM-4).
    #[serde(default)]
    pub terminal: TerminalSettings,
    #[serde(default)]
    pub scrolling: Scrolling,
    /// What the mouse buttons do in a terminal (SSH-24).
    #[serde(default)]
    pub mouse: Mouse,
    /// What tabs do, and the window's title (SSH-23).
    #[serde(default)]
    pub tabs: TabSettings,
    #[serde(default)]
    pub closing: Closing,
    /// Opening several servers at once (SSH-138, WORK-10).
    #[serde(default)]
    pub opening: Opening,
    /// For servers whose file and folders set none.
    #[serde(default)]
    pub connection: ConnectionDefaults,
    /// The connection tree (SSH-35).
    #[serde(default)]
    pub tree: TreeSettings,
    /// What the person is told about sessions they are not looking at (SSH-307, TERM-15).
    #[serde(default)]
    pub notices: NoticeSettings,
    /// The app's signed updates (SSH-76).
    #[serde(default)]
    pub updates: UpdateSettings,
    /// Writing sessions' output to files (TERM-8, SSH-50).
    #[serde(default)]
    pub session_log: SessionLogSettings,
    /// The person's own X server, which the app may start and stop (SSH-133, ADR-018).
    #[serde(default)]
    pub x_server: XServerSettings,
    /// The person's `kubectl` and kubeconfig (SSH-99, ADR-015): only these settings name them.
    #[serde(default)]
    pub kubernetes: KubernetesSettings,
    /// The file explorer's: the editor a server's file is edited in (SSH-170, FILE-5).
    #[serde(default)]
    pub files: FileSettings,
    /// The shell a local shell tab opens (WORK-8, SSH-108): only these settings, and the
    /// person's own local shells in the tree, name a program to run.
    #[serde(default)]
    pub local_shell: LocalShellSettings,
    /// `[shortcuts]`: the person's own keys for the app's commands (SSH-47, WORK-7), by the
    /// command's id: `command_palette = "Ctrl+Shift+P"`. `""` takes a command's key away; a
    /// command not named keeps its own. Ctrl stands for Cmd on macOS.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcuts: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            appearance: Appearance::default(),
            terminal: TerminalSettings::default(),
            scrolling: Scrolling::default(),
            mouse: Mouse::default(),
            tabs: TabSettings::default(),
            closing: Closing::default(),
            opening: Opening::default(),
            connection: ConnectionDefaults::default(),
            tree: TreeSettings::default(),
            notices: NoticeSettings::default(),
            updates: UpdateSettings::default(),
            session_log: SessionLogSettings::default(),
            x_server: XServerSettings::default(),
            kubernetes: KubernetesSettings::default(),
            files: FileSettings::default(),
            local_shell: LocalShellSettings::default(),
            shortcuts: BTreeMap::new(),
        }
    }
}

/// `[x_server]`: the person's own X server (SSH-133), one more of their tools (ADR-018). Only
/// these settings name it, never a team folder. It runs from its list of arguments, never a
/// shell line, and the app downloads and installs nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct XServerSettings {
    /// A path, or a name found on the `PATH` (on Windows, with an extension of `PATHEXT`), such
    /// as `C:/Program Files/VcXsrv/vcxsrv.exe`; empty for none: the app starts nothing.
    pub program: String,
    /// Each one argument, as in `[":0", "-multiwindow", "-clipboard"]`.
    pub args: Vec<String>,
    /// When the app starts it: never, with the app, or when the first session with X11
    /// forwarding opens.
    pub start: XServerStart,
}

/// `x_server.start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum XServerStart {
    /// Only the settings page's Start starts it.
    Never,
    /// When the app starts.
    WithApp,
    /// When the first session with X11 forwarding opens and no X server answers.
    #[default]
    FirstSession,
}

/// `[kubernetes]`: the person's `kubectl` and the kubeconfig it reads (SSH-99, ADR-015). Only
/// the personal layer names them, never a team folder.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct KubernetesSettings {
    /// A path, or a name found on the `PATH` (on Windows, with an extension of `PATHEXT`);
    /// empty for `kubectl`.
    pub kubectl: String,
    /// The kubeconfig `kubectl` reads, passed as `--kubeconfig` and `KUBECONFIG`; empty for
    /// none, so `kubectl` reads its own default. `~/` is the home folder.
    pub kubeconfig: String,
}

impl KubernetesSettings {
    /// The program to run: the settings', else `kubectl`.
    pub fn program(&self) -> &str {
        match self.kubectl.trim() {
            "" => "kubectl",
            program => program,
        }
    }

    /// The kubeconfig named, with `~/` made the home folder; `None` when none is.
    pub fn kubeconfig_path(&self) -> Option<std::path::PathBuf> {
        let text = self.kubeconfig.trim();
        if text.is_empty() {
            return None;
        }
        match text.strip_prefix("~/") {
            Some(rest) => crate::folder::home_dir().map(|home| home.join(rest)),
            None => Some(std::path::PathBuf::from(text)),
        }
    }
}

/// `[files]`: what the file explorer does on this computer (SSH-170, FILE-5). Only the person's
/// settings name the editor, never a team folder: a server's own `[files]` (FILE-9) has no such
/// field and refuses it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct FileSettings {
    /// The program a server's file is edited in: a path, or a name found on the `PATH` (on
    /// Windows, with an extension of `PATHEXT`), run with the local copy's path as its one
    /// argument, never through a shell. Empty: a local text editor.
    pub editor: String,
}

impl FileSettings {
    /// The program the settings name; `None`: a local text editor.
    pub fn editor_program(&self) -> Option<&str> {
        match self.editor.trim() {
            "" => None,
            program => Some(program),
        }
    }
}

/// `[local_shell]`: the shell of this computer a local shell tab opens (WORK-8, SSH-108),
/// one more of the person's own programs: a team folder never names one. It runs from its
/// list of arguments, never a shell line.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct LocalShellSettings {
    /// A path, or a name found on the `PATH` (on Windows, with an extension of `PATHEXT`), such
    /// as `pwsh`, `cmd` or `/bin/zsh`; empty for this computer's own: PowerShell on Windows,
    /// the account's shell (`SHELL`) elsewhere.
    pub program: String,
    /// Each one argument, as in `["-NoLogo"]`. Only with `program`.
    pub args: Vec<String>,
}

/// `[appearance]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Appearance {
    /// `system` follows the system's.
    pub theme: Theme,
    /// In percent: 90, 100, 110, 125 or 150.
    pub interface_size: u16,
    /// Which side of the window the side panel is on.
    pub sidebar: SidebarSide,
    /// The interface's language; `system` takes the first of the system's that the app has.
    pub language: LanguageChoice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LanguageChoice {
    System,
    En,
    Es,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            interface_size: 100,
            sidebar: SidebarSide::Left,
            language: LanguageChoice::System,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SidebarSide {
    Left,
    Right,
}

/// `[terminal]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct TerminalSettings {
    /// A fixed-width font's family name; absent, the app's own list of monospace fonts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// In pixels, from 6 to 72.
    #[schemars(range(min = 6, max = 72))]
    pub font_size: u16,
    /// Lines kept above the screen, up to 1,000,000 (TERM-2).
    #[schemars(range(max = 1_000_000))]
    pub scrollback: u32,
    /// Whether the terminal shows its scrollbar.
    pub scrollbar: bool,
    pub cursor_shape: CursorShape,
    pub cursor_blink: bool,
    /// What the terminal's bell does.
    pub bell: Bell,
    /// The terminal type announced to servers (`TERM`) when a server says none.
    #[serde(rename = "type")]
    pub term_type: String,
    /// What draws the terminals. WebGL being available does not mean it is fast: drawn in
    /// software (as in WSL) the DOM renderer was three times faster (ADR-005's evidence).
    pub renderer: Renderer,
    /// A session of a server with an environment type has a border of its type's tone around
    /// its pane (SSH-131, CONN-3). Its name is always written in the tab and the pane's header.
    pub environment_border: bool,
    /// The terminal's background takes a tint of its type's tone, the text keeping its
    /// contrast.
    pub environment_tint: bool,
    /// The color scheme of a server whose files name none (SSH-49): `system` for the app's own
    /// of its theme, `light`, `dark`, or one of `ssh/schemes/`.
    pub scheme: String,
    /// The words and patterns that stand out in a session's output (TERM-14). Absent, a few
    /// ready to turn on, every one off.
    pub highlight_rules: Vec<HighlightRule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Renderer {
    /// WebGL while a terminal is on screen, the DOM renderer when WebGL cannot draw.
    Webgl,
    /// The DOM renderer always.
    Dom,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            font_family: None,
            font_size: 13,
            scrollback: 2_000,
            scrollbar: true,
            cursor_shape: CursorShape::Block,
            cursor_blink: true,
            bell: Bell::Visual,
            term_type: "xterm-256color".into(),
            renderer: Renderer::Webgl,
            environment_border: true,
            environment_tint: false,
            scheme: crate::SYSTEM_SCHEME.into(),
            highlight_rules: ready_highlight_rules(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CursorShape {
    Block,
    Underline,
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Bell {
    /// The terminal flashes.
    Visual,
    /// The system's sound.
    Sound,
    /// Nothing.
    None,
}

/// `[scrolling]`. Typing always takes the view to the end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Scrolling {
    /// When new output arrives while the person has scrolled up.
    pub on_output: OnOutput,
}

impl Default for Scrolling {
    fn default() -> Self {
        Self {
            on_output: OnOutput::Stay,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OnOutput {
    /// The view stays where it is.
    Stay,
    /// The view jumps to the end.
    End,
}

/// `[mouse]` (SSH-24). The defaults follow each system: a context menu everywhere, and the
/// middle button pasting on Linux.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Mouse {
    pub right_button: RightButton,
    /// Absent: the system's own, pasting on Linux and nothing elsewhere.
    /// Not a default written in the type, so the file's schema is the same on every system.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub middle_button: Option<MiddleButton>,
    /// Selecting text copies it.
    pub select_to_copy: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            right_button: RightButton::Menu,
            middle_button: None,
            select_to_copy: false,
        }
    }
}

impl Mouse {
    /// What the middle button does: the file's choice, else the system's.
    pub fn middle(&self) -> MiddleButton {
        self.middle_button
            .unwrap_or(if cfg!(all(unix, not(target_os = "macos"))) {
                MiddleButton::Paste
            } else {
                MiddleButton::Nothing
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RightButton {
    /// A context menu: copy, paste, select all, search, clear.
    Menu,
    Paste,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MiddleButton {
    Paste,
    Nothing,
}

/// `[tabs]` (SSH-23).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct TabSettings {
    /// A session that ends on its own with a clean exit closes its pane, and the tab with its
    /// last pane (SSH-263); after a failure, a lost connection or a non-zero exit status the
    /// pane always stays, with the reason.
    pub close_on_clean_exit: bool,
    /// The title a server sets becomes the tab's label (shown as plain text, cut short); a
    /// name the person gave the tab always wins.
    pub remote_title: bool,
    /// The window's title for the active session: `{name}`, `{user}` and `{host}` are the
    /// server's. At most 200 characters.
    pub window_title: String,
    /// At start, the tabs restored from the last run connect by themselves (WORK-6, SSH-46):
    /// only when that run ended as the person closed it, never after a crash. Off, they wait
    /// for the person.
    pub reopen_sessions: bool,
}

impl Default for TabSettings {
    fn default() -> Self {
        Self {
            close_on_clean_exit: true,
            remote_title: false,
            window_title: "{name}".into(),
            reopen_sessions: false,
        }
    }
}

/// `[closing]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Closing {
    /// When closing a tab or a window asks first.
    pub ask: CloseQuestion,
}

impl Default for Closing {
    fn default() -> Self {
        Self {
            ask: CloseQuestion::LiveSession,
        }
    }
}

/// `[opening]` (SSH-138).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Opening {
    /// Opening more servers than this at once (a folder, what the filter shows) asks first,
    /// with their list. From 1 to 500.
    #[schemars(range(min = 1, max = 500))]
    pub ask_above: u32,
}

impl Default for Opening {
    fn default() -> Self {
        Self { ask_above: 10 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CloseQuestion {
    /// Whenever a live session would close.
    LiveSession,
    /// Only when two or more live sessions would close.
    Several,
}

/// `[tree]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct TreeSettings {
    /// The server of the session in front is the one selected in the tree, and in view.
    pub follow_active_tab: bool,
}

/// `[notices]`: what the person is told about sessions they are not looking at (SSH-307,
/// TERM-15). All of it is off until they turn it on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct NoticeSettings {
    /// A session that is not in view and loses its connection is told: its tab is marked until
    /// the person looks at it.
    pub connection_lost: bool,
    /// What is told about a session is said in a system notification too: its name and what
    /// happened, never its output.
    pub system: bool,
}

/// `[updates]`: where the app looks for a newer version of itself (SSH-76). Whatever these
/// say, an update is installed only when the person asks, after it was verified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct UpdateSettings {
    /// Ask the project's GitHub releases for a newer version when the app starts.
    pub check_on_start: bool,
    /// Offer pre-releases too (a version with a suffix, such as `0.3.0-rc.1`, or a release
    /// marked as one), not only releases.
    pub prereleases: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            check_on_start: true,
            prereleases: false,
        }
    }
}

/// `[connection]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct ConnectionDefaults {
    /// Seconds between keepalives for a server that sets none; 0 sends none. Up to 3,600.
    #[schemars(range(max = 3_600))]
    pub keepalive_interval: u32,
    /// Minutes a key unlocked until the app closes may go unused before it is locked again;
    /// 0 keeps it until "Lock keys" or the app closes. Up to 1,440 (a day).
    #[schemars(range(max = 1_440))]
    pub lock_unused_keys_after: u32,
    /// The X display a server with `session.x11` forwards to (SSH-72), such as `:0` or
    /// `localhost:10.0`; empty, the app's `DISPLAY`. The app brings no X server.
    pub x11_display: String,
}

impl Default for ConnectionDefaults {
    fn default() -> Self {
        Self {
            keepalive_interval: 15,
            lock_unused_keys_after: 0,
            x11_display: String::new(),
        }
    }
}

impl ConnectionDefaults {
    /// How long an unlocked key may go unused before it is locked; `None`: until "Lock keys"
    /// or the app closes.
    pub fn unused_key_limit(&self) -> Option<std::time::Duration> {
        (self.lock_unused_keys_after > 0)
            .then(|| std::time::Duration::from_secs(u64::from(self.lock_unused_keys_after) * 60))
    }
}

/// The keys a shortcut can end in besides one character: the names a browser gives them.
const NAMED_KEYS: &[&str] = &[
    "Enter",
    "Escape",
    "Tab",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Space",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
];

fn is_command_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Why `keys` cannot be a shortcut, if it cannot: `""` (none), or `Ctrl`, `Shift` and `Alt`,
/// each at most once, then one key. Without Ctrl or Alt only a function key can be one: a
/// plain letter or Shift and a letter is what a person types.
pub(crate) fn shortcut_problem(keys: &str) -> Result<(), ShortcutProblem> {
    if keys.is_empty() {
        return Ok(());
    }
    let parts: Vec<&str> = keys.split('+').collect();
    // `Ctrl++` is Ctrl and the key `+`.
    let (modifiers, key) = match parts.as_slice() {
        [rest @ .., "", ""] => (rest, "+"),
        [rest @ .., key] => (rest, *key),
        [] => return Err(ShortcutProblem::NoKey),
    };
    let mut seen = Vec::new();
    for modifier in modifiers {
        if !matches!(*modifier, "Ctrl" | "Shift" | "Alt") || seen.contains(modifier) {
            return Err(ShortcutProblem::Modifiers {
                keys: keys.to_owned(),
            });
        }
        seen.push(*modifier);
    }
    let one_character = key.chars().count() == 1 && !key.chars().all(char::is_whitespace);
    if !one_character && !NAMED_KEYS.contains(&key) {
        return Err(ShortcutProblem::NotAKey {
            key: key.to_owned(),
        });
    }
    let function = key.len() >= 2 && key.starts_with('F') && key[1..].parse::<u8>().is_ok();
    if !seen.contains(&"Ctrl") && !seen.contains(&"Alt") && !function {
        return Err(ShortcutProblem::NeedsCtrlOrAlt {
            keys: keys.to_owned(),
        });
    }
    Ok(())
}

/// Why a shortcut is not one the app takes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShortcutProblem {
    #[error("it names no key")]
    NoKey,
    #[error("\"{keys}\" is written Ctrl, Shift and Alt, each once, then a key")]
    Modifiers { keys: String },
    #[error("{key} is not a key: one character, or a name like F5 or PageDown")]
    NotAKey { key: String },
    #[error("\"{keys}\" needs Ctrl or Alt: without them it is what a person types")]
    NeedsCtrlOrAlt { keys: String },
}

/// Why a setting cannot have its value, with the values the interface words it with (SSH-206);
/// its `Display` is the English sentence.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingProblem {
    #[error("{found} is not an interface size: use 90, 100, 110, 125 or 150")]
    InterfaceSize { found: u16 },
    #[error("a font's name is between 1 and 100 characters, with no control characters")]
    FontName,
    #[error("{found} is not a font size from 6 to 72")]
    FontSize { found: u16 },
    #[error("{found} lines is more than 1,000,000")]
    Scrollback { found: u32 },
    #[error("a terminal type is a name like xterm-256color: letters, digits and - + . _")]
    TermType,
    #[error("a scheme's name is letters, digits, - and _")]
    SchemeName,
    #[error("at most {max} highlighting rules")]
    HighlightRules { max: u32 },
    #[error(
        "`{id}` cannot name a highlighting rule: letters, digits, - and _, and no other rule's"
    )]
    HighlightId { id: String },
    #[error(
        "the highlighting rule `{id}` needs a text of 1 to {max} characters, with no control \
         characters"
    )]
    HighlightText { id: String, max: u32 },
    #[error("the window title is at most 200 characters, with no control characters")]
    WindowTitle,
    #[error("{placeholder} is not a placeholder: use {{name}}, {{user}} or {{host}}")]
    UnknownPlaceholder { placeholder: String },
    #[error("{found} is not from 1 to 500 servers")]
    OpenAskAbove { found: u32 },
    #[error("{found} seconds is more than 3,600")]
    KeepaliveInterval { found: u32 },
    #[error("`{display}` is not a display: it has no `:<number>`, as in `:0`")]
    X11Display { display: String },
    #[error("{found} minutes is more than 1,440 (a day)")]
    LockUnusedKeys { found: u32 },
    /// A program, an argument, a path or a folder has a control character: the field says
    /// which.
    #[error("it has a control character")]
    ControlCharacter,
    #[error("it has arguments and no program")]
    ArgumentsWithoutProgram,
    #[error("`{path}` is not a full path (or one from ~/)")]
    NotFullPath { path: String },
    #[error(
        "the folder is a full path (`C:\\Users\\me\\logs`, `/home/me/logs`), or empty for the \
         personal folder's `ssh/logs`"
    )]
    LogFolderNotFullPath,
    #[error("a log file's name is between 1 and {max} characters")]
    LogFileNameLength { max: u32 },
    #[error(
        "a log file's name has no `/`, `\\` or control character: it is always a file of the log \
         folder"
    )]
    LogFileNameSeparator,
    #[error("a `{{` is not closed with `}}`")]
    UnclosedPlaceholder,
    #[error("`{placeholder}` is not one of {}", known.join(", "))]
    UnknownLogPlaceholder {
        placeholder: String,
        known: Vec<String>,
    },
    #[error("{command} is not a command's id: lowercase letters, digits and _")]
    NotCommandId { command: String },
    #[error("{command}: {problem}")]
    Shortcut {
        command: String,
        problem: ShortcutProblem,
    },
}

/// A value the settings cannot have: which one, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidSetting {
    /// Its place in the file, `terminal.font_size`.
    pub field: &'static str,
    pub problem: SettingProblem,
}

impl Settings {
    /// Every value it cannot have. What the types cannot say: ranges, a font's name, the
    /// window title's pattern.
    pub fn invalid(&self) -> Vec<InvalidSetting> {
        let mut invalid = Vec::new();
        let mut push = |field: &'static str, problem: SettingProblem| {
            invalid.push(InvalidSetting { field, problem })
        };
        if !INTERFACE_SIZES.contains(&self.appearance.interface_size) {
            push(
                "appearance.interface_size",
                SettingProblem::InterfaceSize {
                    found: self.appearance.interface_size,
                },
            );
        }
        if let Some(font) = &self.terminal.font_family
            && (font.trim().is_empty() || font.chars().count() > 100 || has_control(font))
        {
            push("terminal.font_family", SettingProblem::FontName);
        }
        if !FONT_SIZES.contains(&self.terminal.font_size) {
            push(
                "terminal.font_size",
                SettingProblem::FontSize {
                    found: self.terminal.font_size,
                },
            );
        }
        if self.terminal.scrollback > MAX_SCROLLBACK {
            push(
                "terminal.scrollback",
                SettingProblem::Scrollback {
                    found: self.terminal.scrollback,
                },
            );
        }
        let term = &self.terminal.term_type;
        if term.is_empty()
            || term.len() > 64
            || !term
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-+._".contains(c))
        {
            push("terminal.type", SettingProblem::TermType);
        }
        let scheme = &self.terminal.scheme;
        if scheme.is_empty()
            || scheme.len() > 64
            || !scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            push("terminal.scheme", SettingProblem::SchemeName);
        }
        if let Some(problem) = highlight_problem(&self.terminal.highlight_rules) {
            push("terminal.highlight_rules", problem);
        }
        let title = &self.tabs.window_title;
        if title.chars().count() > MAX_WINDOW_TITLE || has_control(title) {
            push("tabs.window_title", SettingProblem::WindowTitle);
        }
        if let Some(unknown) = unknown_placeholder(title) {
            push(
                "tabs.window_title",
                SettingProblem::UnknownPlaceholder {
                    placeholder: unknown,
                },
            );
        }
        if !OPEN_ASK_ABOVE.contains(&self.opening.ask_above) {
            push(
                "opening.ask_above",
                SettingProblem::OpenAskAbove {
                    found: self.opening.ask_above,
                },
            );
        }
        if self.connection.keepalive_interval > MAX_KEEPALIVE_INTERVAL {
            push(
                "connection.keepalive_interval",
                SettingProblem::KeepaliveInterval {
                    found: self.connection.keepalive_interval,
                },
            );
        }
        let display = self.connection.x11_display.trim();
        if !display.is_empty() && !display.contains(':') {
            push(
                "connection.x11_display",
                SettingProblem::X11Display {
                    display: display.to_owned(),
                },
            );
        }
        if self.connection.lock_unused_keys_after > MAX_LOCK_UNUSED_KEYS_AFTER {
            push(
                "connection.lock_unused_keys_after",
                SettingProblem::LockUnusedKeys {
                    found: self.connection.lock_unused_keys_after,
                },
            );
        }
        if has_control(&self.x_server.program) {
            push("x_server.program", SettingProblem::ControlCharacter);
        }
        if self.x_server.args.iter().any(|arg| has_control(arg)) {
            push("x_server.args", SettingProblem::ControlCharacter);
        }
        if self.x_server.program.trim().is_empty() && !self.x_server.args.is_empty() {
            push("x_server.program", SettingProblem::ArgumentsWithoutProgram);
        }
        if has_control(&self.local_shell.program) {
            push("local_shell.program", SettingProblem::ControlCharacter);
        }
        if self.local_shell.args.iter().any(|arg| has_control(arg)) {
            push("local_shell.args", SettingProblem::ControlCharacter);
        }
        if self.local_shell.program.trim().is_empty() && !self.local_shell.args.is_empty() {
            push(
                "local_shell.program",
                SettingProblem::ArgumentsWithoutProgram,
            );
        }
        if has_control(&self.kubernetes.kubectl) {
            push("kubernetes.kubectl", SettingProblem::ControlCharacter);
        }
        if has_control(&self.files.editor) {
            push("files.editor", SettingProblem::ControlCharacter);
        }
        let kubeconfig = self.kubernetes.kubeconfig.trim();
        if has_control(kubeconfig) {
            push("kubernetes.kubeconfig", SettingProblem::ControlCharacter);
        } else if !kubeconfig.is_empty()
            && !kubeconfig.starts_with("~/")
            && !std::path::Path::new(kubeconfig).is_absolute()
        {
            push(
                "kubernetes.kubeconfig",
                SettingProblem::NotFullPath {
                    path: kubeconfig.to_owned(),
                },
            );
        }
        if let Some(problem) = self.session_log.directory_problem() {
            push("session_log.directory", problem);
        }
        if let Some(problem) = self.session_log.file_name_problem() {
            push("session_log.file_name", problem);
        }
        for (command, keys) in &self.shortcuts {
            if !is_command_id(command) {
                push(
                    "shortcuts",
                    SettingProblem::NotCommandId {
                        command: command.clone(),
                    },
                );
            } else if let Err(problem) = shortcut_problem(keys) {
                push(
                    "shortcuts",
                    SettingProblem::Shortcut {
                        command: command.clone(),
                        problem,
                    },
                );
            }
        }
        invalid
    }
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

/// The first `{…}` of a window title that is not one of its placeholders.
fn unknown_placeholder(title: &str) -> Option<String> {
    let mut rest = title;
    while let Some(start) = rest.find('{') {
        let after = &rest[start..];
        let Some(end) = after.find('}') else {
            return Some(after.to_owned());
        };
        let placeholder = &after[..=end];
        if !WINDOW_TITLE_PLACEHOLDERS.contains(&placeholder) {
            return Some(placeholder.to_owned());
        }
        rest = &after[end + 1..];
    }
    None
}

/// Reads the settings of the personal folder `personal`: every default when the file does not
/// exist; the problem when it does not load or holds a value it cannot have.
pub fn load_settings(personal: &Path) -> Result<Settings, FileProblem> {
    let file = settings_path(personal);
    match std::fs::read_to_string(&file) {
        Ok(text) => parse_settings(&file, &text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(FileProblem::unreadable(&file, &error)),
    }
}

/// Reads a settings file's text. `file` only names it in the problem.
pub fn parse_settings(file: &Path, text: &str) -> Result<Settings, FileProblem> {
    #[derive(Deserialize)]
    struct Version {
        schema_version: Option<i64>,
    }
    let version: Version =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    match version.schema_version {
        None => {
            return Err(FileProblem::new(
                file,
                ProblemKind::Invalid,
                format!(
                    "missing field `schema_version`: write `schema_version = {SETTINGS_SCHEMA_VERSION}`"
                ),
            )
            .because(crate::problem::ProblemReason::MissingSchemaVersion { expected: SETTINGS_SCHEMA_VERSION }));
        }
        Some(found) if found > i64::from(SETTINGS_SCHEMA_VERSION) => {
            return Err(FileProblem::new(
                file,
                ProblemKind::NewerVersion { found },
                format!(
                    "a newer version of SpelaionSSH wrote it (schema_version {found}); this one reads {SETTINGS_SCHEMA_VERSION}"
                ),
            )
            .because(crate::problem::ProblemReason::NewerVersion { found, reads: SETTINGS_SCHEMA_VERSION }));
        }
        Some(_) => {}
    }
    let settings: Settings =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    if settings.schema_version != SETTINGS_SCHEMA_VERSION {
        return Err(FileProblem::new(
            file,
            ProblemKind::Invalid,
            format!(
                "`schema_version` is {SETTINGS_SCHEMA_VERSION}, not {}",
                settings.schema_version
            ),
        )
        .because(crate::problem::ProblemReason::WrongSchemaVersion {
            expected: SETTINGS_SCHEMA_VERSION,
            found: Some(i64::from(settings.schema_version)),
        }));
    }
    if let Some(first) = settings.invalid().into_iter().next() {
        return Err(FileProblem::new(
            file,
            ProblemKind::Invalid,
            format!("`{}`: {}", first.field, first.problem),
        ));
    }
    Ok(settings)
}

/// Why the settings were not saved. The file, if there was one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("`{field}`: {problem}", field = .0.field, problem = .0.problem)]
    Invalid(InvalidSetting),

    /// The file on disk does not load: it is never rewritten, so nothing in it is lost.
    #[error("not saved, the file as it is does not load: {0}")]
    Refused(FileProblem),

    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },

    /// What would be written does not read back as the settings given: a fault of this
    /// program, refused rather than written.
    #[error("{}: not saved, the new file would not read back as saved: {detail}", file.display())]
    WouldNotReadBack { file: PathBuf, detail: String },
}

/// Saves `settings` to the personal folder `personal`, whole and atomically. An existing file
/// keeps its comments, its order and the way each unchanged value is written. Returns the file.
pub fn save_settings(personal: &Path, settings: &Settings) -> Result<PathBuf, SettingsError> {
    if let Some(first) = settings.invalid().into_iter().next() {
        return Err(SettingsError::Invalid(first));
    }
    let file = settings_path(personal);
    let io_error = |source| SettingsError::Io {
        file: file.clone(),
        source,
    };
    let would_not_read_back = |detail: String| SettingsError::WouldNotReadBack {
        file: file.clone(),
        detail,
    };
    let body = toml::to_string(settings).map_err(|error| would_not_read_back(error.to_string()))?;
    let fresh: DocumentMut = format!("#:schema {SETTINGS_SCHEMA_URL}\n{body}")
        .parse()
        .map_err(|error: toml_edit::TomlError| would_not_read_back(error.message().to_owned()))?;
    let existing = match std::fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(io_error(error)),
    };
    let text = match &existing {
        Some(old) => {
            parse_settings(&file, old).map_err(SettingsError::Refused)?;
            let mut document: DocumentMut =
                old.parse().map_err(|error: toml_edit::TomlError| {
                    would_not_read_back(error.message().to_owned())
                })?;
            merge_tables(document.as_table_mut(), fresh.as_table(), false);
            document.to_string()
        }
        None => fresh.to_string(),
    };
    match parse_settings(&file, &text) {
        Ok(read_back) if read_back == *settings => {}
        Ok(_) => return Err(would_not_read_back("a value differs".into())),
        Err(problem) => return Err(would_not_read_back(problem.message)),
    }
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(file);
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(&file, text.as_bytes()).map_err(io_error)?;
    Ok(file)
}

/// The JSON Schema of the settings file, with its address as `$id`.
pub fn settings_schema() -> schemars::Schema {
    let mut schema = schemars::schema_for!(Settings);
    schema.insert("$id".into(), SETTINGS_SCHEMA_URL.into());
    schema
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_shortcut_is_modifiers_then_one_key_and_never_what_a_person_types() {
        for good in [
            "",
            "Ctrl+Shift+P",
            "Ctrl+,",
            "Alt+F4",
            "F11",
            "Ctrl++",
            "Ctrl+PageDown",
            "Shift+F10",
        ] {
            assert_eq!(shortcut_problem(good), Ok(()), "{good}");
        }
        for bad in [
            "P",
            "Shift+P",
            "Ctrl+Ctrl+P",
            "Cmd+P",
            "Ctrl+",
            "Ctrl+Foo",
            "Ctrl+ ",
            "Super+P",
        ] {
            assert!(shortcut_problem(bad).is_err(), "{bad}");
        }
        let mut settings = Settings::default();
        settings
            .shortcuts
            .insert("command_palette".into(), "Ctrl+Shift+P".into());
        assert!(settings.invalid().is_empty());
        settings.shortcuts.insert("Bad Id".into(), "Ctrl+K".into());
        settings
            .shortcuts
            .insert("toggle_side_panel".into(), "B".into());
        let invalid = settings.invalid();
        assert_eq!(invalid.len(), 2, "{invalid:?}");
        assert!(invalid.iter().all(|problem| problem.field == "shortcuts"));
    }

    #[test]
    fn a_changed_shortcut_is_saved_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings
            .shortcuts
            .insert("full_screen".into(), "Ctrl+Shift+F11".into());
        save_settings(dir.path(), &settings).unwrap();
        let text = fs::read_to_string(settings_path(dir.path())).unwrap();
        assert!(text.contains("[shortcuts]"), "{text}");
        assert_eq!(load_settings(dir.path()).unwrap(), settings);
    }

    #[test]
    fn a_lost_connection_is_told_only_once_the_person_asks_for_it() {
        assert!(!Settings::default().notices.connection_lost);
        let old = parse_settings(
            Path::new("settings.toml"),
            "schema_version = 1\n[tabs]\nremote_title = true\n",
        )
        .unwrap();
        assert!(!old.notices.connection_lost, "a file from before it");
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.notices.connection_lost = true;
        save_settings(dir.path(), &settings).unwrap();
        assert!(load_settings(dir.path()).unwrap().notices.connection_lost);
    }

    #[test]
    fn a_system_notification_is_a_choice_of_its_own() {
        assert!(!Settings::default().notices.system);
        let only_marks = parse_settings(
            Path::new("settings.toml"),
            "schema_version = 1\n[notices]\nconnection_lost = true\n",
        )
        .unwrap();
        assert!(
            !only_marks.notices.system,
            "a mark on a tab asks for no more"
        );
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.notices.system = true;
        save_settings(dir.path(), &settings).unwrap();
        assert!(load_settings(dir.path()).unwrap().notices.system);
    }

    #[test]
    fn no_file_is_every_default_and_an_empty_one_too() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_settings(dir.path()).unwrap(), Settings::default());
        fs::create_dir_all(dir.path().join("ssh")).unwrap();
        fs::write(settings_path(dir.path()), "schema_version = 1\n").unwrap();
        assert_eq!(load_settings(dir.path()).unwrap(), Settings::default());
    }

    #[test]
    fn a_saved_file_reads_back_and_keeps_its_comments() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.appearance.theme = Theme::Dark;
        settings.terminal.font_family = Some("Cascadia Mono".into());
        let file = save_settings(dir.path(), &settings).unwrap();
        assert_eq!(file, dir.path().join("ssh").join("settings.toml"));
        let text = fs::read_to_string(&file).unwrap();
        assert!(
            text.starts_with("#:schema https://spelaion.dev/schema/ssh/settings.schema.json\n")
        );
        assert_eq!(load_settings(dir.path()).unwrap(), settings);

        let commented = text.replace("[terminal]", "# Larger on the laptop.\n[terminal]");
        fs::write(&file, &commented).unwrap();
        settings.terminal.font_size = 15;
        save_settings(dir.path(), &settings).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(
            text.contains("# Larger on the laptop.\n[terminal]"),
            "{text}"
        );
        assert!(text.contains("font_size = 15"), "{text}");
        assert_eq!(load_settings(dir.path()).unwrap(), settings);
    }

    #[test]
    fn the_editor_is_the_systems_until_a_program_is_named() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::default().files.editor_program(), None);
        let mut settings = Settings::default();
        settings.files.editor = "C:/Program Files/Notepad++/notepad++.exe".into();
        save_settings(dir.path(), &settings).unwrap();
        let text = fs::read_to_string(settings_path(dir.path())).unwrap();
        assert!(
            text.contains("[files]\neditor = \"C:/Program Files/Notepad++/notepad++.exe\""),
            "{text}"
        );
        let loaded = load_settings(dir.path()).unwrap();
        assert_eq!(
            loaded.files.editor_program(),
            Some("C:/Program Files/Notepad++/notepad++.exe")
        );
        settings.files.editor = "   ".into();
        assert_eq!(settings.files.editor_program(), None);
        // The editor is one program: arguments are not a field of it.
        let text = "schema_version = 1\n[files]\nargs = [\"-n\"]\n";
        assert!(parse_settings(Path::new("settings.toml"), text).is_err());
    }

    #[test]
    fn a_value_it_cannot_have_is_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let bad = [
            ("appearance.interface_size", {
                let mut s = Settings::default();
                s.appearance.interface_size = 105;
                s
            }),
            ("terminal.font_size", {
                let mut s = Settings::default();
                s.terminal.font_size = 5;
                s
            }),
            ("terminal.font_family", {
                let mut s = Settings::default();
                s.terminal.font_family = Some(" ".into());
                s
            }),
            ("terminal.scrollback", {
                let mut s = Settings::default();
                s.terminal.scrollback = 1_000_001;
                s
            }),
            ("terminal.type", {
                let mut s = Settings::default();
                s.terminal.term_type = "xterm; rm -rf".into();
                s
            }),
            ("tabs.window_title", {
                let mut s = Settings::default();
                s.tabs.window_title = "{name} {password}".into();
                s
            }),
            ("tabs.window_title", {
                let mut s = Settings::default();
                s.tabs.window_title = "a\u{1b}]0;b".into();
                s
            }),
            ("connection.keepalive_interval", {
                let mut s = Settings::default();
                s.connection.keepalive_interval = 3_601;
                s
            }),
            ("connection.lock_unused_keys_after", {
                let mut s = Settings::default();
                s.connection.lock_unused_keys_after = 1_441;
                s
            }),
            ("opening.ask_above", {
                let mut s = Settings::default();
                s.opening.ask_above = 0;
                s
            }),
            ("opening.ask_above", {
                let mut s = Settings::default();
                s.opening.ask_above = 501;
                s
            }),
            ("connection.x11_display", {
                let mut s = Settings::default();
                s.connection.x11_display = "localhost".into();
                s
            }),
            ("x_server.program", {
                let mut s = Settings::default();
                s.x_server.program = "vcxsrv.exe\r\ncalc.exe".into();
                s
            }),
            ("x_server.args", {
                let mut s = Settings::default();
                s.x_server.program = "vcxsrv.exe".into();
                s.x_server.args = vec![":0".into(), "-a\u{1b}".into()];
                s
            }),
            ("x_server.program", {
                let mut s = Settings::default();
                s.x_server.args = vec![":0".into()];
                s
            }),
            ("kubernetes.kubeconfig", {
                let mut s = Settings::default();
                s.kubernetes.kubeconfig = "kube/config".into();
                s
            }),
            ("kubernetes.kubectl", {
                let mut s = Settings::default();
                s.kubernetes.kubectl = "kubectl\n--kubeconfig=x".into();
                s
            }),
            ("files.editor", {
                let mut s = Settings::default();
                s.files.editor = "code\r\ncalc.exe".into();
                s
            }),
            ("local_shell.program", {
                let mut s = Settings::default();
                s.local_shell.program = "pwsh\r\ncalc.exe".into();
                s
            }),
            ("local_shell.args", {
                let mut s = Settings::default();
                s.local_shell.program = "pwsh".into();
                s.local_shell.args = vec!["-NoLogo\u{7}".into()];
                s
            }),
            ("local_shell.program", {
                let mut s = Settings::default();
                s.local_shell.args = vec!["-l".into()];
                s
            }),
        ];
        for (field, settings) in bad {
            match save_settings(dir.path(), &settings) {
                Err(SettingsError::Invalid(invalid)) => assert_eq!(invalid.field, field),
                other => panic!("{field}: {other:?}"),
            }
        }
        assert!(!settings_path(dir.path()).exists());
    }

    #[test]
    fn the_window_title_takes_its_placeholders_and_text() {
        let mut settings = Settings::default();
        settings.tabs.window_title = "{user}@{host} — {name}".into();
        assert!(settings.invalid().is_empty());
        settings.tabs.window_title = "{name".into();
        assert_eq!(settings.invalid().len(), 1);
    }

    #[test]
    fn a_file_that_does_not_load_is_a_problem_and_is_never_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("ssh")).unwrap();
        let file = settings_path(dir.path());
        for text in [
            "schema_version = 2\n[future]\nx = 1\n",
            "schema_version = 1\n[terminal]\nfont_size = \"big\"\n",
            "schema_version = 1\nunknown = true\n",
            "schema_version = 1\n[appearance]\ninterface_size = 7\n",
            "[appearance]\ntheme = \"dark\"\n",
        ] {
            fs::write(&file, text).unwrap();
            let problem = load_settings(dir.path()).unwrap_err();
            assert_eq!(problem.file, file, "{text}");
            let error = save_settings(dir.path(), &Settings::default()).unwrap_err();
            assert!(
                matches!(error, SettingsError::Refused(_)),
                "{text}: {error}"
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        fs::write(&file, "schema_version = 2\n").unwrap();
        assert!(matches!(
            load_settings(dir.path()).unwrap_err().kind,
            ProblemKind::NewerVersion { found: 2 }
        ));
    }

    /// SSH-263: a clean exit closes its pane unless the file says otherwise, and a file that
    /// already says `false` keeps it.
    #[test]
    fn a_clean_exit_closes_its_pane_by_default_and_a_file_keeps_its_choice() {
        assert!(Settings::default().tabs.close_on_clean_exit);
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("ssh")).unwrap();
        fs::write(
            settings_path(dir.path()),
            "schema_version = 1
[tabs]
close_on_clean_exit = false
",
        )
        .unwrap();
        assert!(!load_settings(dir.path()).unwrap().tabs.close_on_clean_exit);
        fs::write(
            settings_path(dir.path()),
            "schema_version = 1
[tabs]
remote_title = true
",
        )
        .unwrap();
        assert!(load_settings(dir.path()).unwrap().tabs.close_on_clean_exit);
    }

    #[test]
    fn the_middle_button_pastes_by_default_on_linux_only() {
        let expected = if cfg!(all(unix, not(target_os = "macos"))) {
            MiddleButton::Paste
        } else {
            MiddleButton::Nothing
        };
        assert_eq!(Mouse::default().middle(), expected);
        let chosen = Mouse {
            middle_button: Some(MiddleButton::Paste),
            ..Mouse::default()
        };
        assert_eq!(chosen.middle(), MiddleButton::Paste);
        assert_eq!(Mouse::default().right_button, RightButton::Menu);
    }

    /// SSH-76: updates are looked for at start and pre-releases are not offered, unless the
    /// file says otherwise; an unknown field of `[updates]` is refused like any other.
    #[test]
    fn updates_are_checked_at_start_and_pre_releases_are_opt_in() {
        let defaults = Settings::default().updates;
        assert!(defaults.check_on_start);
        assert!(!defaults.prereleases);
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("ssh")).unwrap();
        let file = settings_path(dir.path());
        fs::write(
            &file,
            "schema_version = 1\n[updates]\ncheck_on_start = false\nprereleases = true\n",
        )
        .unwrap();
        let read = load_settings(dir.path()).unwrap().updates;
        assert!(!read.check_on_start);
        assert!(read.prereleases);
        fs::write(&file, "schema_version = 1\n[updates]\nchannel = \"beta\"\n").unwrap();
        assert!(load_settings(dir.path()).is_err());
    }

    /// SSH-138: opening more than ten servers at once asks first, unless the file says another
    /// number.
    #[test]
    fn opening_many_asks_above_ten_unless_the_file_says_otherwise() {
        assert_eq!(Settings::default().opening.ask_above, 10);
        let read: Settings = toml::from_str(
            "schema_version = 1
[opening]
ask_above = 25
",
        )
        .unwrap();
        assert_eq!(read.opening.ask_above, 25);
        assert!(
            toml::from_str::<Settings>(
                "schema_version = 1
[opening]
always = true
"
            )
            .is_err()
        );
    }

    /// SSH-160: the time an unlocked key may go unused, in minutes; 0 keeps it.
    #[test]
    fn an_unused_key_is_locked_after_the_minutes_set() {
        let mut connection = ConnectionDefaults::default();
        assert_eq!(connection.unused_key_limit(), None, "kept by default");
        connection.lock_unused_keys_after = 1;
        assert_eq!(
            connection.unused_key_limit(),
            Some(std::time::Duration::from_secs(60))
        );
        connection.lock_unused_keys_after = MAX_LOCK_UNUSED_KEYS_AFTER;
        assert_eq!(
            connection.unused_key_limit(),
            Some(std::time::Duration::from_secs(86_400))
        );
        let read: Settings =
            toml::from_str("schema_version = 1\n[connection]\nlock_unused_keys_after = 5\n")
                .unwrap();
        assert_eq!(read.connection.lock_unused_keys_after, 5);
        assert_eq!(read.connection.keepalive_interval, 15);
    }
}
