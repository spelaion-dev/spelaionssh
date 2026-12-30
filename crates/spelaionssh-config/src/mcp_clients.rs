//! Setting SpelaionSSH's MCP server up in AI clients (SSH-300, ADR-011): where each client
//! keeps its MCP servers, whether ours is there, and the change that adds it, shown before it is
//! written. The way SpelaionDB does it (its ADR-033, `mcp_clients.rs`), with less shown.
//!
//! The files are other programs', and hold other servers' tokens. So:
//!
//! - Only our own entry (`spelaionssh`) is written, and of one already there only its `command`
//!   and `args`. The file is edited as text at the places a parser finds, never written out
//!   again from what was read: its order, its layout and its comments stay byte for byte. What
//!   would be written is then read back, and must be what was there plus our entry.
//! - A file that does not parse, or that holds our entry in a way this does not write, is left
//!   alone, and the person is told.
//! - What is written is what was shown: [`client_change`] gives the change a fingerprint, and
//!   [`set_up_client`] reads the file again and refuses if either differs, once before it
//!   starts and once more right before the new file takes the old one's place. The old file is
//!   kept beside it as `<file>.spelaionssh-backup-<date>`, readable by its owner alone.
//! - The change shown has the values of our entry's `command` and `args` and no other: every
//!   other value, and every comment, reads `…`. An error names the file and a line, never what
//!   is in it.
//!
//! Only the app reaches this, when the person asks: no MCP tool and no command line does.

use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::atomic;

/// The name of our entry in every client's file.
pub const MCP_ENTRY: &str = "spelaionssh";

/// Points every client's file under this folder instead of the person's: the tests and the smoke
/// test never touch the real ones.
pub const CLIENTS_HOME_ENV: &str = "SPELAION_MCP_CLIENTS_HOME";

/// What stands for a value that is not shown.
const HIDDEN: &str = "…";

/// Unchanged lines shown around each change.
const CONTEXT: usize = 3;

/// An AI client whose configuration file the app can set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiClient {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
}

/// How a client's file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Json,
    Toml,
}

impl AiClient {
    pub const ALL: [Self; 3] = [Self::ClaudeCode, Self::ClaudeDesktop, Self::Codex];

    fn format(self) -> Format {
        match self {
            Self::ClaudeCode | Self::ClaudeDesktop => Format::Json,
            Self::Codex => Format::Toml,
        }
    }
}

impl Format {
    /// The key that holds the servers.
    fn servers(self) -> &'static str {
        match self {
            Self::Json => "mcpServers",
            Self::Toml => "mcp_servers",
        }
    }
}

/// The systems whose folders differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientSystem {
    Windows,
    MacOs,
    Linux,
}

impl ClientSystem {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Where the person's folders are, as the clients look for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientHomes {
    pub system: ClientSystem,
    pub home: PathBuf,
    /// Windows: `%APPDATA%`.
    pub app_data: Option<PathBuf>,
    /// Windows: `%LOCALAPPDATA%`, where the packaged Claude Desktop keeps its own copy.
    pub local_app_data: Option<PathBuf>,
    /// Linux: `$XDG_CONFIG_HOME`.
    pub xdg_config: Option<PathBuf>,
    /// `$CODEX_HOME`: Codex keeps `config.toml` there.
    pub codex_home: Option<PathBuf>,
    /// `$CLAUDE_CONFIG_DIR`: Claude Code keeps `.claude.json` there.
    pub claude_config_dir: Option<PathBuf>,
}

impl ClientHomes {
    /// The person's folders, or those under [`CLIENTS_HOME_ENV`] when it is set. `None` when the
    /// system does not say where the home folder is.
    pub fn of_the_person() -> Option<Self> {
        let system = ClientSystem::current();
        // A relative path would mean another folder for the client than for the app.
        let folder = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        if std::env::var_os(CLIENTS_HOME_ENV).is_some_and(|root| !root.is_empty()) {
            // One that cannot be used is no folder at all: never the real one by mistake.
            return folder(CLIENTS_HOME_ENV).map(|root| Self::under(&root, system));
        }
        Some(Self {
            system,
            home: std::env::home_dir().filter(|home| home.is_absolute())?,
            app_data: folder("APPDATA"),
            local_app_data: folder("LOCALAPPDATA"),
            xdg_config: folder("XDG_CONFIG_HOME"),
            codex_home: folder("CODEX_HOME"),
            claude_config_dir: folder("CLAUDE_CONFIG_DIR"),
        })
    }

    /// Every folder under `root`, laid out as `system` does.
    pub fn under(root: &Path, system: ClientSystem) -> Self {
        let windows = system == ClientSystem::Windows;
        Self {
            system,
            home: root.to_path_buf(),
            app_data: windows.then(|| root.join("AppData").join("Roaming")),
            local_app_data: windows.then(|| root.join("AppData").join("Local")),
            xdg_config: None,
            codex_home: None,
            claude_config_dir: None,
        }
    }

    /// The file where `client` reads the person's own MCP servers.
    ///
    /// - Claude Code: the top level of `~/.claude.json`, its "user" scope, for every project.
    /// - Claude Desktop: `claude_desktop_config.json`.
    /// - Codex: `config.toml` of `~/.codex`, which its command line, its editor extension and
    ///   the ChatGPT desktop app share.
    pub fn file_of(&self, client: AiClient) -> PathBuf {
        match client {
            AiClient::ClaudeCode => self
                .claude_config_dir
                .as_ref()
                .unwrap_or(&self.home)
                .join(".claude.json"),
            AiClient::ClaudeDesktop => self
                .claude_desktop_folder()
                .join("claude_desktop_config.json"),
            AiClient::Codex => self
                .codex_home
                .clone()
                .unwrap_or_else(|| self.home.join(".codex"))
                .join("config.toml"),
        }
    }

