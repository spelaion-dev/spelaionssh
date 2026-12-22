//! The person's settings (SSH-48): read and saved by `spelaionssh-config` in
//! `ssh/settings.toml`, and applied to every window at once. Saving tells every window
//! (`SettingsChanged`), which applies what it shows: the theme and the side panel's side; the
//! interface size is the webview's own zoom, set here on every window. The terminal's, the
//! mouse's, the tabs' and the connections' settings are read by what uses them as it arrives
//! (SSH-20, SSH-23, SSH-24, SSH-37).
//!
//! These types translate the configuration's own, generated to TypeScript.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config as config;
use spelaionssh_config::personal_folder;
use spelaionssh_desktop_macros::command;
use tauri::Manager;
use tauri_specta::Event;

use crate::connections::{ConnectionKeyItem, ToneItem};
use crate::error::{CmdResult, CommandError};

macro_rules! mirror_enum {
    ($(#[$meta:meta])* $name:ident = $theirs:ident { $($variant:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
        #[serde(rename_all = "camelCase")]
        pub enum $name { $($variant),+ }

        impl From<config::$theirs> for $name {
            fn from(value: config::$theirs) -> Self {
                match value { $(config::$theirs::$variant => Self::$variant),+ }
            }
        }

        impl From<$name> for config::$theirs {
            fn from(value: $name) -> Self {
                match value { $($name::$variant => Self::$variant),+ }
            }
        }
    };
}

mirror_enum!(
    ThemeItem = Theme {
        System,
        Light,
        Dark
    }
);
mirror_enum!(SidebarSideItem = SidebarSide { Left, Right });
mirror_enum!(
    CursorShapeItem = CursorShape {
        Block,
        Underline,
        Bar
    }
);
mirror_enum!(
    BellItem = Bell {
        Visual,
        Sound,
        None
    }
);
mirror_enum!(OnOutputItem = OnOutput { Stay, End });
mirror_enum!(RightButtonItem = RightButton { Menu, Paste });
mirror_enum!(MiddleButtonItem = MiddleButton { Paste, Nothing });
mirror_enum!(RendererItem = Renderer { Webgl, Dom });
mirror_enum!(LanguageItem = LanguageChoice { System, En, Es });
mirror_enum!(
    CloseQuestionItem = CloseQuestion {
        LiveSession,
        Several
    }
);
mirror_enum!(LogFormatItem = LogFormat { Text, Raw });
mirror_enum!(HighlightKindItem = HighlightKind { Word, Pattern });
mirror_enum!(
    XServerStartItem = XServerStart {
        Never,
        WithApp,
        FirstSession
    }
);

/// A rule of what stands out in a session's output (TERM-14). The page has the matcher: it says
/// whether a pattern is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HighlightRuleItem {
    pub id: String,
    pub text: String,
    pub kind: HighlightKindItem,
    pub tone: ToneItem,
    /// Every session uses it, but for a server or a folder that names its own.
    pub on: bool,
}

impl From<&config::HighlightRule> for HighlightRuleItem {
    fn from(rule: &config::HighlightRule) -> Self {
        Self {
            id: rule.id.clone(),
            text: rule.text.clone(),
            kind: rule.kind.into(),
            tone: rule.tone.into(),
            on: rule.on,
        }
    }
}

impl From<HighlightRuleItem> for config::HighlightRule {
    fn from(rule: HighlightRuleItem) -> Self {
        Self {
            id: rule.id,
            text: rule.text,
            kind: rule.kind.into(),
            tone: rule.tone.into(),
            on: rule.on,
        }
    }
}

