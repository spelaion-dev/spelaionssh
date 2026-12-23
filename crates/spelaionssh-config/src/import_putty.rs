//! Import from PuTTY's saved sessions (CONN-7, SSH-70): each session becomes a personal server,
//! each SSH jump server or proxy a network profile shared by the sessions that went the same
//! way, and the report says the rest, session by session: nothing is dropped silently.
//!
//! PuTTY keeps a session as named values, the same on every system: on Windows the values of
//! a registry key under `HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions`, which a
//! registry export (`.reg`) holds as text; elsewhere a file of `name=value` lines in
//! `~/.putty/sessions`. A session's name is escaped in both as PuTTY escapes it (`%20` for a
//! space). The values' names and meanings are PuTTY's own (its `settings.c` and `conf.h`).
//!
//! What is never imported, and why the report says so:
//! - a session reached through a proxy the app cannot take (Telnet, a local command, an SSH
//!   proxy that runs a command or a subsystem): reaching it directly would go around
//!   the way its session says to reach it, so it is not imported at all; the same when it is
//!   the proxy of a saved session it jumps through, when that session is not an SSH one, or
//!   when the jumps go round in a circle;
//! - a command the session runs on the server instead of a shell, and the local command of a
//!   proxy: an imported file never chooses something to run;
//! - a stored proxy password: the server's profile asks for it the first time, and the
//!   keychain can keep it then (a SOCKS4 proxy has none to ask);
//! - PuTTY's window, terminal and keyboard settings: the app's own apply.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use crate::folder::invalid_id;
use crate::import::{
    ConnectionImport, DEFAULT_USER, ForwardProblem, ImportNote, ImportedProfile, ImportedServer,
    NoteReason, ProxyProblem, PuttySetting, file_name, literal, literal_name, note, profile_name,
};
use crate::import_openssh::MAX_JUMPS;
use crate::model::{
    ForwardEntry, ForwardKind, PasswordRef, Protocol, SCHEMA_VERSION, ServerFile, SessionSection,
    TerminalSection,
};
use crate::profiles::{ProfileFile, ProfileHop, ProfileProxy, ProfileProxyKind};
use crate::{AuthMethod, ConnectionId};

/// Where PuTTY keeps its saved sessions on Windows, under `HKEY_CURRENT_USER`.
pub const PUTTY_REGISTRY_KEY: &str = r"Software\SimonTatham\PuTTY\Sessions";

/// The session PuTTY keeps its defaults in: not a server.
const DEFAULT_SETTINGS: &str = "Default Settings";

/// One saved session of PuTTY, as PuTTY keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuttySession {
    /// Its name, unescaped (`web 1`).
    pub name: String,
    /// The line of the source it starts on, when the source has lines (a `.reg` export).
    pub line: Option<usize>,
    /// Its values by PuTTY's names (`HostName`, `PortNumber`): numbers as decimal text.
    pub values: BTreeMap<String, PuttyValue>,
}

/// A value of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PuttyValue {
    Text(String),
    Number(u32),
    /// A value of another type of the registry (binary, several strings…), which PuTTY does
    /// not write: kept only to be reported.
    Other,
}

impl PuttySession {
    fn text(&self, key: &str) -> Option<&str> {
        match self.values.get(key)? {
            PuttyValue::Text(text) => Some(text.as_str()),
            PuttyValue::Number(_) | PuttyValue::Other => None,
        }
    }

    /// A text that says something: `None` when absent or empty.
    fn said(&self, key: &str) -> Option<&str> {
        self.text(key).filter(|text| !text.trim().is_empty())
    }

    fn number(&self, key: &str) -> Option<u32> {
        match self.values.get(key)? {
            PuttyValue::Number(number) => Some(*number),
            // A file of `~/.putty/sessions` writes numbers as text.
            PuttyValue::Text(text) => text.trim().parse().ok(),
            PuttyValue::Other => None,
        }
    }

    fn number_or(&self, key: &str, default: u32) -> u32 {
        self.number(key).unwrap_or(default)
    }
}

/// Why PuTTY's sessions could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PuttySessionsError {
    #[error(
        "it is not a registry export: it does not start with \"Windows Registry Editor Version \
         5.00\" or \"REGEDIT4\""
    )]
    NotARegistryExport,
    #[error("line {line}: {problem}")]
    RegistryExport {
        line: usize,
        problem: RegistryExportProblem,
    },
    /// What the system said, in its own words.
    #[error("{}: {message}", path.display())]
    Unreadable { path: PathBuf, message: String },
}

