//! The session log (TERM-8): where a session's output is written, and in which form. The
//! directory and the file's name are the person's settings (`[session_log]`); a server or a
//! folder, a team folder's among them, only turns the log on or off (`[session] log`). No value
//! of a server takes the file out of the directory: its name and host are made safe before
//! they become part of the file's name.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The placeholders a log file's name may hold.
pub const LOG_FILE_PLACEHOLDERS: [&str; 4] = ["{name}", "{host}", "{date}", "{time}"];

/// The longest pattern of a log file's name, in characters.
pub const MAX_LOG_FILE_NAME: usize = 200;

/// The directory of the logs when the settings name none, under the personal folder.
pub const DEFAULT_LOG_DIR: &str = "ssh/logs";

/// What a log file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LogFormat {
    /// The text as shown: the output's characters and line breaks, without the terminal's
    /// control sequences (colors, cursor moves, titles).
    #[default]
    Text,
    /// The bytes as the server sent them, control sequences and all, in its encoding.
    Raw,
}

/// `[session_log]` of the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct SessionLogSettings {
    /// Every session writes its log, unless its server or a folder above says `log = false`.
    pub every_session: bool,
    /// Where the files go: an absolute path. Empty is `ssh/logs` in the personal folder.
    pub directory: String,
    /// The file's name, from `{name}`, `{host}`, `{date}` (`2026-12-03`) and `{time}`
    /// (`14-05-09`). No folders: it is always a file of the directory.
    pub file_name: String,
    pub format: LogFormat,
}

impl Default for SessionLogSettings {
    fn default() -> Self {
        Self {
            every_session: false,
            directory: String::new(),
            file_name: "{name}_{date}_{time}.log".into(),
            format: LogFormat::Text,
        }
    }
}

impl SessionLogSettings {
    /// Why `directory` cannot be the log's, if it cannot.
    pub fn directory_problem(&self) -> Option<String> {
        let directory = self.directory.trim();
        if directory.is_empty() {
            return None;
        }
        if directory.chars().any(char::is_control) {
            return Some("the folder has a control character".into());
        }
        (!Path::new(directory).is_absolute()).then(|| {
            "the folder is a full path (`C:\\Users\\me\\logs`, `/home/me/logs`), or empty for \
             the personal folder's `ssh/logs`"
                .into()
        })
    }

    /// Why `file_name` cannot be a log file's name, if it cannot.
    pub fn file_name_problem(&self) -> Option<String> {
        let pattern = &self.file_name;
        if pattern.trim().is_empty() || pattern.chars().count() > MAX_LOG_FILE_NAME {
            return Some(format!(
                "a log file's name is between 1 and {MAX_LOG_FILE_NAME} characters"
            ));
        }
        if pattern.contains(['/', '\\']) || pattern.chars().any(char::is_control) {
            return Some(
                "a log file's name has no `/`, `\\` or control character: it is always a file \
                 of the log folder"
                    .into(),
            );
        }
        let mut rest = pattern.as_str();
        while let Some(start) = rest.find('{') {
            let after = &rest[start..];
            let Some(end) = after.find('}') else {
                return Some("a `{` is not closed with `}`".into());
            };
            let placeholder = &after[..=end];
            if !LOG_FILE_PLACEHOLDERS.contains(&placeholder) {
                return Some(format!(
                    "`{placeholder}` is not one of {}",
                    LOG_FILE_PLACEHOLDERS.join(", ")
                ));
            }
            rest = &after[end + 1..];
        }
        None
    }

    /// The directory of the logs: the one the settings name, else `ssh/logs` in `personal`.
    pub fn directory_in(&self, personal: &Path) -> PathBuf {
        match self.directory.trim() {
            "" => personal.join(DEFAULT_LOG_DIR),
            directory => PathBuf::from(directory),
        }
    }
}

/// A session's log, as the core writes it: resolved for one connection whose log is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLog {
    /// The folder every log file of the person goes to.
    pub directory: PathBuf,
    /// The settings' pattern of the file's name.
    pub file_name: String,
    pub format: LogFormat,
}