/// Every setting, as the settings page shows and saves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsItem {
    pub theme: ThemeItem,
    /// In percent, one of `SettingsLimits::interface_sizes`.
    pub interface_size: u16,
    pub sidebar: SidebarSideItem,
    pub language: LanguageItem,
    /// `null` for the app's own list of monospace fonts.
    pub font_family: Option<String>,
    pub font_size: u16,
    pub scrollback: u32,
    pub scrollbar: bool,
    pub cursor_shape: CursorShapeItem,
    pub cursor_blink: bool,
    pub bell: BellItem,
    pub term_type: String,
    pub renderer: RendererItem,
    /// A border of the environment type's tone around its sessions' panes (SSH-131).
    pub environment_border: bool,
    /// A tint of that tone on their terminals' background.
    pub environment_tint: bool,
    /// The color scheme of a server whose files name none: `system`, `light`, `dark` or one of
    /// the person's (SSH-49).
    pub scheme: String,
    /// What stands out in a session's output (TERM-14).
    pub highlight_rules: Vec<HighlightRuleItem>,
    pub on_output: OnOutputItem,
    pub right_button: RightButtonItem,
    pub middle_button: MiddleButtonItem,
    pub select_to_copy: bool,
    pub close_on_clean_exit: bool,
    pub remote_title: bool,
    pub window_title: String,
    /// The restored tabs connect at start, when the last run ended cleanly (SSH-46).
    pub reopen_sessions: bool,
    pub close_question: CloseQuestionItem,
    /// Opening more servers than this at once asks first, with their list (SSH-138).
    pub open_ask_above: u32,
    pub keepalive_interval: u32,
    /// Minutes; 0 keeps an unlocked key until "Lock keys" or the app closes.
    pub lock_unused_keys_after: u32,
    /// The X display for X11 forwarding (SSH-72); empty, the app's `DISPLAY`.
    pub x11_display: String,
    pub follow_active_tab: bool,
    /// Tell when a session out of view loses its connection (SSH-307).
    pub tell_lost_connections: bool,
    /// Say what is told about a session in a system notification too (SSH-307).
    pub system_notifications: bool,
    /// Ask for a newer version when the app starts (SSH-76).
    pub check_updates_on_start: bool,
    /// Offer pre-releases too, not only releases (SSH-76).
    pub offer_prereleases: bool,
    /// Every session writes its log, unless its server or a folder says otherwise (TERM-8).
    pub log_every_session: bool,
    /// An absolute path; empty for the personal folder's `ssh/logs`.
    pub log_directory: String,
    /// The file's name, from `SettingsLimits::log_file_placeholders`.
    pub log_file_name: String,
    pub log_format: LogFormatItem,
    /// The person's X server (SSH-133): a path or a name on the `PATH`; empty for none.
    pub x_server_program: String,
    /// Its arguments, each one.
    pub x_server_args: Vec<String>,
    /// When the app starts it.
    pub x_server_start: XServerStartItem,
    /// The person's `kubectl` (SSH-99): a path or a name on the `PATH`; empty for `kubectl`.
    pub kubectl: String,
    /// The kubeconfig it reads; empty for kubectl's own default.
    pub kubeconfig: String,
    /// The program a server's file is edited in (SSH-170): a path or a name on the `PATH`;
    /// empty for a local text editor.
    pub editor: String,
    /// The local shell tab's program (SSH-108): a path or a name on the `PATH`; empty for this
    /// computer's own shell.
    pub local_shell_program: String,
    /// Its arguments, each one.
    pub local_shell_args: Vec<String>,
    /// The person's own keys for the app's commands, by command id (SSH-47); `""` takes a
    /// command's key away.
    pub shortcuts: std::collections::BTreeMap<String, String>,
}

impl From<&config::Settings> for SettingsItem {
    fn from(s: &config::Settings) -> Self {
        Self {
            theme: s.appearance.theme.into(),
            interface_size: s.appearance.interface_size,
            sidebar: s.appearance.sidebar.into(),
            language: s.appearance.language.into(),
            font_family: s.terminal.font_family.clone(),
            font_size: s.terminal.font_size,
            scrollback: s.terminal.scrollback,
            scrollbar: s.terminal.scrollbar,
            cursor_shape: s.terminal.cursor_shape.into(),
            cursor_blink: s.terminal.cursor_blink,
            bell: s.terminal.bell.into(),
            term_type: s.terminal.term_type.clone(),
            renderer: s.terminal.renderer.into(),
            environment_border: s.terminal.environment_border,
            environment_tint: s.terminal.environment_tint,
            scheme: s.terminal.scheme.clone(),
            highlight_rules: s.terminal.highlight_rules.iter().map(Into::into).collect(),
            on_output: s.scrolling.on_output.into(),
            right_button: s.mouse.right_button.into(),
            middle_button: s.mouse.middle().into(),
            select_to_copy: s.mouse.select_to_copy,
            close_on_clean_exit: s.tabs.close_on_clean_exit,
            remote_title: s.tabs.remote_title,
            window_title: s.tabs.window_title.clone(),
            reopen_sessions: s.tabs.reopen_sessions,
            close_question: s.closing.ask.into(),
            open_ask_above: s.opening.ask_above,
            keepalive_interval: s.connection.keepalive_interval,
            lock_unused_keys_after: s.connection.lock_unused_keys_after,
            x11_display: s.connection.x11_display.clone(),
            follow_active_tab: s.tree.follow_active_tab,
            tell_lost_connections: s.notices.connection_lost,
            system_notifications: s.notices.system,
            check_updates_on_start: s.updates.check_on_start,
            offer_prereleases: s.updates.prereleases,
            log_every_session: s.session_log.every_session,
            log_directory: s.session_log.directory.clone(),
            log_file_name: s.session_log.file_name.clone(),
            log_format: s.session_log.format.into(),
            x_server_program: s.x_server.program.clone(),
            x_server_args: s.x_server.args.clone(),
            x_server_start: s.x_server.start.into(),
            kubectl: s.kubernetes.kubectl.clone(),
            kubeconfig: s.kubernetes.kubeconfig.clone(),
            editor: s.files.editor.clone(),
            local_shell_program: s.local_shell.program.clone(),
            local_shell_args: s.local_shell.args.clone(),
            shortcuts: s.shortcuts.clone(),
        }
    }
}