/// What is wrong with a line of a registry export.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryExportProblem {
    #[error("it is not valid UTF-16 text")]
    NotUtf16,
    #[error("`{line}` is not a key: it does not end in `]`")]
    KeyNotClosed { line: String },
    #[error("it is not a value: `\"name\"=value`")]
    NotAValue,
    #[error("the value of `{name}` is a string with no end")]
    StringNotEnded { name: String },
    #[error("the value of `{name}` is not a dword")]
    NotADword { name: String },
}

/// Text from the bytes of a registry export: UTF-16 with its byte order mark, as the registry
/// editor writes one, or UTF-8 (with or without its mark), as an older one or a person does.
fn reg_text(bytes: &[u8]) -> Result<String, PuttySessionsError> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], *pair.get(1).unwrap_or(&0)]))
            .collect();
        return String::from_utf16(&units).map_err(|_| PuttySessionsError::RegistryExport {
            line: 1,
            problem: RegistryExportProblem::NotUtf16,
        });
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    // An export from `REGEDIT4` is in the system's code page: what is not UTF-8 in it is
    // shown as `�`, and says so in the name it is part of.
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// A session's name as PuTTY escapes it in the registry and in a file's name: `%XX` is the
/// byte `XX`.
fn unescape_name(escaped: &str) -> String {
    let bytes = escaped.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2]))
        {
            out.push(high << 4 | low);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    char::from(byte)
        .to_digit(16)
        .and_then(|digit| u8::try_from(digit).ok())
}

/// A registry export's string, between its quotes: `\\` is `\` and `\"` is `"`.
fn reg_string(quoted: &str) -> Option<String> {
    let inner = quoted.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.push(chars.next()?);
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// Where a value's name ends in `"name"=…`: the quote that closes it.
fn name_end(line: &str) -> Option<usize> {
    let mut escaped = false;
    for (index, c) in line.char_indices().skip(1) {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => return Some(index),
            _ => escaped = false,
        }
    }
    None
}

/// Reads PuTTY's saved sessions out of a registry export (`.reg`) of the registry editor:
/// every key under `…\SimonTatham\PuTTY\Sessions\` is a session, with its values. What else
/// the export holds is said in `notes`, never read.
pub fn putty_sessions_from_reg(
    bytes: &[u8],
    notes: &mut Vec<ImportNote>,
) -> Result<Vec<PuttySession>, PuttySessionsError> {
    let text = reg_text(bytes)?;
    // A value may go on over several lines, each ending in `\`.
    let mut lines: Vec<(usize, String)> = Vec::new();
    let mut pending: Option<(usize, String)> = None;
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let line = raw.trim_end_matches('\r');
        let (start, mut joined) = match pending.take() {
            Some((start, so_far)) => (start, so_far + line.trim_start()),
            None => (number, line.to_owned()),
        };
        if joined.ends_with('\\') && !joined.trim_start().starts_with('[') {
            joined.pop();
            pending = Some((start, joined));
            continue;
        }
        lines.push((start, joined));
    }
    if let Some(left) = pending {
        lines.push(left);
    }

    let mut lines = lines
        .into_iter()
        .filter(|(_, line)| !line.trim().is_empty());
    match lines.next() {
        Some((_, first))
            if first.trim() == "Windows Registry Editor Version 5.00"
                || first.trim() == "REGEDIT4" => {}
        _ => return Err(PuttySessionsError::NotARegistryExport),
    }

    let mut sessions: Vec<PuttySession> = Vec::new();
    // `None` while in a key that is not a session: its values are not read.
    let mut current: Option<PuttySession> = None;
    for (number, line) in lines {
        let line = line.trim();
        if line.starts_with(';') {
            continue;
        }
        if let Some(key) = line.strip_prefix('[') {
            if let Some(session) = current.take() {
                sessions.push(session);
            }
            let Some(key) = key.strip_suffix(']') else {
                return Err(PuttySessionsError::RegistryExport {
                    line: number,
                    problem: RegistryExportProblem::KeyNotClosed {
                        line: line.to_string(),
                    },
                });
            };
            if key.starts_with('-') {
                notes.push(note(
                    Some(number),
                    None,
                    NoteReason::DeletesKey {
                        key: key.to_owned(),
                    },
                ));
                continue;
            }
            let lower = key.to_ascii_lowercase();
            let marker = r"\simontatham\putty\sessions\";
            match lower.find(marker) {
                Some(at) if !key[at + marker.len()..].contains('\\') => {
                    current = Some(PuttySession {
                        name: unescape_name(&key[at + marker.len()..]),
                        line: Some(number),
                        values: BTreeMap::new(),
                    });
                }
                Some(_) => notes.push(note(
                    Some(number),
                    None,
                    NoteReason::InsideSession {
                        key: key.to_owned(),
                    },
                )),
                None if lower.ends_with(r"\simontatham\putty\sessions")
                    || lower.ends_with(r"\simontatham\putty")
                    || lower.ends_with(r"\simontatham") => {}
                None => notes.push(note(
                    Some(number),
                    None,
                    NoteReason::NotASession {
                        key: key.to_owned(),
                    },
                )),
            }
            continue;
        }
        let Some(session) = current.as_mut() else {
            continue;
        };
        if line.starts_with('@') {
            // A key's default value, which PuTTY neither writes nor reads.
            continue;
        }
        let parsed = name_end(line)
            .filter(|_| line.starts_with('"'))
            .and_then(|end| {
                let name = reg_string(&line[..=end])?;
                let value = line[end + 1..].trim_start().strip_prefix('=')?.trim();
                Some((name, value))
            });
        let Some((name, value)) = parsed else {
            return Err(PuttySessionsError::RegistryExport {
                line: number,
                problem: RegistryExportProblem::NotAValue,
            });
        };
        let value = if value.starts_with('"') {
            match reg_string(value) {
                Some(text) => PuttyValue::Text(text),
                None => {
                    return Err(PuttySessionsError::RegistryExport {
                        line: number,
                        problem: RegistryExportProblem::StringNotEnded { name },
                    });
                }
            }
        } else if let Some(digits) = value.strip_prefix("dword:") {
            match u32::from_str_radix(digits.trim(), 16) {
                Ok(number) => PuttyValue::Number(number),
                Err(_) => {
                    return Err(PuttySessionsError::RegistryExport {
                        line: number,
                        problem: RegistryExportProblem::NotADword { name },
                    });
                }
            }
        } else if value == "-" {
            // A deleted value.
            continue;
        } else {
            PuttyValue::Other
        };
        session.values.insert(name, value);
    }
    if let Some(session) = current {
        sessions.push(session);
    }
    Ok(sessions)
}