impl SessionLog {
    /// The file for a session of the server `name` at `host`, started on `date` at `time`:
    /// always directly in [`directory`](Self::directory), whatever the name and host hold.
    pub fn file(&self, name: &str, host: &str, date: &str, time: &str) -> PathBuf {
        let mut out = String::with_capacity(self.file_name.len() + name.len());
        let mut rest = self.file_name.as_str();
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let after = &rest[start..];
            let end = after.find('}').map_or(after.len(), |end| end + 1);
            let value = match &after[..end] {
                "{name}" => safe(name),
                "{host}" => safe(host),
                "{date}" => safe(date),
                "{time}" => safe(time),
                other => safe(other),
            };
            out.push_str(&value);
            rest = &after[end..];
        }
        out.push_str(rest);
        self.directory.join(file_name(&safe(&out)))
    }
}

/// `text` with what could leave a folder, or that a system refuses in a name, replaced by `_`:
/// path separators, `:` and the other characters Windows refuses, and control characters.
fn safe(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// Names Windows keeps for devices, whatever their extension.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A name already made `safe`, as one file of a folder on every system: never `.` or `..`, no
/// trailing dot or space (Windows drops them), no device name, never empty.
fn file_name(name: &str) -> String {
    let trimmed = name.trim_end_matches(['.', ' ']);
    let stem = trimmed.split('.').next().unwrap_or_default();
    if trimmed.trim().is_empty() || RESERVED.contains(&stem.trim().to_ascii_uppercase().as_str()) {
        format!("_{trimmed}_")
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(pattern: &str) -> SessionLog {
        SessionLog {
            directory: PathBuf::from("logs"),
            file_name: pattern.into(),
            format: LogFormat::Text,
        }
    }

    #[test]
    fn a_file_is_named_from_the_pattern() {
        assert_eq!(
            log("{name}_{date}_{time}.log").file("Web 1", "10.0.0.1", "2026-12-03", "14-05-09"),
            Path::new("logs").join("Web 1_2026-12-03_14-05-09.log")
        );
        assert_eq!(
            log("{host}.txt").file("x", "fe80::1", "d", "t"),
            Path::new("logs").join("fe80__1.txt")
        );
    }

    #[test]
    fn no_name_leaves_the_directory() {
        for (name, pattern) in [
            ("../x", "{name}.log"),
            ("..", "{name}"),
            ("a/../../b", "{name}.log"),
            ("..\\..\\windows\\x", "{name}.log"),
            ("C:\\x", "{name}.log"),
            ("/etc/passwd", "{name}"),
            ("", "{name}"),
            (".", "{name}"),
            ("CON", "{name}.log"),
            ("nul", "{name}"),
            ("x\n", "{name}"),
        ] {
            let file = log(pattern).file(name, "h", "d", "t");
            assert_eq!(
                file.parent(),
                Some(Path::new("logs")),
                "{name:?} -> {file:?}"
            );
            let only = file.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                only != "." && only != ".." && !only.is_empty(),
                "{name:?} -> {only:?}"
            );
            assert!(
                !RESERVED.contains(
                    &only
                        .split('.')
                        .next()
                        .unwrap()
                        .to_ascii_uppercase()
                        .as_str()
                ),
                "{name:?} -> {only:?}"
            );
        }
    }

    #[test]
    fn a_pattern_is_checked() {
        let with = |file_name: &str| SessionLogSettings {
            file_name: file_name.into(),
            ..SessionLogSettings::default()
        };
        assert_eq!(SessionLogSettings::default().file_name_problem(), None);
        assert_eq!(with("{host}-{date}.txt").file_name_problem(), None);
        for bad in ["", "logs/{name}", "..\\{name}", "{user}", "{name", "a\tb"] {
            assert!(with(bad).file_name_problem().is_some(), "{bad:?}");
        }
        let at = |directory: &str| SessionLogSettings {
            directory: directory.into(),
            ..SessionLogSettings::default()
        };
        assert_eq!(at("").directory_problem(), None);
        assert!(at("logs").directory_problem().is_some());
        let absolute = std::env::temp_dir().display().to_string();
        assert_eq!(at(&absolute).directory_problem(), None);
        assert_eq!(
            at("").directory_in(Path::new("p")),
            Path::new("p").join("ssh/logs")
        );
    }
}