impl From<SettingsItem> for config::Settings {
    fn from(s: SettingsItem) -> Self {
        config::Settings {
            schema_version: config::SETTINGS_SCHEMA_VERSION,
            appearance: config::Appearance {
                theme: s.theme.into(),
                interface_size: s.interface_size,
                sidebar: s.sidebar.into(),
                language: s.language.into(),
            },
            terminal: config::TerminalSettings {
                font_family: s
                    .font_family
                    .map(|font| font.trim().to_owned())
                    .filter(|font| !font.is_empty()),
                font_size: s.font_size,
                scrollback: s.scrollback,
                scrollbar: s.scrollbar,
                cursor_shape: s.cursor_shape.into(),
                cursor_blink: s.cursor_blink,
                bell: s.bell.into(),
                term_type: s.term_type.trim().to_owned(),
                renderer: s.renderer.into(),
                environment_border: s.environment_border,
                environment_tint: s.environment_tint,
                scheme: s.scheme.trim().to_owned(),
                highlight_rules: s.highlight_rules.into_iter().map(Into::into).collect(),
            },
            scrolling: config::Scrolling {
                on_output: s.on_output.into(),
            },
            mouse: config::Mouse {
                right_button: s.right_button.into(),
                // Written as chosen: what the page shows is what the file then says.
                middle_button: Some(s.middle_button.into()),
                select_to_copy: s.select_to_copy,
            },
            tabs: config::TabSettings {
                close_on_clean_exit: s.close_on_clean_exit,
                remote_title: s.remote_title,
                window_title: s.window_title,
                reopen_sessions: s.reopen_sessions,
            },
            closing: config::Closing {
                ask: s.close_question.into(),
            },
            opening: config::Opening {
                ask_above: s.open_ask_above,
            },
            connection: config::ConnectionDefaults {
                keepalive_interval: s.keepalive_interval,
                lock_unused_keys_after: s.lock_unused_keys_after,
                x11_display: s.x11_display,
            },
            tree: config::TreeSettings {
                follow_active_tab: s.follow_active_tab,
            },
            notices: config::NoticeSettings {
                connection_lost: s.tell_lost_connections,
                system: s.system_notifications,
            },
            updates: config::UpdateSettings {
                check_on_start: s.check_updates_on_start,
                prereleases: s.offer_prereleases,
            },
            session_log: config::SessionLogSettings {
                every_session: s.log_every_session,
                directory: s.log_directory.trim().to_owned(),
                file_name: s.log_file_name.trim().to_owned(),
                format: s.log_format.into(),
            },
            x_server: config::XServerSettings {
                program: s.x_server_program.trim().to_owned(),
                args: s.x_server_args,
                start: s.x_server_start.into(),
            },
            kubernetes: config::KubernetesSettings {
                kubectl: s.kubectl.trim().to_owned(),
                kubeconfig: s.kubeconfig.trim().to_owned(),
            },
            files: config::FileSettings {
                editor: s.editor.trim().to_owned(),
            },
            local_shell: config::LocalShellSettings {
                program: s.local_shell_program.trim().to_owned(),
                args: s.local_shell_args,
            },
            shortcuts: s.shortcuts,
        }
    }
}

/// The settings as the file says them, or every default and why the file is not used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsState {
    pub settings: SettingsItem,
    /// The file does not load: the defaults apply, and saving is refused until it is fixed.
    pub problem: Option<crate::problems::FileProblemItem>,
}

/// What the settings may be, as the configuration checks them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SettingsLimits {
    pub interface_sizes: Vec<u16>,
    pub font_size_min: u16,
    pub font_size_max: u16,
    pub max_scrollback: u32,
    pub max_keepalive_interval: u32,
    pub max_lock_unused_keys_after: u32,
    pub max_window_title: u32,
    pub open_ask_above_min: u32,
    pub open_ask_above_max: u32,
    pub window_title_placeholders: Vec<String>,
    pub log_file_placeholders: Vec<String>,
    /// The folder of the logs when the settings name none.
    pub default_log_directory: String,
}