/// Reads PuTTY's saved sessions out of its folder of sessions on Linux and macOS
/// (`~/.putty/sessions`): each file is a session, named as PuTTY escapes it, with a value on
/// each `name=value` line.
pub fn putty_sessions_from_dir(dir: &Path) -> Result<Vec<PuttySession>, PuttySessionsError> {
    let unreadable = |path: &Path, error: std::io::Error| PuttySessionsError::Unreadable {
        path: path.to_path_buf(),
        message: error.to_string(),
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|error| unreadable(dir, error))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    let mut sessions = Vec::new();
    for file in files {
        let Some(escaped) = file.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let bytes = std::fs::read(&file).map_err(|error| unreadable(&file, error))?;
        let text = String::from_utf8_lossy(&bytes);
        let mut values = BTreeMap::new();
        for line in text.lines() {
            if let Some((name, value)) = line.split_once('=') {
                values.insert(
                    name.to_owned(),
                    PuttyValue::Text(value.trim_end_matches('\r').to_owned()),
                );
            }
        }
        sessions.push(PuttySession {
            name: unescape_name(escaped),
            line: None,
            values,
        });
    }
    Ok(sessions)
}

/// The values of a session that this import reads. Any other value is PuTTY's own (its window,
/// terminal and keyboard), or one of `REPORTED`.
const IMPORTED: [&str; 27] = [
    "HostName",
    "PortNumber",
    "Protocol",
    "UserName",
    "PublicKeyFile",
    "DetachedCertificate",
    "TryAgent",
    "AuthKI",
    "AgentFwd",
    "X11Forward",
    "TerminalType",
    "PingInterval",
    "PingIntervalSecs",
    "PortForwardings",
    "LogType",
    "LogFileName",
    "ProxyMethod",
    "ProxyType",
    "ProxySOCKSVersion",
    "ProxyHost",
    "ProxyPort",
    "ProxyUsername",
    "ProxyPassword",
    "ProxyDNS",
    "ProxyTelnetCommand",
    "Environment",
    "LineCodePage",
];