    fn claude_desktop_folder(&self) -> PathBuf {
        match self.system {
            ClientSystem::Windows => self.packaged_claude_desktop().unwrap_or_else(|| {
                self.app_data
                    .clone()
                    .unwrap_or_else(|| self.home.join("AppData").join("Roaming"))
                    .join("Claude")
            }),
            ClientSystem::MacOs => self
                .home
                .join("Library")
                .join("Application Support")
                .join("Claude"),
            ClientSystem::Linux => self
                .xdg_config
                .clone()
                .unwrap_or_else(|| self.home.join(".config"))
                .join("Claude"),
        }
    }

    /// The packaged (MSIX) Claude Desktop reads Windows' private copy of its folder,
    /// `Packages\Claude_<id>\LocalCache\Roaming\Claude`, and never the one in `%APPDATA%`: that
    /// folder, once that version has made it.
    fn packaged_claude_desktop(&self) -> Option<PathBuf> {
        let packages = self.local_app_data.as_ref()?.join("Packages");
        let mut found: Vec<PathBuf> = std::fs::read_dir(packages)
            .ok()?
            .filter_map(Result::ok)
            .filter(|package| {
                let name = package.file_name().to_string_lossy().to_ascii_lowercase();
                name.starts_with("claude_")
            })
            .map(|package| {
                package
                    .path()
                    .join("LocalCache")
                    .join("Roaming")
                    .join("Claude")
            })
            .filter(|folder| folder.is_dir())
            .collect();
        found.sort();
        found.into_iter().next()
    }
}

/// The path a client can start this app by, now and after a restart. `None` when there is none:
/// the app runs from a copy the system made for this once, or from the image it was downloaded in.
///
/// - An AppImage runs from a folder that is another one at every start: its own file is what
///   lasts (`$APPIMAGE`). Both variables are inherited by what an AppImage starts, so they count
///   only when `exe` is inside `$APPDIR`: another program's AppImage is never written.
/// - macOS runs an app just downloaded from a random folder (`AppTranslocation`) until it is
///   moved, and one opened in its disk image is there only until the image is ejected.
/// - Linux says ` (deleted)` after the path of a program replaced by an update while it runs:
///   the new one is at the same path.
pub fn lasting_program(
    exe: &Path,
    appimage: Option<&Path>,
    appdir: Option<&Path>,
) -> Option<String> {
    let lasting = |path: &Path| {
        (path.is_absolute() && path.is_file())
            .then(|| path.to_str().map(str::to_owned))
            .flatten()
    };
    if appdir.is_some_and(|folder| folder.is_absolute() && exe.starts_with(folder)) {
        return lasting(appimage?);
    }
    if not_moved_since_downloaded(exe) {
        return None;
    }
    lasting(exe).or_else(|| lasting(Path::new(exe.to_str()?.strip_suffix(" (deleted)")?)))
}

/// Whether macOS has `exe` only for now, by its path: in the random folder it runs a downloaded
/// app from, or in the disk image of the download. An image's volume is called as its app (a
/// second one open is `SpelaionSSH 1`): an app in a volume of any other name is on another disk,
/// and stays.
fn not_moved_since_downloaded(exe: &Path) -> bool {
    let parts: Vec<&str> = exe.iter().filter_map(|part| part.to_str()).collect();
    let in_its_image = matches!(parts.as_slice(), [_, "Volumes", volume, app, ..]
        if app.strip_suffix(".app").is_some_and(|app| is_volume_of(volume, app)));
    in_its_image || parts.contains(&"AppTranslocation")
}

/// Whether macOS calls `volume` the image of `app`: by its name, with a number when that was taken.
fn is_volume_of(volume: &str, app: &str) -> bool {
    volume.strip_prefix(app).is_some_and(|rest| {
        rest.is_empty()
            || rest.strip_prefix(' ').is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
            })
    })
}

/// What a client runs to start our server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    pub command: String,
    pub args: Vec<String>,
}

impl ServerCommand {
    /// `<program> mcp`.
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            command: program.into(),
            args: vec!["mcp".into()],
        }
    }

    fn json_args(&self) -> String {
        let args: Vec<String> = self.args.iter().map(|arg| json_string(arg)).collect();
        format!("[{}]", args.join(", "))
    }
}

/// Whether a client starts our server.
#[derive(Debug)]
pub enum ClientState {
    /// There is no file yet.
    NoFile,
    /// The file has no entry of ours.
    NotSetUp,
    /// Our entry runs this command.
    SetUp,
    /// Our entry runs another command: the app was moved, or the person wrote it.
    OtherCommand,
    /// The file cannot be read, or is not one this changes: it is left alone.
    Unreadable(ClientFileError),
}

/// What of a file this does not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientFileShape {
    /// The whole file is not an object of settings.
    NotSettings,
    /// What holds the servers is not a table of them.
    ServersNotATable,
    /// The entry under our name is not a program to start (a server reached by its address, for
    /// one): it is not ours.
    AnotherEntry,
    /// The servers are written in a way this does not add to (an inline table of TOML).
    WrittenAnotherWay,
}