/// The settings were saved: every window applies them.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChanged {
    pub settings: SettingsItem,
}

/// The webview's zoom for an interface size in percent.
pub(crate) fn interface_scale(size: u16) -> f64 {
    f64::from(size) / 100.0
}

/// The settings now: what the file says, or every default when it does not exist or does not
/// load.
pub(crate) fn current() -> config::Settings {
    personal_folder()
        .and_then(|personal| config::load_settings(&personal).ok())
        .unwrap_or_default()
}

#[command]
pub async fn get_settings() -> CmdResult<SettingsState> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    Ok(match config::load_settings(&personal) {
        Ok(settings) => SettingsState {
            settings: SettingsItem::from(&settings),
            problem: None,
        },
        Err(problem) => SettingsState {
            settings: SettingsItem::from(&config::Settings::default()),
            problem: Some((&problem).into()),
        },
    })
}

/// The highlighting rules a connection's files name (TERM-14), its own or a folder's above it;
/// `null` for the ones on in the settings, and always for a team folder's.
#[command]
pub async fn connection_highlight(key: ConnectionKeyItem) -> CmdResult<Option<Vec<String>>> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let config = crate::connections::load_all(&personal);
    Ok(config.highlight(&key.into()))
}

#[command]
pub async fn settings_limits() -> CmdResult<SettingsLimits> {
    Ok(SettingsLimits {
        interface_sizes: config::INTERFACE_SIZES.to_vec(),
        font_size_min: *config::FONT_SIZES.start(),
        font_size_max: *config::FONT_SIZES.end(),
        max_scrollback: config::MAX_SCROLLBACK,
        max_keepalive_interval: config::MAX_KEEPALIVE_INTERVAL,
        max_lock_unused_keys_after: config::MAX_LOCK_UNUSED_KEYS_AFTER,
        open_ask_above_min: *config::OPEN_ASK_ABOVE.start(),
        open_ask_above_max: *config::OPEN_ASK_ABOVE.end(),
        max_window_title: u32::try_from(config::MAX_WINDOW_TITLE).unwrap_or(u32::MAX),
        window_title_placeholders: config::WINDOW_TITLE_PLACEHOLDERS
            .iter()
            .map(|p| (*p).to_owned())
            .collect(),
        log_file_placeholders: config::LOG_FILE_PLACEHOLDERS
            .iter()
            .map(|p| (*p).to_owned())
            .collect(),
        default_log_directory: personal_folder()
            .map(|personal| {
                config::SessionLogSettings::default()
                    .directory_in(&personal)
                    .display()
                    .to_string()
            })
            .unwrap_or_default(),
    })
}

/// Saves every setting, then applies them to every window: the interface size here, the rest
/// in each window's page when it hears `SettingsChanged`. The configuration refuses a value it
/// cannot have, and then nothing changes. Returns what was saved.
#[command]
pub async fn save_settings(
    settings: SettingsItem,
    app: tauri::AppHandle,
    state: tauri::State<'_, Option<crate::sessions::Sessions>>,
) -> CmdResult<SettingsItem> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let settings = config::Settings::from(settings);
    config::save_settings(&personal, &settings)
        .map_err(|error| crate::reasons::settings(error).into_error(crate::reasons::not_saved))?;
    // Unlocked keys are locked after the new time without use, from now on (SSH-160).
    if let Some(sessions) = state.as_ref() {
        sessions
            .prompts
            .unlocked_keys()
            .set_idle_limit(settings.connection.unused_key_limit());
        // The X server's program and display, for the next start (SSH-133).
        crate::x_server::apply(sessions, &settings).await;
    }
    let saved = SettingsItem::from(&settings);
    for window in app.webview_windows().values() {
        // A window that cannot zoom keeps its size; the others still change.
        let _ = window.set_zoom(interface_scale(saved.interface_size));
    }
    // Every window hears it, the one that saved included. One that misses it keeps what it
    // had until it reads the settings again.
    let _ = SettingsChanged {
        settings: saved.clone(),
    }
    .emit(&app);
    Ok(saved)
}

/// The families of the system's fixed-width fonts, sorted: the settings page offers them, and
/// a name can still be typed.
#[command]
pub async fn system_fonts() -> CmdResult<Vec<String>> {
    let fonts = tauri::async_runtime::spawn_blocking(|| {
        let mut database = fontdb::Database::new();
        database.load_system_fonts();
        let mut families: Vec<String> = database
            .faces()
            .filter(|face| face.monospaced)
            .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
            .collect();
        families.sort_by_key(|name| name.to_lowercase());
        families.dedup();
        families
    })
    .await
    .unwrap_or_default();
    Ok(fonts)
}