/// Values about the connection that are not imported, each said when it is not PuTTY's
/// default (`None` is an empty text).
const REPORTED: [(&str, Option<u32>, PuttySetting); 12] = [
    ("RemoteCommand", None, PuttySetting::RemoteCommand),
    ("Compression", Some(0), PuttySetting::Compression),
    ("TCPKeepalives", Some(0), PuttySetting::TcpKeepalives),
    ("LocalUserName", None, PuttySetting::LocalUserName),
    (
        "UserNameFromEnvironment",
        Some(0),
        PuttySetting::UserNameFromEnvironment,
    ),
    ("SSHManualHostKeys", None, PuttySetting::ManualHostKeys),
    ("ProxyExcludeList", None, PuttySetting::ProxyExcludeList),
    ("ProxyLocalhost", Some(0), PuttySetting::ProxyLocalhost),
    ("SshNoShell", Some(0), PuttySetting::NoShell),
    ("NoPTY", Some(0), PuttySetting::NoPty),
    ("AuthGSSAPI", Some(1), PuttySetting::Gssapi),
    ("SshProt", Some(3), PuttySetting::SshVersion),
];

/// What a proxy method of PuTTY is, as stored (`ProxyMethod`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProxyMethod {
    None,
    Socks4,
    Socks5,
    Http,
    Telnet,
    Local,
    SshJump,
    SshExec,
    SshSubsystem,
    Unknown(u32),
}

impl ProxyMethod {
    fn of(session: &PuttySession) -> Self {
        match session.number("ProxyMethod") {
            Some(0) => Self::None,
            Some(1) => Self::Socks4,
            Some(2) => Self::Socks5,
            Some(3) => Self::Http,
            Some(4) => Self::Telnet,
            Some(5) => Self::Local,
            Some(6) => Self::SshJump,
            Some(7) => Self::SshExec,
            Some(8) => Self::SshSubsystem,
            Some(other) => Self::Unknown(other),
            // Before PuTTY 0.58 the type was `ProxyType`, in another order, with SOCKS's
            // version apart.
            None => match session.number_or("ProxyType", 0) {
                0 => Self::None,
                1 => Self::Http,
                3 => Self::Telnet,
                4 => Self::Local,
                _ if session.number_or("ProxySOCKSVersion", 5) == 4 => Self::Socks4,
                _ => Self::Socks5,
            },
        }
    }
}

/// Whether PuTTY looked up `host` on this computer and gave the session's proxy its address
/// (`ProxyDNS`, "Do DNS name lookup at proxy end"): 0 is No, 2 is Yes, and 1 is Auto, the
/// default, which is No for SOCKS4 alone (PuTTY's manual, "Name resolution when using a
/// proxy"; the numbers, its `conf.h` and `conf-enums.h`). An address needs no looking up.
fn proxied_name_looked_up_here(session: &PuttySession, host: &str) -> bool {
    let method = ProxyMethod::of(session);
    let here = match session.number("ProxyDNS") {
        Some(0) => true,
        Some(2) => false,
        _ => method == ProxyMethod::Socks4,
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    here && method != ProxyMethod::None && bare.parse::<IpAddr>().is_err()
}

/// How PuTTY writes SSH as a session's protocol.
const SSH: &str = "ssh";

/// The protocol of a session as PuTTY writes it: SSH when it says none.
fn protocol_of(session: &PuttySession) -> &str {
    session.text("Protocol").unwrap_or(SSH)
}

/// A port of a session: `None` for 0 or one out of range.
fn port_of(number: u32) -> Option<u16> {
    u16::try_from(number).ok().filter(|port| *port > 0)
}

/// `user@host` in a session's host name, which PuTTY takes as both.
fn split_user(host: &str) -> (Option<&str>, &str) {
    match host.rsplit_once('@') {
        Some((user, host)) if !user.is_empty() && !host.is_empty() => (Some(user), host),
        _ => (None, host),
    }
}

/// The ways a server or hop tries, in PuTTY's order: the agent (unless the session says not
/// to), its key, the questions the server asks (unless it says not to), then a password.
fn auth_of(session: &PuttySession, has_key: bool) -> Vec<AuthMethod> {
    let mut methods = Vec::new();
    if session.number_or("TryAgent", 1) != 0 {
        methods.push(AuthMethod::Agent);
    }
    if has_key {
        methods.push(AuthMethod::Key);
    }
    if session.number_or("AuthKI", 1) != 0 {
        methods.push(AuthMethod::KeyboardInteractive);
    }
    methods.push(AuthMethod::Password);
    methods
}

/// One forward of `PortForwardings`, PuTTY's `L8080=db:5432`, `R2222=localhost:22` or `D1080`,
/// each maybe with `4` or `6` before it and a listening address before its port.
fn forward_of(key: &str, value: &str) -> Result<ForwardEntry, ForwardProblem> {
    let key = key.trim_start_matches(['4', '6']);
    let mut chars = key.chars();
    let kind = match chars.next() {
        Some('L') => ForwardKind::Local,
        Some('R') => ForwardKind::Remote,
        Some('D') => ForwardKind::Dynamic,
        _ => return Err(ForwardProblem::NotAForward),
    };
    let listen = chars.as_str();
    let port_text = match listen.rsplit_once(':') {
        Some((address, port)) => {
            let address = address.trim_start_matches('[').trim_end_matches(']');
            if !matches!(address, "" | "localhost" | "127.0.0.1" | "::1") {
                return Err(ForwardProblem::ListensOn {
                    address: address.to_owned(),
                });
            }
            port
        }
        None => listen,
    };
    let port: u16 = port_text.parse().map_err(|_| ForwardProblem::NotAPort {
        port: port_text.to_owned(),
    })?;
    let destination = match kind {
        ForwardKind::Dynamic => None,
        ForwardKind::Local | ForwardKind::Remote => {
            let (host, to_port) =
                value
                    .rsplit_once(':')
                    .ok_or_else(|| ForwardProblem::NotHostPort {
                        destination: value.to_owned(),
                    })?;
            let to_port: u16 = to_port
                .parse()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| ForwardProblem::NotAPort {
                    port: to_port.to_owned(),
                })?;
            let host = host.trim_start_matches('[').trim_end_matches(']');
            if host.is_empty() {
                return Err(ForwardProblem::NoHost {
                    destination: value.to_owned(),
                });
            }
            Some((host.to_owned(), to_port))
        }
    };
    let (to_host, to_port) = match destination {
        Some((host, port)) => (Some(host), Some(port)),
        None => (None, None),
    };
    Ok(ForwardEntry {
        kind,
        port,
        to_host,
        to_port,
        // PuTTY starts a session's forwards with the session.
        with_session: Some(true),
    })
}