/// Why a client's file was not read or written. Never holds anything of the file but where.
#[derive(Debug, thiserror::Error)]
pub enum ClientFileError {
    #[error("{} could not be read: {source}", file.display())]
    Read { file: PathBuf, source: io::Error },
    #[error("{} is not text in UTF-8, so it is not changed", file.display())]
    NotText { file: PathBuf },
    #[error("{} has a mistake at line {line}, column {column}, so it is not changed", file.display())]
    DoesNotParse {
        file: PathBuf,
        line: usize,
        column: usize,
    },
    #[error("{} is not written in a way SpelaionSSH changes", file.display())]
    Shape {
        file: PathBuf,
        shape: ClientFileShape,
    },
    #[error("{} changed since the change was shown: nothing was written", file.display())]
    Changed { file: PathBuf },
    #[error("{} could not be written: {source}", file.display())]
    Write { file: PathBuf, source: io::Error },
}

/// One line of a change, as it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeLine {
    Same(String),
    Added(String),
    Removed(String),
    /// Unchanged lines left out.
    Gap,
}

/// The change that sets one client up: what the person is shown before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientChange {
    pub client: AiClient,
    pub file: PathBuf,
    /// The file does not exist yet.
    pub creates: bool,
    /// Our entry and the lines around it, with no value that is not our entry's `command` or
    /// `args`.
    pub lines: Vec<ChangeLine>,
    /// This exact change, given back to [`set_up_client`] to write it.
    pub fingerprint: String,
}

/// A change worked out but not written. It holds the whole file: it has no `Debug`, and never
/// leaves this module.
struct Plan {
    file: PathBuf,
    before: Option<String>,
    after: String,
    lines: Vec<ChangeLine>,
}

impl Plan {
    fn unchanged(&self) -> bool {
        self.before.as_ref() == Some(&self.after)
    }

    /// SHA-256 of the file's path, what it holds and what it will hold.
    fn fingerprint(&self) -> String {
        let mut hash = Sha256::new();
        let path = self.file.to_string_lossy();
        let before = self.before.as_deref();
        for part in [
            path.as_ref(),
            if before.is_some() { "file" } else { "none" },
            before.unwrap_or_default(),
            &self.after,
        ] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part.as_bytes());
        }
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

/// Whether `client` starts `command` as our server.
pub fn client_state(client: AiClient, homes: &ClientHomes, command: &ServerCommand) -> ClientState {
    let file = homes.file_of(client);
    let state = || -> Result<ClientState, ClientFileError> {
        let Some(text) = read(&file)? else {
            return Ok(ClientState::NoFile);
        };
        let root = tree(client.format(), &file, without_mark(&text).1)?;
        Ok(match entry_of(client, &file, &root)? {
            None => ClientState::NotSetUp,
            Some(entry) if fields_to_change(entry, command).is_empty() => ClientState::SetUp,
            Some(_) => ClientState::OtherCommand,
        })
    };
    state().unwrap_or_else(ClientState::Unreadable)
}

/// The change that makes `client` start `command` as our server. Nothing is written.
pub fn client_change(
    client: AiClient,
    homes: &ClientHomes,
    command: &ServerCommand,
) -> Result<ClientChange, ClientFileError> {
    let plan = plan(client, homes, command)?;
    Ok(ClientChange {
        client,
        creates: plan.before.is_none(),
        fingerprint: plan.fingerprint(),
        file: plan.file,
        lines: plan.lines,
    })
}

/// Writes the change the person was shown (`fingerprint`, of its [`ClientChange`]), and no
/// other: the file is read and the change worked out again, and anything different is
/// [`ClientFileError::Changed`], with nothing written. Returns the copy kept of the old file;
/// `None` when there was no file, or nothing to change.
pub fn set_up_client(
    client: AiClient,
    homes: &ClientHomes,
    command: &ServerCommand,
    fingerprint: &str,
) -> Result<Option<PathBuf>, ClientFileError> {
    let plan = plan(client, homes, command)?;
    if plan.fingerprint() != fingerprint {
        return Err(ClientFileError::Changed { file: plan.file });
    }
    write(&plan, || {})
}

/// Writes `plan`. `before_the_last_look` runs once the new file is complete and before the old
/// one is looked at for the last time: nothing, but in a test.
fn write(
    plan: &Plan,
    before_the_last_look: impl FnOnce(),
) -> Result<Option<PathBuf>, ClientFileError> {
    if plan.unchanged() {
        return Ok(None);
    }
    let file = &plan.file;
    let not_written = |source| ClientFileError::Write {
        file: file.clone(),
        source,
    };
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(not_written)?;
    }
    let backup = plan
        .before
        .as_deref()
        .map(|before| keep_copy(file, before.as_bytes()))
        .transpose()
        .map_err(not_written)?;
    let mut changed = false;
    // A temporary file beside it takes its place whole. One that did not exist stays readable
    // by its owner alone, as the temporary file is made.
    let written = atomic::replace_with(file, |new| {
        new.write_all(plan.after.as_bytes())?;
        before_the_last_look();
        // A client may write its own file at any moment (Claude Code does, often).
        changed = !matches!(read(file), Ok(now) if now == plan.before);
        if changed {
            return Err(io::Error::other("the file changed"));
        }
        Ok(())
    });
    match written {
        Ok(()) => Ok(backup),
        Err(source) => {
            // The copy just made is of a file that is still there.
            if let Some(backup) = &backup {
                let _ = std::fs::remove_file(backup);
            }
            Err(if changed {
                ClientFileError::Changed { file: file.clone() }
            } else {
                not_written(source)
            })
        }
    }
}

/// Keeps `bytes` beside `file` under a name nothing has, readable by its owner alone: it holds
/// what the file did, tokens included.
fn keep_copy(file: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let date = jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S");
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut attempt = 1;
    loop {
        let mut name = file.as_os_str().to_owned();
        name.push(format!(".spelaionssh-backup-{date}"));
        if attempt > 1 {
            name.push(format!("-{attempt}"));
        }
        let copy = PathBuf::from(name);
        match options.open(&copy) {
            Ok(mut kept) => {
                let done = kept.write_all(bytes).and_then(|()| kept.sync_all());
                if let Err(error) = done {
                    drop(kept);
                    let _ = std::fs::remove_file(&copy);
                    return Err(error);
                }
                return Ok(copy);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempt < 1000 => {
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

fn read(file: &Path) -> Result<Option<String>, ClientFileError> {
    match std::fs::read(file) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| ClientFileError::NotText {
                file: file.to_path_buf(),
            }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ClientFileError::Read {
            file: file.to_path_buf(),
            source,
        }),
    }
}

/// A text's byte order mark, if any, and the rest.
fn without_mark(text: &str) -> (&str, &str) {
    text.split_at(if text.starts_with('\u{feff}') { 3 } else { 0 })
}

fn plan(
    client: AiClient,
    homes: &ClientHomes,
    command: &ServerCommand,
) -> Result<Plan, ClientFileError> {
    let file = homes.file_of(client);
    let before = read(&file)?;
    let (mark, body) = without_mark(before.as_deref().unwrap_or_default());
    let changed = edited(client, &file, body, command)?;
    let another_way = || shape(&file, ClientFileShape::WrittenAnotherWay);
    let shown = |text: &str| match client.format() {
        Format::Json => json_shown(text),
        Format::Toml => toml_shown(text),
    };
    let lines = line_changes(
        &shown(body).ok_or_else(another_way)?,
        &shown(&changed).ok_or_else(another_way)?,
    );
    let after = format!("{mark}{changed}");
    Ok(Plan {
        file,
        before,
        after,
        lines,
    })
}

fn shape(file: &Path, shape: ClientFileShape) -> ClientFileError {
    ClientFileError::Shape {
        file: file.to_path_buf(),
        shape,
    }
}

/// The text of `client`'s file with our entry in it.
fn edited(
    client: AiClient,
    file: &Path,
    body: &str,
    command: &ServerCommand,
) -> Result<String, ClientFileError> {
    let format = client.format();
    let before = tree(format, file, body)?;
    let entry = entry_of(client, file, &before)?;
    if body.trim().is_empty() {
        return Ok(manual_configuration(client, command));
    }
    let fields = entry.map(|entry| fields_to_change(entry, command));
    let text = match (format, &fields) {
        (Format::Json, None) => json_with_entry(client, body, command),
        (Format::Json, Some(fields)) => json_with_fields(body, command, fields),
        (Format::Toml, None) => toml_with_entry(body, command),
        (Format::Toml, Some(fields)) => toml_with_fields(body, command, fields),
    }
    .ok_or_else(|| shape(file, ClientFileShape::WrittenAnotherWay))?;
    // Whatever the edit did, the file it gives holds what was there and our entry, or it is
    // not written.
    let wanted = tree_with_entry(client, before, command);
    match tree(format, file, &text) {
        Ok(after) if Some(&after) == wanted.as_ref() => Ok(text),
        _ => Err(shape(file, ClientFileShape::WrittenAnotherWay)),
    }
}

/// What `body` holds, whichever its format. An empty one holds no setting.
fn tree(format: Format, file: &Path, body: &str) -> Result<Value, ClientFileError> {
    if body.trim().is_empty() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    let mistake = |line, column| ClientFileError::DoesNotParse {
        file: file.to_path_buf(),
        line,
        column,
    };
    // The parsers' own words may quote the file: only where the mistake is goes on.
    match format {
        Format::Json => serde_json::from_str(body).map_err(|e| mistake(e.line(), e.column())),
        Format::Toml => toml::from_str(body).map_err(|e| {
            let start = e.span().map_or(0, |span| span.start);
            let before = body.get(..start).unwrap_or(body);
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
            mistake(line, column)
        }),
    }
}

/// Our entry, when there is one and it is a program to start.
fn entry_of<'a>(
    client: AiClient,
    file: &Path,
    root: &'a Value,
) -> Result<Option<&'a Value>, ClientFileError> {
    let root = root
        .as_object()
        .ok_or_else(|| shape(file, ClientFileShape::NotSettings))?;
    let Some(servers) = root.get(client.format().servers()) else {
        return Ok(None);
    };
    let servers = servers
        .as_object()
        .ok_or_else(|| shape(file, ClientFileShape::ServersNotATable))?;
    let Some(entry) = servers.get(MCP_ENTRY) else {
        return Ok(None);
    };
    let started = entry.is_object()
        && ["url", "serverUrl", "httpUrl"]
            .iter()
            .all(|address| entry.get(address).is_none())
        && entry.get("type").is_none_or(|kind| kind == "stdio");
    if started {
        Ok(Some(entry))
    } else {
        Err(shape(file, ClientFileShape::AnotherEntry))
    }
}

/// A field of our entry this writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Command,
    Args,
}