/// The entries of one of PuTTY's lists of `key=value,…` (`PortForwardings`, `Environment`),
/// where `\` makes the next character plain.
fn map_entries(text: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    let mut key = String::new();
    let mut value = String::new();
    let mut in_value = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    if in_value { &mut value } else { &mut key }.push(next);
                }
            }
            '=' if !in_value => in_value = true,
            ',' => {
                entries.push((std::mem::take(&mut key), std::mem::take(&mut value)));
                in_value = false;
            }
            _ => {
                if in_value { &mut value } else { &mut key }.push(c);
            }
        }
    }
    if !key.is_empty() || !value.is_empty() {
        entries.push((key, value));
    }
    entries
}

/// The whole way to a session: what its proxy says, and what the proxy of each saved session it
/// jumps through says in turn.
struct Way {
    profile: ProfileFile,
    /// What the profile is named after.
    label: String,
    /// What of the way the profile leaves out, for the report of the session.
    left_out: Vec<NoteReason>,
}

/// The session that says how to reach the SSH proxy `host`, and whether it is that proxy. PuTTY
/// takes a saved session of that name, whole, with its own proxy; for any other host, its
/// default settings, whose proxy it keeps too (`sshproxy.c`). The registry finds a key whatever
/// its case; a file of `~/.putty/sessions` is found by its exact name.
fn session_of_proxy<'a>(
    sessions: &'a [PuttySession],
    host: &str,
) -> Option<(&'a PuttySession, bool)> {
    let named = |name: &str| {
        let exact = sessions.iter().find(|other| other.name == name);
        exact.or_else(|| {
            sessions
                .iter()
                .find(|other| other.line.is_some() && other.name.eq_ignore_ascii_case(name))
        })
    };
    named(host)
        .map(|saved| (saved, true))
        .or_else(|| named(DEFAULT_SETTINGS).map(|defaults| (defaults, false)))
}