impl Field {
    fn key(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Args => "args",
        }
    }

    fn json(self, command: &ServerCommand) -> String {
        match self {
            Self::Command => json_string(&command.command),
            Self::Args => command.json_args(),
        }
    }

    fn toml(self, command: &ServerCommand) -> String {
        match self {
            Self::Command => toml_edit::Value::from(command.command.as_str()).to_string(),
            Self::Args => {
                let args: toml_edit::Array = command.args.iter().map(String::as_str).collect();
                toml_edit::Value::Array(args).to_string()
            }
        }
    }
}

/// The fields of `entry` that do not start `command`.
fn fields_to_change(entry: &Value, command: &ServerCommand) -> Vec<Field> {
    let mut fields = Vec::new();
    if entry.get("command").and_then(Value::as_str) != Some(command.command.as_str()) {
        fields.push(Field::Command);
    }
    let same = entry
        .get("args")
        .and_then(Value::as_array)
        .is_some_and(|args| {
            args.len() == command.args.len()
                && args.iter().zip(&command.args).all(|(a, b)| a == b.as_str())
        });
    if !same {
        fields.push(Field::Args);
    }
    fields
}

/// `root` with our entry in it: what the file must hold once written.
fn tree_with_entry(client: AiClient, mut root: Value, command: &ServerCommand) -> Option<Value> {
    let empty = || Value::Object(serde_json::Map::new());
    let entry = root
        .as_object_mut()?
        .entry(client.format().servers())
        .or_insert_with(empty)
        .as_object_mut()?
        .entry(MCP_ENTRY)
        .or_insert_with(|| {
            let mut entry = serde_json::Map::new();
            if client == AiClient::ClaudeCode {
                entry.insert("type".into(), "stdio".into());
            }
            Value::Object(entry)
        })
        .as_object_mut()?;
    entry.insert("command".into(), command.command.clone().into());
    entry.insert("args".into(), command.args.clone().into());
    Some(root)
}

// --- What the person can copy ---------------------------------------------------------------

/// The whole configuration that sets `client` up, to add to its file by hand.
pub fn manual_configuration(client: AiClient, command: &ServerCommand) -> String {
    match client.format() {
        Format::Json => format!(
            "{{\n  \"mcpServers\": {}\n}}\n",
            json_servers(client, command, "  ", "  ")
        ),
        Format::Toml => toml_table(command, "\n"),
    }
}

/// The command line that sets Claude Code up, for every project, quoted for `system`'s shells.
pub fn claude_code_command(command: &ServerCommand, system: ClientSystem) -> String {
    let word = |word: &str| {
        let plain = |c: char| {
            c.is_ascii_alphanumeric()
                || "-_./:".contains(c)
                || (c == '\\' && system == ClientSystem::Windows)
        };
        if !word.is_empty() && word.chars().all(plain) {
            return word.to_owned();
        }
        match system {
            ClientSystem::Windows => format!("\"{}\"", word.replace('"', "\\\"")),
            ClientSystem::MacOs | ClientSystem::Linux => {
                format!("'{}'", word.replace('\'', "'\\''"))
            }
        }
    };
    let mut line = format!("claude mcp add --scope user {MCP_ENTRY} --");
    for part in std::iter::once(&command.command).chain(&command.args) {
        line.push(' ');
        line.push_str(&word(part));
    }
    line
}

// --- Text ------------------------------------------------------------------------------------

fn new_line(body: &str) -> &'static str {
    if body.contains("\r\n") { "\r\n" } else { "\n" }
}

/// `body` with `range` replaced by `text`, whose lines end as the file's do.
fn spliced(body: &str, range: Range<usize>, text: &str) -> Option<String> {
    let (start, end) = (body.get(..range.start)?, body.get(range.end..)?);
    let text = text.replace('\n', new_line(body));
    Some(format!("{start}{text}{end}"))
}

/// The start of the line that holds `offset`.
fn line_start(body: &str, offset: usize) -> usize {
    body[..offset].rfind('\n').map_or(0, |end| end + 1)
}

/// The spaces before `offset` on its line, when nothing else is.
fn indent_at(body: &str, offset: usize) -> Option<&str> {
    let before = &body[line_start(body, offset)..offset];
    before
        .chars()
        .all(|c| c == ' ' || c == '\t')
        .then_some(before)
}

// --- Codex's file: TOML ------------------------------------------------------------------------

type TomlDocument<'a> = toml_edit::Document<&'a str>;

fn toml_table(command: &ServerCommand, end: &str) -> String {
    let fields: String = [Field::Command, Field::Args]
        .iter()
        .map(|field| format!("{} = {}{end}", field.key(), field.toml(command)))
        .collect();
    format!("[mcp_servers.{MCP_ENTRY}]{end}{fields}")
}

/// `body` with our table at its end, where a table can always be added.
fn toml_with_entry(body: &str, command: &ServerCommand) -> Option<String> {
    let end = new_line(body);
    let last = if body.ends_with('\n') { "" } else { end };
    Some(format!("{body}{last}{end}{}", toml_table(command, end)))
}

fn toml_with_fields(body: &str, command: &ServerCommand, fields: &[Field]) -> Option<String> {
    let mut text = body.to_owned();
    for field in fields {
        text = toml_with_field(&text, field.key(), &field.toml(command))?;
    }
    Some(text)
}

/// `body` with one field of our entry set to `value`: its value alone replaced, or a new field
/// before the entry's first one.
fn toml_with_field(body: &str, key: &str, value: &str) -> Option<String> {
    let document = TomlDocument::parse(body).ok()?;
    let item = document
        .as_table()
        .get("mcp_servers")?
        .as_table_like()?
        .get(MCP_ENTRY)?;
    let entry = item.as_table_like()?;
    if let Some(present) = entry.get(key) {
        return spliced(body, present.as_value()?.span()?, value);
    }
    let first = entry
        .iter()
        .filter(|(_, item)| item.is_value())
        .filter_map(|(name, _)| entry.get_key_value(name)?.0.span())
        .map(|span| span.start)
        .min()?;
    if item.is_inline_table() {
        return spliced(body, first..first, &format!("{key} = {value}, "));
    }
    let indent = indent_at(body, first)?;
    spliced(body, first..first, &format!("{key} = {value}\n{indent}"))
}

/// `body` with no value but our `command` and `args`, and no comment.
fn toml_shown(body: &str) -> Option<String> {
    let document = TomlDocument::parse(body).ok()?;
    let mut values = Vec::new();
    for (key, item) in document.as_table().iter() {
        toml_values(item, &mut vec![key], &mut values)?;
    }
    values.sort_by_key(|(span, _)| span.start);
    let mut text = String::new();
    let mut at = 0;
    for (span, shown) in values {
        text.push_str(&without_comments(body.get(at..span.start)?));
        text.push_str(if shown {
            body.get(span.clone())?
        } else {
            HIDDEN
        });
        at = span.end;
    }
    text.push_str(&without_comments(body.get(at..)?));
    Some(text)
}

/// Where each value is, and whether it is shown. `None` when one cannot be placed: then nothing
/// is.
fn toml_values<'a>(
    item: &'a toml_edit::Item,
    path: &mut Vec<&'a str>,
    values: &mut Vec<(Range<usize>, bool)>,
) -> Option<()> {
    use toml_edit::Item;
    match item {
        Item::None => {}
        Item::Value(value) => toml_value(value, path, values)?,
        Item::Table(table) => {
            for (key, item) in table.iter() {
                path.push(key);
                toml_values(item, path, values)?;
                path.pop();
            }
        }
        Item::ArrayOfTables(tables) => {
            // Never on the way to our entry.
            path.push("");
            for table in tables.iter() {
                for (key, item) in table.iter() {
                    path.push(key);
                    toml_values(item, path, values)?;
                    path.pop();
                }
            }
            path.pop();
        }
    }
    Some(())
}

fn toml_value<'a>(
    value: &'a toml_edit::Value,
    path: &mut Vec<&'a str>,
    values: &mut Vec<(Range<usize>, bool)>,
) -> Option<()> {
    let to_ours = ["mcp_servers", MCP_ENTRY].starts_with(path);
    if let toml_edit::Value::InlineTable(table) = value
        && (to_ours || table.is_dotted())
    {
        for (key, value) in table.iter() {
            path.push(key);
            toml_value(value, path, values)?;
            path.pop();
        }
        return Some(());
    }
    let ours = matches!(
        path.as_slice(),
        ["mcp_servers", MCP_ENTRY, "command" | "args"]
    );
    values.push((value.span()?, ours));
    Some(())
}

/// What is between the values of a TOML file (keys, headers, punctuation), its comments hidden.
fn without_comments(between: &str) -> String {
    let mut text = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut comment = false;
    for c in between.chars() {
        if comment {
            if c != '\n' {
                continue;
            }
            comment = false;
        }
        match quote {
            Some(_) if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' => {
                comment = true;
                text.push_str("# ");
                text.push_str(HIDDEN);
                continue;
            }
            None => {}
        }
        text.push(c);
    }
    text
}

// --- The Claude clients' files: JSON -----------------------------------------------------------

fn json_string(text: &str) -> String {
    Value::from(text).to_string()
}

/// Our entry as an object of several lines, whose closing brace is at `indent`.
fn json_entry(client: AiClient, command: &ServerCommand, indent: &str, unit: &str) -> String {
    let inner = format!("{indent}{unit}");
    let mut fields = Vec::new();
    if client == AiClient::ClaudeCode {
        // As `claude mcp add` writes it.
        fields.push(format!("{inner}\"type\": \"stdio\""));
    }
    for field in [Field::Command, Field::Args] {
        fields.push(format!(
            "{inner}\"{}\": {}",
            field.key(),
            field.json(command)
        ));
    }
    format!("{{\n{}\n{indent}}}", fields.join(",\n"))
}

fn json_servers(client: AiClient, command: &ServerCommand, indent: &str, unit: &str) -> String {
    let inner = format!("{indent}{unit}");
    format!(
        "{{\n{inner}\"{MCP_ENTRY}\": {}\n{indent}}}",
        json_entry(client, command, &inner, unit)
    )
}

fn json_with_entry(client: AiClient, body: &str, command: &ServerCommand) -> Option<String> {
    let root = JsonObject::root(body)?;
    // The file's own step of indentation.
    let unit = root
        .members
        .first()
        .and_then(|member| indent_at(body, member.key.start))
        .filter(|indent| !indent.is_empty())
        .unwrap_or("  ");
    match root.member("mcpServers") {
        None => json_with_member(body, &root, "mcpServers", unit, |indent| {
            json_servers(client, command, indent, unit)
        }),
        Some(servers) => {
            let servers = JsonObject::at(body, servers.value.start)?;
            json_with_member(body, &servers, MCP_ENTRY, unit, |indent| {
                json_entry(client, command, indent, unit)
            })
        }
    }
}