/// The way to `session`: `None` when it has no proxy, and `Err` with why when the whole of it
/// cannot be one network profile. Each jump is followed through its own session, so the way is
/// never shorter than PuTTY's.
fn way_of(session: &PuttySession, sessions: &[PuttySession]) -> Result<Option<Way>, NoteReason> {
    // From the one that reaches the server outwards: a profile has them the other way round.
    let mut hops: Vec<ProfileHop> = Vec::new();
    let mut label: Option<String> = None;
    let mut left_out: Vec<NoteReason> = Vec::new();
    let mut seen: Vec<&str> = vec![session.name.as_str()];
    let mut current = session;
    let proxy = loop {
        let refused = |problem: ProxyProblem| {
            if current.name == session.name {
                NoteReason::Proxy { problem }
            } else {
                NoteReason::JumpSession {
                    session: current.name.clone(),
                    problem,
                }
            }
        };
        let mut leave_out = |reason: NoteReason| {
            if !left_out.contains(&reason) {
                left_out.push(reason);
            }
        };
        let method = ProxyMethod::of(current);
        let host = current.said("ProxyHost").map(str::trim);
        let port = current.number("ProxyPort").and_then(port_of);
        let user = current.said("ProxyUsername");
        let stored_password = current.said("ProxyPassword").is_some();
        let kind = match method {
            ProxyMethod::None => break None,
            ProxyMethod::Telnet => return Err(refused(ProxyProblem::Telnet)),
            ProxyMethod::Local => {
                return Err(refused(ProxyProblem::LocalCommand {
                    command: current
                        .said("ProxyTelnetCommand")
                        .unwrap_or_default()
                        .to_owned(),
                }));
            }
            ProxyMethod::SshExec | ProxyMethod::SshSubsystem => {
                return Err(refused(ProxyProblem::SshCommand));
            }
            ProxyMethod::Unknown(number) => {
                return Err(refused(ProxyProblem::UnknownMethod { number }));
            }
            ProxyMethod::Socks4 => ProfileProxyKind::Socks4,
            ProxyMethod::Socks5 => ProfileProxyKind::Socks5,
            ProxyMethod::Http => ProfileProxyKind::Http,
            ProxyMethod::SshJump => {
                let host = host.ok_or_else(|| refused(ProxyProblem::SshProxyNoHost))?;
                if hops.len() >= MAX_JUMPS {
                    return Err(NoteReason::Proxy {
                        problem: ProxyProblem::TooManyJumps { most: MAX_JUMPS },
                    });
                }
                if stored_password {
                    leave_out(NoteReason::SshProxyPassword);
                }
                label.get_or_insert_with(|| file_name(host));
                let next = session_of_proxy(sessions, host);
                hops.push(match next {
                    Some((saved, true)) => {
                        let protocol = protocol_of(saved);
                        if protocol != SSH {
                            return Err(refused(ProxyProblem::SessionNotSsh {
                                session: saved.name.clone(),
                                protocol: protocol.to_owned(),
                            }));
                        }
                        let saved_host =
                            saved.said("HostName").map(str::trim).ok_or_else(|| {
                                refused(ProxyProblem::SessionNoHost {
                                    session: host.to_owned(),
                                })
                            })?;
                        let (in_host, saved_host) = split_user(saved_host);
                        let key = saved.said("PublicKeyFile").map(str::trim);
                        ProfileHop {
                            host: literal(saved_host),
                            port: saved
                                .number("PortNumber")
                                .and_then(port_of)
                                .filter(|port| *port != 22),
                            user: user
                                .or(saved.said("UserName"))
                                .or(in_host)
                                .map(literal)
                                .unwrap_or_else(|| DEFAULT_USER.to_owned()),
                            auth: auth_of(saved, key.is_some()),
                            identity_file: key.map(literal),
                            password: None,
                            command: None,
                        }
                    }
                    Some((_, false)) | None => {
                        let (in_host, host) = split_user(host);
                        ProfileHop {
                            host: literal(host),
                            port: port.filter(|port| *port != 22),
                            user: user
                                .or(in_host)
                                .map(literal)
                                .unwrap_or_else(|| DEFAULT_USER.to_owned()),
                            auth: auth_of(current, false),
                            identity_file: None,
                            password: None,
                            command: None,
                        }
                    }
                });
                let Some((next, _)) = next else {
                    break None;
                };
                if seen.contains(&next.name.as_str()) {
                    return Err(NoteReason::Proxy {
                        problem: ProxyProblem::Circle {
                            session: next.name.clone(),
                        },
                    });
                }
                seen.push(next.name.as_str());
                current = next;
                continue;
            }
        };
        let host = host.ok_or_else(|| refused(ProxyProblem::NoHost))?;
        let (default_port, kind_name) = match kind {
            ProfileProxyKind::Http => (80, "http"),
            ProfileProxyKind::Socks4 => (1080, "socks4"),
            ProfileProxyKind::Socks5 => (1080, "socks"),
        };
        let password = match kind {
            ProfileProxyKind::Socks4 => {
                if stored_password {
                    leave_out(NoteReason::Socks4ProxyPassword);
                }
                None
            }
            ProfileProxyKind::Socks5 | ProfileProxyKind::Http => {
                (stored_password && user.is_some()).then(|| {
                    leave_out(NoteReason::ProxyPassword);
                    PasswordRef::new("keychain")
                })
            }
        };
        label.get_or_insert_with(|| format!("{kind_name}-{}", file_name(host)));
        break Some(ProfileProxy {
            kind,
            host: literal(host),
            port: port.unwrap_or(default_port),
            user: user.map(literal),
            password,
        });
    };
    hops.reverse();
    Ok(label.map(|label| Way {
        profile: ProfileFile {
            schema_version: SCHEMA_VERSION,
            keepalive_interval: None,
            keepalive_count: None,
            connect_timeout: None,
            proxy,
            ssm: None,
            kubernetes: None,
            hops,
        },
        label,
        left_out,
    }))
}