fn json_with_fields(body: &str, command: &ServerCommand, fields: &[Field]) -> Option<String> {
    let mut text = body.to_owned();
    for field in fields {
        let value = field.json(command);
        let entry = JsonObject::ours(&text)?;
        text = match entry.member(field.key()) {
            Some(member) => spliced(&text, member.value.clone(), &value)?,
            None => json_with_member(&text, &entry, field.key(), "  ", |_| value.clone())?,
        };
    }
    Some(text)
}

/// `body` with a new last member in `object`, laid out as its others are. `value` is given the
/// member's indentation.
fn json_with_member(
    body: &str,
    object: &JsonObject,
    key: &str,
    unit: &str,
    value: impl Fn(&str) -> String,
) -> Option<String> {
    let line = &body[line_start(body, object.braces.start)..];
    let own = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    let Some((first, last)) = object.members.first().zip(object.members.last()) else {
        let indent = format!("{own}{unit}");
        let text = format!("{{\n{indent}\"{key}\": {}\n{own}}}", value(&indent));
        return spliced(body, object.braces.clone(), &text);
    };
    let text = match indent_at(body, first.key.start) {
        Some(indent) => format!(",\n{indent}\"{key}\": {}", value(indent)),
        // Its members are on the brace's own line: so is this one.
        None => format!(", \"{key}\": {}", value(own)),
    };
    spliced(body, last.value.end..last.value.end, &text)
}

/// `body` with no value but our `command`, `args` and `type`.
fn json_shown(body: &str) -> Option<String> {
    if body.trim().is_empty() {
        return Some(String::new());
    }
    let mut hidden: Vec<Range<usize>> = Vec::new();
    let mut hide_but = |object: &JsonObject, shown: &[Option<Range<usize>>]| {
        hidden.extend(
            object
                .members
                .iter()
                .map(|member| member.value.clone())
                .filter(|value| !shown.contains(&Some(value.clone()))),
        );
    };
    let root = JsonObject::root(body)?;
    let servers = root.member("mcpServers").map(|m| m.value.clone());
    hide_but(&root, std::slice::from_ref(&servers));
    if let Some(servers) = servers {
        let servers = JsonObject::at(body, servers.start)?;
        let ours = servers.member(MCP_ENTRY).map(|m| m.value.clone());
        hide_but(&servers, std::slice::from_ref(&ours));
        if let Some(ours) = ours {
            let ours = JsonObject::at(body, ours.start)?;
            let shown =
                ["type", "command", "args"].map(|key| ours.member(key).map(|m| m.value.clone()));
            hide_but(&ours, &shown);
        }
    }
    hidden.sort_by_key(|span| span.start);
    let mut text = String::new();
    let mut at = 0;
    for span in hidden {
        text.push_str(body.get(at..span.start)?);
        text.push_str(HIDDEN);
        at = span.end;
    }
    text.push_str(body.get(at..)?);
    Some(text)
}

/// A member of a JSON object: where its key and its value are.
struct JsonMember {
    name: String,
    key: Range<usize>,
    value: Range<usize>,
}

/// Where an object of a JSON text that `serde_json` already took is, and its members.
struct JsonObject {
    braces: Range<usize>,
    members: Vec<JsonMember>,
}

impl JsonObject {
    fn root(text: &str) -> Option<Self> {
        Self::at(text, json_space(text, 0))
    }

    /// Our entry's object.
    fn ours(text: &str) -> Option<Self> {
        let root = Self::root(text)?;
        let servers = Self::at(text, root.member("mcpServers")?.value.start)?;
        Self::at(text, servers.member(MCP_ENTRY)?.value.start)
    }

    /// The object that opens at `open`; `None` when what is there is not one.
    fn at(text: &str, open: usize) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.get(open) != Some(&b'{') {
            return None;
        }
        let mut members = Vec::new();
        let mut at = json_space(text, open + 1);
        if bytes.get(at) == Some(&b'}') {
            return Some(Self {
                braces: open..at + 1,
                members,
            });
        }
        loop {
            let key = at..json_string_end(text, at)?;
            let name = serde_json::from_str(text.get(key.clone())?).ok()?;
            at = json_space(text, key.end);
            if bytes.get(at) != Some(&b':') {
                return None;
            }
            let start = json_space(text, at + 1);
            let value = start..json_value_end(text, start)?;
            at = json_space(text, value.end);
            members.push(JsonMember { name, key, value });
            match bytes.get(at)? {
                b',' => at = json_space(text, at + 1),
                b'}' => {
                    return Some(Self {
                        braces: open..at + 1,
                        members,
                    });
                }
                _ => return None,
            }
        }
    }

    /// The member of this name: the last one, which is the one a parser keeps.
    fn member(&self, name: &str) -> Option<&JsonMember> {
        self.members.iter().rev().find(|member| member.name == name)
    }
}

/// The first offset from `at` that is not white space.
fn json_space(text: &str, at: usize) -> usize {
    let rest = text.as_bytes().get(at..).unwrap_or_default();
    at + rest
        .iter()
        .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
        .count()
}

/// The offset after the string whose opening quote is at `start`.
fn json_string_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut at = start + 1;
    loop {
        match bytes.get(at)? {
            b'\\' => at += 2,
            b'"' => return Some(at + 1),
            _ => at += 1,
        }
    }
}

/// The offset after the value at `start`.
fn json_value_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    match bytes.get(start)? {
        b'"' => json_string_end(text, start),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut at = start;
            loop {
                match bytes.get(at)? {
                    b'"' => {
                        at = json_string_end(text, at)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(at + 1);
                        }
                    }
                    _ => {}
                }
                at += 1;
            }
        }
        _ => {
            let rest = bytes.get(start..)?;
            let length = rest
                .iter()
                .take_while(|b| !matches!(b, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r'))
                .count();
            Some(start + length)
        }
    }
}

// --- The change, line by line -------------------------------------------------------------------

/// The lines that differ, with [`CONTEXT`] unchanged ones around them. An edit of ours touches
/// one stretch of the file: what is before and after it is the same in both.
fn line_changes(before: &str, after: &str) -> Vec<ChangeLine> {
    let (old, new): (Vec<&str>, Vec<&str>) = (before.lines().collect(), after.lines().collect());
    let same =
        |pairs: &mut dyn Iterator<Item = (&&str, &&str)>| pairs.take_while(|(a, b)| a == b).count();
    let start = same(&mut old.iter().zip(&new));
    let end = same(&mut old[start..].iter().rev().zip(new[start..].iter().rev()));
    let (removed, added) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    let mut lines = Vec::new();
    if removed.is_empty() && added.is_empty() {
        return lines;
    }
    let from = start.saturating_sub(CONTEXT);
    if from > 0 {
        lines.push(ChangeLine::Gap);
    }
    let owned = |line: &&str| (*line).to_owned();
    lines.extend(old[from..start].iter().map(owned).map(ChangeLine::Same));
    lines.extend(removed.iter().map(owned).map(ChangeLine::Removed));
    lines.extend(added.iter().map(owned).map(ChangeLine::Added));
    let after = &old[old.len() - end..];
    lines.extend(after.iter().take(CONTEXT).map(owned).map(ChangeLine::Same));
    if after.len() > CONTEXT {
        lines.push(ChangeLine::Gap);
    }
    lines
}

impl fmt::Display for ChangeLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Same(line) => write!(f, "  {line}"),
            Self::Added(line) => write!(f, "+ {line}"),
            Self::Removed(line) => write!(f, "- {line}"),
            Self::Gap => write!(f, "{HIDDEN}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another program writes the file once the new one is ready and before it takes its place.
    #[test]
    fn a_file_that_changes_at_the_last_moment_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let homes = ClientHomes::under(dir.path(), ClientSystem::Linux);
        let command = ServerCommand::new("/usr/bin/spelaionssh-desktop");
        for client in AiClient::ALL {
            let file = homes.file_of(client);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let (old, theirs) = match client.format() {
                Format::Json => ("{\"a\": 1}", "{\"a\": 2}"),
                Format::Toml => ("a = 1\n", "a = 2\n"),
            };
            std::fs::write(&file, old).unwrap();
            let plan = plan(client, &homes, &command).unwrap();
            let error = write(&plan, || std::fs::write(&file, theirs).unwrap()).unwrap_err();
            assert!(matches!(error, ClientFileError::Changed { .. }), "{error}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
            let left: Vec<_> = std::fs::read_dir(file.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.is_file() && *path != file)
                .filter(|path| !AiClient::ALL.iter().any(|c| homes.file_of(*c) == *path))
                .collect();
            assert!(left.is_empty(), "{left:?}");
        }
    }

    /// The same for a file that did not exist and appeared.
    #[test]
    fn a_file_that_appears_at_the_last_moment_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let homes = ClientHomes::under(dir.path(), ClientSystem::Linux);
        let file = homes.file_of(AiClient::ClaudeCode);
        let plan = plan(AiClient::ClaudeCode, &homes, &ServerCommand::new("/a")).unwrap();
        let error = write(&plan, || std::fs::write(&file, "{}").unwrap()).unwrap_err();
        assert!(matches!(error, ClientFileError::Changed { .. }), "{error}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
    }

    #[test]
    fn a_comment_is_hidden_and_a_quoted_key_with_a_number_sign_is_not_one() {
        assert_eq!(
            without_comments("[\"a#b\".'c#d'] # tok-1\n# tok-2\r\nkey = "),
            "[\"a#b\".'c#d'] # …\n# …\nkey = "
        );
    }

    /// By their paths alone: a test cannot make a folder in `/Volumes`.
    #[test]
    fn an_app_in_the_image_it_was_downloaded_in_does_not_last_and_one_on_another_disk_does() {
        let program = "SpelaionSSH.app/Contents/MacOS/spelaionssh-desktop";
        for gone in [
            "/Volumes/SpelaionSSH",
            "/Volumes/SpelaionSSH 1",
            "/Volumes/SpelaionSSH 12",
            "/private/var/folders/x/T/AppTranslocation/1F/d",
        ] {
            let exe = Path::new(gone).join(program);
            assert!(not_moved_since_downloaded(&exe), "{gone}");
        }
        for stays in [
            "/Applications",
            "/Users/ann/Applications",
            "/Volumes/Work",
            "/Volumes/Work/Applications",
            "/Volumes/SpelaionSSH disk",
            "/Volumes/SpelaionSSH2",
            "/Volumes/SpelaionSSH/Applications",
            "/Users/ann/Volumes/SpelaionSSH",
        ] {
            let exe = Path::new(stays).join(program);
            assert!(!not_moved_since_downloaded(&exe), "{stays}");
        }
    }
}