/// Reads PuTTY's saved sessions and says what they give: a server under `folder` (an id folder
/// of `servers/`, such as `putty`) for each session, a network profile under `folder` of
/// `tunnels/` for each different SSH proxy or proxy, and the report. Nothing is written.
pub fn import_putty(sessions: &[PuttySession], folder: &str) -> ConnectionImport {
    let mut notes: Vec<ImportNote> = Vec::new();
    let mut servers: Vec<ImportedServer> = Vec::new();
    let mut profiles: Vec<ImportedProfile> = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    for session in sessions {
        let line = session.line;
        let name = session.name.as_str();
        let say = |notes: &mut Vec<ImportNote>, reason: NoteReason| {
            notes.push(note(line, Some(name), reason));
        };
        if name == DEFAULT_SETTINGS {
            say(&mut notes, NoteReason::DefaultSettings);
            continue;
        }
        let protocol = match protocol_of(session) {
            SSH => Protocol::Ssh,
            "telnet" => Protocol::Telnet,
            other => {
                say(
                    &mut notes,
                    NoteReason::OtherProtocol {
                        protocol: other.to_owned(),
                    },
                );
                continue;
            }
        };
        let Some(written_host) = session.said("HostName").map(str::trim) else {
            say(&mut notes, NoteReason::NoHost);
            continue;
        };
        let id_name = file_name(name);
        let id = format!("{folder}/{id_name}");
        if let Some(problem) = invalid_id(&id) {
            say(&mut notes, NoteReason::InvalidId { id, problem });
            continue;
        }
        if ids.contains(&id.to_ascii_lowercase()) {
            say(&mut notes, NoteReason::SessionIdTaken { id });
            continue;
        }
        let route = match way_of(session, sessions) {
            Err(reason) => {
                say(&mut notes, reason);
                continue;
            }
            Ok(None) => None,
            Ok(Some(way)) => {
                for reason in way.left_out {
                    say(&mut notes, reason);
                }
                Some(profile_name(
                    &mut profiles,
                    &format!("{folder}/via-{}", way.label),
                    way.profile,
                ))
            }
        };
        ids.push(id.to_ascii_lowercase());
        if id_name != name {
            say(&mut notes, NoteReason::Renamed { id: id.clone() });
        }

        let (in_host, host) = split_user(written_host);
        let mut server = ServerFile::new(literal(host));
        server.name = Some(literal_name(name));
        server.tunnel = route;
        let default_port = match protocol {
            Protocol::Telnet => 23,
            Protocol::Ssh | Protocol::Local => 22,
        };
        server.port = session
            .number("PortNumber")
            .and_then(port_of)
            .filter(|port| *port != default_port);
        if protocol == Protocol::Telnet {
            server.protocol = Some(Protocol::Telnet);
            if session.said("UserName").is_some() || in_host.is_some() {
                say(&mut notes, NoteReason::TelnetUser);
            }
        } else {
            let key = session.said("PublicKeyFile").map(str::trim);
            server.user = Some(
                session
                    .said("UserName")
                    .or(in_host)
                    .map(literal)
                    .unwrap_or_else(|| DEFAULT_USER.to_owned()),
            );
            server.auth = Some(auth_of(session, key.is_some()));
            // A `.ppk` key is read as it is.
            server.identity_file = key.map(literal);
            // The certificate's field takes no variables: written as it is.
            server.certificate = session
                .said("DetachedCertificate")
                .map(|path| path.trim().to_owned());
        }

        // PuTTY's keep-alive: whole minutes in old sessions, seconds in new ones.
        let seconds = session
            .number("PingIntervalSecs")
            .filter(|seconds| *seconds > 0)
            .or_else(|| session.number("PingInterval").map(|minutes| minutes * 60));
        if protocol == Protocol::Ssh {
            server.keepalive_interval = seconds;
        }

        let terminal = TerminalSection {
            // PuTTY's own default says nothing of the person's: the app's applies.
            term_type: session
                .said("TerminalType")
                .filter(|term| *term != "xterm")
                .map(literal),
            ..TerminalSection::default()
        };
        if let Some(page) = session.said("LineCodePage")
            && !page.to_ascii_lowercase().starts_with("utf-8")
        {
            say(
                &mut notes,
                NoteReason::CodePage {
                    page: page.to_owned(),
                },
            );
        }
        server.terminal = (terminal != TerminalSection::default()).then_some(terminal);

        let mut session_section = SessionSection::default();
        if protocol == Protocol::Ssh {
            session_section.agent_forwarding =
                (session.number_or("AgentFwd", 0) != 0).then_some(true);
            session_section.x11 = (session.number_or("X11Forward", 0) != 0).then_some(true);
            let mut env = indexmap::IndexMap::new();
            for (key, value) in session
                .said("Environment")
                .map(map_entries)
                .unwrap_or_default()
            {
                if key.is_empty() {
                    continue;
                }
                // Variables are replaced in a value, never in its name.
                env.insert(key, literal(&value));
            }
            session_section.env = (!env.is_empty()).then_some(env);
        }
        let log_type = session.number_or("LogType", 0);
        if log_type != 0 {
            session_section.log = Some(true);
            let file = session.said("LogFileName").unwrap_or("putty.log");
            say(
                &mut notes,
                NoteReason::SessionLog {
                    file: file.to_owned(),
                },
            );
            if log_type != 1 {
                say(&mut notes, NoteReason::PacketLog);
            }
        }
        server.session = (session_section != SessionSection::default()).then_some(session_section);

        if let Some(list) = session.said("PortForwardings") {
            let mut forwards = Vec::new();
            for (key, value) in map_entries(list) {
                if protocol != Protocol::Ssh {
                    break;
                }
                match forward_of(&key, &value) {
                    Ok(forward) => forwards.push(forward),
                    Err(problem) => say(
                        &mut notes,
                        NoteReason::Forward {
                            key: key.clone(),
                            value: value.clone(),
                            problem,
                        },
                    ),
                }
            }
            server.forwards = (!forwards.is_empty()).then_some(forwards);
        }

        for (key, default, setting) in REPORTED {
            let differs = match default {
                None => session.said(key).is_some(),
                Some(default) => session.number(key).is_some_and(|value| value != default),
            };
            if differs {
                say(&mut notes, NoteReason::Setting { setting });
            }
        }
        if proxied_name_looked_up_here(session, host) {
            say(
                &mut notes,
                NoteReason::Setting {
                    setting: PuttySetting::ProxyDns,
                },
            );
        }
        let others = session
            .values
            .keys()
            .filter(|key| {
                !IMPORTED.contains(&key.as_str())
                    && !REPORTED.iter().any(|(reported, _, _)| reported == key)
            })
            .count();
        if others > 0 {
            say(&mut notes, NoteReason::OtherSettings { count: others });
        }

        servers.push(ImportedServer {
            id: ConnectionId::new(id),
            alias: name.to_owned(),
            line,
            server,
        });
    }
    ConnectionImport {
        servers,
        profiles,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unescaped_as_putty_escapes_them() {
        assert_eq!(unescape_name("web%201"), "web 1");
        assert_eq!(unescape_name("a%2Fb%25"), "a/b%");
        assert_eq!(unescape_name("50%"), "50%");
        assert_eq!(unescape_name("x%zz"), "x%zz");
    }

    #[test]
    fn lists_keep_what_a_backslash_makes_plain() {
        assert_eq!(
            map_entries(r"L8080=db:5432,D1080=,R2222=a\,b:22"),
            vec![
                ("L8080".to_owned(), "db:5432".to_owned()),
                ("D1080".to_owned(), String::new()),
                ("R2222".to_owned(), "a,b:22".to_owned()),
            ]
        );
    }

    #[test]
    fn forwards_listen_only_on_this_machine() {
        let local = forward_of("4L127.0.0.1:8080", "db:5432").expect("local");
        assert_eq!(local.kind, ForwardKind::Local);
        assert_eq!((local.port, local.to_port), (8080, Some(5432)));
        assert_eq!(local.to_host.as_deref(), Some("db"));
        assert!(forward_of("L0.0.0.0:8080", "db:5432").is_err());
        let dynamic = forward_of("D1080", "").expect("dynamic");
        assert_eq!(dynamic.to_host, None);
        let v6 = forward_of("R9000", "[::1]:22").expect("v6");
        assert_eq!(v6.to_host.as_deref(), Some("::1"));
    }
}
