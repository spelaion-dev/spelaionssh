//! "Import from OpenSSH…", "Import from PuTTY…" and "Import from WinSSHTerm…" (CONN-7,
//! SSH-167, SSH-70): another program's connections, read by the configuration
//! (`import_openssh`, `import_putty`, `import_winsshterm`), previewed in the window before
//! anything is written, and written under the personal folder's folder of that program on
//! request (`save_import`), keeping every file that is already there. The rules are the
//! configuration's.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    ConnectionImport, ForwardProblem, ImportWriteError, JumpProblem, LayerError, NoteReason,
    OpensshBlock, PathProblem, ProxyProblem, PuttySessionsError, PuttySetting,
    RegistryExportProblem, WinSshTermError, import_openssh, import_putty, import_winsshterm,
    putty_sessions_from_dir, putty_sessions_from_reg,
};
use spelaionssh_desktop_macros::command;
use tauri::State;

use crate::error::{CmdResult, CommandError};
use crate::folders::sessions;
use crate::left::{ClearedItem, cleared_items};
use crate::reasons::ReasonItem;
use crate::refusals::IdProblemItem;
use crate::sessions::Sessions;

/// The program whose connections are imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ImportSourceItem {
    /// An OpenSSH client configuration, `~/.ssh/config` by default.
    Openssh,
    /// PuTTY's saved sessions: a registry export (`.reg`) of them, or their folder
    /// (`~/.putty/sessions` by default, away from Windows).
    Putty,
    /// WinSSHTerm's `connections.xml`.
    Winsshterm,
}

impl ImportSourceItem {
    /// The folder the servers and profiles go in, under `servers/` and `tunnels/`, as the
    /// command line's `spelaionssh import` writes them.
    fn folder(self) -> &'static str {
        match self {
            Self::Openssh => "openssh",
            Self::Putty => "putty",
            Self::Winsshterm => "winsshterm",
        }
    }

    /// What is read when no path is given, from the home folder; `None` where the person
    /// must name it.
    fn default_path(self) -> Option<&'static str> {
        match self {
            Self::Openssh => Some("~/.ssh/config"),
            // On Windows PuTTY keeps them in the registry, which is read only through an
            // export of it.
            Self::Putty if cfg!(windows) => None,
            Self::Putty => Some("~/.putty/sessions"),
            Self::Winsshterm => Some("~/Documents/WinSSHTerm/config/connections.xml"),
        }
    }
}

/// A server the source gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportServerItem {
    /// Its id: the file it is written to, under `servers/`.
    pub id: String,
    /// Its name in the source.
    pub alias: String,
    /// The source's line it starts on, when the source has lines.
    pub line: Option<u32>,
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    /// The network profile it goes through; `null` for none.
    pub profile: Option<String>,
}

/// A network profile the source's jump servers or proxies give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportProfileItem {
    pub name: String,
    /// Its hops' hosts, in order, after its proxy's when it has one.
    pub hops: Vec<String>,
}

/// Something not imported, with its line when it has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportNoteItem {
    pub line: Option<u32>,
    pub host: Option<String>,
    /// Why, for the window to say in its language (SSH-248).
    pub reason: NoteReasonItem,
}

/// Why something of a source is not imported, or is imported differently (SSH-248): the
/// configuration's [`NoteReason`]. Every value is the source's as it wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NoteReasonItem {
    QuoteNotClosed,
    MatchBlock,
    Include {
        files: String,
    },
    HostNameToken {
        value: String,
    },
    UserToken {
        value: String,
    },
    IdentityAgent {
        value: String,
    },
    /// A second `IdentityFile` or `CertificateFile` (`keyword`).
    OnlyFirst {
        keyword: String,
        value: String,
    },
    Path {
        keyword: String,
        value: String,
        problem: ImportPathProblemItem,
    },
    NoHostMatched {
        patterns: String,
    },
    /// A keyword, with its values as written.
    RunsAProgram {
        written: String,
        block: OpensshBlockItem,
    },
    NoField {
        written: String,
        block: OpensshBlockItem,
    },
    ProxyCommand {
        command: String,
    },
    NotANumber {
        keyword: String,
        value: String,
    },
    NotYesOrNo {
        keyword: String,
        value: String,
    },
    ProxyJump {
        value: String,
        problem: JumpProblemItem,
    },
    NotAPort {
        value: String,
    },
    InvalidId {
        id: String,
        problem: IdProblemItem,
    },
    HostIdTaken {
        id: String,
    },
    SessionIdTaken {
        id: String,
    },
    ConnectionIdTaken {
        id: String,
    },
    Renamed {
        id: String,
    },
    NoHost,
    Proxy {
        problem: ImportProxyProblemItem,
    },
    /// The proxy of `session`, a saved session of PuTTY's this one jumps through.
    JumpSession {
        session: String,
        problem: ImportProxyProblemItem,
    },
    DeletesKey {
        key: String,
    },
    InsideSession {
        key: String,
    },
    NotASession {
        key: String,
    },
    DefaultSettings,
    OtherProtocol {
        protocol: String,
    },
    ProxyPassword,
    Socks4ProxyPassword,
    SshProxyPassword,
    TelnetUser,
    CodePage {
        page: String,
    },
    SessionLog {
        file: String,
    },
    PacketLog,
    Forward {
        key: String,
        value: String,
        problem: ImportForwardProblemItem,
    },
    Setting {
        setting: PuttySettingItem,
    },
    OtherSettings {
        count: u32,
    },
    NotANode {
        tag: String,
    },
    /// A node's `Type`, as written (`kind` is the tag).
    NodeType {
        written: String,
    },
    LaunchTool {
        tool: String,
    },
    StoredPassword,
    X11 {
        value: String,
    },
    FilesProtocol {
        protocol: String,
    },
    UnknownAttributes {
        names: Vec<String>,
    },
    NodeContents,
    Version {
        version: String,
    },
}

impl From<NoteReason> for NoteReasonItem {
    fn from(reason: NoteReason) -> Self {
        match reason {
            NoteReason::QuoteNotClosed => Self::QuoteNotClosed,
            NoteReason::MatchBlock => Self::MatchBlock,
            NoteReason::Include { files } => Self::Include { files },
            NoteReason::HostNameToken { value } => Self::HostNameToken { value },
            NoteReason::UserToken { value } => Self::UserToken { value },
            NoteReason::IdentityAgent { value } => Self::IdentityAgent { value },
            NoteReason::OnlyFirst { keyword, value } => Self::OnlyFirst { keyword, value },
            NoteReason::Path {
                keyword,
                value,
                problem,
            } => Self::Path {
                keyword,
                value,
                problem: problem.into(),
            },
            NoteReason::NoHostMatched { patterns } => Self::NoHostMatched { patterns },
            NoteReason::RunsAProgram { written, block } => Self::RunsAProgram {
                written,
                block: block.into(),
            },
            NoteReason::NoField { written, block } => Self::NoField {
                written,
                block: block.into(),
            },
            NoteReason::ProxyCommand { command } => Self::ProxyCommand { command },
            NoteReason::NotANumber { keyword, value } => Self::NotANumber { keyword, value },
            NoteReason::NotYesOrNo { keyword, value } => Self::NotYesOrNo { keyword, value },
            NoteReason::ProxyJump { value, problem } => Self::ProxyJump {
                value,
                problem: problem.into(),
            },
            NoteReason::NotAPort { value } => Self::NotAPort { value },
            NoteReason::InvalidId { id, problem } => Self::InvalidId {
                id,
                problem: problem.into(),
            },
            NoteReason::HostIdTaken { id } => Self::HostIdTaken { id },
            NoteReason::SessionIdTaken { id } => Self::SessionIdTaken { id },
            NoteReason::ConnectionIdTaken { id } => Self::ConnectionIdTaken { id },
            NoteReason::Renamed { id } => Self::Renamed { id },
            NoteReason::NoHost => Self::NoHost,
            NoteReason::Proxy { problem } => Self::Proxy {
                problem: problem.into(),
            },
            NoteReason::JumpSession { session, problem } => Self::JumpSession {
                session,
                problem: problem.into(),
            },
            NoteReason::DeletesKey { key } => Self::DeletesKey { key },
            NoteReason::InsideSession { key } => Self::InsideSession { key },
            NoteReason::NotASession { key } => Self::NotASession { key },
            NoteReason::DefaultSettings => Self::DefaultSettings,
            NoteReason::OtherProtocol { protocol } => Self::OtherProtocol { protocol },
            NoteReason::ProxyPassword => Self::ProxyPassword,
            NoteReason::Socks4ProxyPassword => Self::Socks4ProxyPassword,
            NoteReason::SshProxyPassword => Self::SshProxyPassword,
            NoteReason::TelnetUser => Self::TelnetUser,
            NoteReason::CodePage { page } => Self::CodePage { page },
            NoteReason::SessionLog { file } => Self::SessionLog { file },
            NoteReason::PacketLog => Self::PacketLog,
            NoteReason::Forward {
                key,
                value,
                problem,
            } => Self::Forward {
                key,
                value,
                problem: problem.into(),
            },
            NoteReason::Setting { setting } => Self::Setting {
                setting: setting.into(),
            },
            NoteReason::OtherSettings { count } => Self::OtherSettings {
                count: u32::try_from(count).unwrap_or(u32::MAX),
            },
            NoteReason::NotANode { tag } => Self::NotANode { tag },
            NoteReason::NodeType { kind } => Self::NodeType { written: kind },
            NoteReason::LaunchTool { tool } => Self::LaunchTool { tool },
            NoteReason::StoredPassword => Self::StoredPassword,
            NoteReason::X11 { value } => Self::X11 { value },
            NoteReason::FilesProtocol { protocol } => Self::FilesProtocol { protocol },
            NoteReason::UnknownAttributes { names } => Self::UnknownAttributes { names },
            NoteReason::NodeContents => Self::NodeContents,
            NoteReason::Version { version } => Self::Version { version },
        }
    }
}

/// Where a keyword of an OpenSSH `config` is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OpensshBlockItem {
    /// Before the first `Host`: for every host.
    Global,
    /// Under a `Host` line: its patterns as written.
    Host { patterns: String },
}

impl From<OpensshBlock> for OpensshBlockItem {
    fn from(block: OpensshBlock) -> Self {
        match block {
            OpensshBlock::Global => Self::Global,
            OpensshBlock::Host { patterns } => Self::Host { patterns },
        }
    }
}

/// Why a path of an OpenSSH `config` is not imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ImportPathProblemItem {
    EnvironmentVariable,
    Token,
}

impl From<PathProblem> for ImportPathProblemItem {
    fn from(problem: PathProblem) -> Self {
        match problem {
            PathProblem::EnvironmentVariable => Self::EnvironmentVariable,
            PathProblem::Token => Self::Token,
        }
    }
}

/// Why a `ProxyJump` cannot be imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum JumpProblemItem {
    NotAJump { spec: String },
    Circle { name: String },
    ProxyCommand { name: String },
}

impl From<JumpProblem> for JumpProblemItem {
    fn from(problem: JumpProblem) -> Self {
        match problem {
            JumpProblem::NotAJump { spec } => Self::NotAJump { spec },
            JumpProblem::Circle { name } => Self::Circle { name },
            JumpProblem::ProxyCommand { name } => Self::ProxyCommand { name },
        }
    }
}

/// Why the way through a PuTTY session's or a WinSSHTerm connection's proxy cannot be
/// imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImportProxyProblemItem {
    Telnet,
    LocalCommand {
        command: String,
    },
    SshCommand,
    UnknownMethod {
        number: u32,
    },
    /// WinSSHTerm's proxy type, as written (`kind` is the tag).
    UnknownType {
        written: String,
    },
    NoHost,
    SshProxyNoHost,
    SessionNoHost {
        session: String,
    },
    SessionNotSsh {
        session: String,
        protocol: String,
    },
    JumpServerNoHost,
    Circle {
        session: String,
    },
    TooManyJumps {
        most: u32,
    },
}

impl From<ProxyProblem> for ImportProxyProblemItem {
    fn from(problem: ProxyProblem) -> Self {
        match problem {
            ProxyProblem::Telnet => Self::Telnet,
            ProxyProblem::LocalCommand { command } => Self::LocalCommand { command },
            ProxyProblem::SshCommand => Self::SshCommand,
            ProxyProblem::UnknownMethod { number } => Self::UnknownMethod { number },
            ProxyProblem::UnknownType { kind } => Self::UnknownType { written: kind },
            ProxyProblem::NoHost => Self::NoHost,
            ProxyProblem::SshProxyNoHost => Self::SshProxyNoHost,
            ProxyProblem::SessionNoHost { session } => Self::SessionNoHost { session },
            ProxyProblem::SessionNotSsh { session, protocol } => {
                Self::SessionNotSsh { session, protocol }
            }
            ProxyProblem::JumpServerNoHost => Self::JumpServerNoHost,
            ProxyProblem::Circle { session } => Self::Circle { session },
            ProxyProblem::TooManyJumps { most } => Self::TooManyJumps {
                most: u32::try_from(most).unwrap_or(u32::MAX),
            },
        }
    }
}

/// Why a forward of PuTTY's `PortForwardings` is not imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImportForwardProblemItem {
    NotAForward,
    ListensOn { address: String },
    NotAPort { port: String },
    NotHostPort { destination: String },
    NoHost { destination: String },
}

impl From<ForwardProblem> for ImportForwardProblemItem {
    fn from(problem: ForwardProblem) -> Self {
        match problem {
            ForwardProblem::NotAForward => Self::NotAForward,
            ForwardProblem::ListensOn { address } => Self::ListensOn { address },
            ForwardProblem::NotAPort { port } => Self::NotAPort { port },
            ForwardProblem::NotHostPort { destination } => Self::NotHostPort { destination },
            ForwardProblem::NoHost { destination } => Self::NoHost { destination },
        }
    }
}

/// A PuTTY session's setting, about the connection, that is not imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PuttySettingItem {
    RemoteCommand,
    Compression,
    TcpKeepalives,
    LocalUserName,
    UserNameFromEnvironment,
    ManualHostKeys,
    ProxyExcludeList,
    ProxyLocalhost,
    ProxyDns,
    NoShell,
    NoPty,
    Gssapi,
    SshVersion,
}

impl From<PuttySetting> for PuttySettingItem {
    fn from(setting: PuttySetting) -> Self {
        match setting {
            PuttySetting::RemoteCommand => Self::RemoteCommand,
            PuttySetting::Compression => Self::Compression,
            PuttySetting::TcpKeepalives => Self::TcpKeepalives,
            PuttySetting::LocalUserName => Self::LocalUserName,
            PuttySetting::UserNameFromEnvironment => Self::UserNameFromEnvironment,
            PuttySetting::ManualHostKeys => Self::ManualHostKeys,
            PuttySetting::ProxyExcludeList => Self::ProxyExcludeList,
            PuttySetting::ProxyLocalhost => Self::ProxyLocalhost,
            PuttySetting::ProxyDns => Self::ProxyDns,
            PuttySetting::NoShell => Self::NoShell,
            PuttySetting::NoPty => Self::NoPty,
            PuttySetting::Gssapi => Self::Gssapi,
            PuttySetting::SshVersion => Self::SshVersion,
        }
    }
}

/// What an import would write, before anything is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportPreviewItem {
    /// The file or folder read, as a path of this computer.
    pub file: String,
    /// The folder they are written under, in `servers/` and `tunnels/`.
    pub folder: String,
    pub servers: Vec<ImportServerItem>,
    pub profiles: Vec<ImportProfileItem>,
    pub notes: Vec<ImportNoteItem>,
}

/// What an import wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportWrittenItem {
    /// The folder they were written under, in `servers/` and `tunnels/`.
    pub folder: String,
    pub written: Vec<String>,
    /// Already there: kept, never replaced.
    pub kept: Vec<String>,
    pub failed: Vec<ImportFailedItem>,
    /// What earlier servers left at the paths of those written, removed before writing them.
    pub cleared: Vec<ClearedItem>,
    /// The keychain's entries where a password of an earlier profile may still be: the profile
    /// written there asks for its own each time.
    #[serde(rename = "passwordsLeft")]
    pub passwords_left: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportFailedItem {
    pub path: String,
    /// Why it was not written, as a command's error says it (SSH-248).
    pub error: CommandError,
}

/// Why a file of an import was not written, as the page reads a command's error.
pub(crate) fn not_written(error: ImportWriteError) -> CommandError {
    match error {
        ImportWriteError::Profile(error) => {
            crate::reasons::profile(error).into_error(crate::reasons::not_saved)
        }
        ImportWriteError::Server(error) => crate::refusals::layer_error(LayerError::Save(error)),
        ImportWriteError::ProfileNotWritten { profile } => {
            crate::reasons::not_saved(ReasonItem::ImportProfileNotWritten { profile })
        }
        ImportWriteError::Agents(error) => crate::refusals::layer_error(LayerError::Agents(error)),
        ImportWriteError::Io { file, source } => {
            crate::refusals::layer_error(LayerError::Io { file, source })
        }
    }
}

fn line(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// `path` as typed (`~/` is the home folder), or the source's default when empty.
fn chosen(source: ImportSourceItem, path: &str) -> CmdResult<PathBuf> {
    let path = path.trim();
    let path = if path.is_empty() {
        source.default_path().ok_or_else(|| {
            crate::reasons::unreadable(crate::reasons::ReasonItem::PuttyNeedsExport)
        })?
    } else {
        path
    };
    Ok(
        match (
            path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")),
            std::env::home_dir(),
        ) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => PathBuf::from(path),
        },
    )
}

/// Why a file is not what an import reads, for the window to say in its language. What the
/// system or the XML reader said stays in its own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImportProblemItem {
    /// It does not start as a registry export does.
    NotARegistryExport,
    /// A line of the registry export, counted from 1, and what is wrong with it.
    RegistryLine {
        line: u32,
        problem: RegistryLineItem,
    },
    /// A file of PuTTY's folder of sessions could not be read.
    Unreadable { detail: String },
    /// It is not XML: what the XML reader said.
    NotXml { detail: String },
    /// It is XML, but its root is not WinSSHTerm's.
    NotWinSshTerm { root: String },
}

/// What is wrong with a line of a registry export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RegistryLineItem {
    NotUtf16,
    KeyNotClosed { text: String },
    NotAValue,
    StringNotEnded { name: String },
    NotADword { name: String },
}

impl From<RegistryExportProblem> for RegistryLineItem {
    fn from(problem: RegistryExportProblem) -> Self {
        match problem {
            RegistryExportProblem::NotUtf16 => Self::NotUtf16,
            RegistryExportProblem::KeyNotClosed { line } => Self::KeyNotClosed { text: line },
            RegistryExportProblem::NotAValue => Self::NotAValue,
            RegistryExportProblem::StringNotEnded { name } => Self::StringNotEnded { name },
            RegistryExportProblem::NotADword { name } => Self::NotADword { name },
        }
    }
}

impl From<PuttySessionsError> for ImportProblemItem {
    fn from(error: PuttySessionsError) -> Self {
        match error {
            PuttySessionsError::NotARegistryExport => Self::NotARegistryExport,
            PuttySessionsError::RegistryExport { line: at, problem } => Self::RegistryLine {
                line: line(at),
                problem: problem.into(),
            },
            PuttySessionsError::Unreadable { message, .. } => Self::Unreadable { detail: message },
        }
    }
}

impl From<WinSshTermError> for ImportProblemItem {
    fn from(error: WinSshTermError) -> Self {
        match error {
            WinSshTermError::NotXml(detail) => Self::NotXml { detail },
            WinSshTermError::NotWinSshTerm(root) => Self::NotWinSshTerm { root },
        }
    }
}

fn not_importable(file: &Path, problem: ImportProblemItem) -> CommandError {
    crate::reasons::unreadable(crate::reasons::ReasonItem::NotImportable {
        file: file.display().to_string(),
        problem,
    })
}

fn read(source: ImportSourceItem, file: &Path) -> CmdResult<ConnectionImport> {
    let io = |error: std::io::Error| crate::reasons::unreadable(crate::reasons::io(file, &error));
    let folder = source.folder();
    match source {
        ImportSourceItem::Openssh => {
            let text = std::fs::read_to_string(file).map_err(io)?;
            Ok(import_openssh(&text, folder))
        }
        ImportSourceItem::Putty => {
            let mut notes = Vec::new();
            let sessions = if file.is_dir() {
                putty_sessions_from_dir(file)
            } else {
                let bytes = std::fs::read(file).map_err(io)?;
                putty_sessions_from_reg(&bytes, &mut notes)
            };
            let sessions = sessions.map_err(|error| match &error {
                PuttySessionsError::Unreadable { path, .. } => {
                    not_importable(&path.clone(), error.into())
                }
                PuttySessionsError::NotARegistryExport
                | PuttySessionsError::RegistryExport { .. } => not_importable(file, error.into()),
            })?;
            let mut found = import_putty(&sessions, folder);
            notes.append(&mut found.notes);
            found.notes = notes;
            Ok(found)
        }
        ImportSourceItem::Winsshterm => {
            let text = std::fs::read_to_string(file).map_err(io)?;
            import_winsshterm(&text, folder).map_err(|error| not_importable(file, error.into()))
        }
    }
}

fn preview(file: &Path, folder: &str, found: &ConnectionImport) -> ImportPreviewItem {
    ImportPreviewItem {
        file: file.display().to_string(),
        folder: folder.to_owned(),
        servers: found
            .servers
            .iter()
            .map(|server| ImportServerItem {
                id: server.id.as_str().to_owned(),
                alias: server.alias.clone(),
                line: server.line.map(line),
                host: server.server.host.clone(),
                user: server.server.user.clone(),
                port: server.server.port,
                profile: server
                    .server
                    .tunnel
                    .clone()
                    .filter(|profile| !profile.is_empty()),
            })
            .collect(),
        profiles: found
            .profiles
            .iter()
            .map(|profile| {
                let way = profile.profile.way_as_written();
                ImportProfileItem {
                    name: profile.name.clone(),
                    hops: way
                        .proxy
                        .iter()
                        .map(|proxy| proxy.host.clone())
                        .chain(way.hops.iter().map(|hop| hop.host.clone()))
                        .collect(),
                }
            })
            .collect(),
        notes: found
            .notes
            .iter()
            .map(|note| ImportNoteItem {
                line: note.line.map(line),
                host: note.host.clone(),
                reason: note.reason.clone().into(),
            })
            .collect(),
    }
}

/// What importing `path` of `source` (its default when empty) would write, and the report of
/// what it would not import. Nothing is written.
#[command]
pub async fn import_preview(
    source: ImportSourceItem,
    path: String,
) -> CmdResult<ImportPreviewItem> {
    let file = chosen(source, &path)?;
    let found = read(source, &file)?;
    Ok(preview(&file, source.folder(), &found))
}

/// Imports `path` of `source` (read again, as it is now) into the personal folder: the servers
/// under `servers/<source>/`, the profiles under `tunnels/<source>/`. A file already there is
/// kept.
#[command]
pub async fn import_write(
    source: ImportSourceItem,
    path: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ImportWrittenItem> {
    let file = chosen(source, &path)?;
    let found = read(source, &file)?;
    let sessions = sessions(&state)?;
    let done = sessions.reloaded_core()?.import_connections(&found);
    sessions.reloaded_core()?;
    let shown = |paths: Vec<PathBuf>| paths.iter().map(|p| p.display().to_string()).collect();
    Ok(ImportWrittenItem {
        folder: source.folder().to_owned(),
        written: shown(done.written),
        kept: shown(done.kept),
        cleared: cleared_items(&done.cleared),
        passwords_left: done.passwords_left,
        failed: done
            .failed
            .into_iter()
            .map(|(path, error)| ImportFailedItem {
                path: path.display().to_string(),
                error: not_written(error),
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem_of(source: ImportSourceItem, bytes: &[u8]) -> ImportProblemItem {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let file = std::env::temp_dir().join(format!(
            "spelaion-import-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&file, bytes).unwrap();
        let result = read(source, &file);
        std::fs::remove_file(&file).unwrap();
        match result {
            Err(CommandError::Unreadable {
                reason:
                    crate::reasons::ReasonItem::NotImportable {
                        file: named,
                        problem,
                    },
            }) => {
                assert_eq!(named, file.display().to_string());
                problem
            }
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("imported"),
        }
    }

    #[test]
    fn a_file_that_is_not_the_source_s_says_why_as_a_value_not_an_english_sentence() {
        assert_eq!(
            problem_of(ImportSourceItem::Putty, b"<WinSSHTerm Version='1'/>"),
            ImportProblemItem::NotARegistryExport
        );
        assert_eq!(
            problem_of(
                ImportSourceItem::Putty,
                b"REGEDIT4\n\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\web]\n\"PortNumber\"=dword:zz\n"
            ),
            ImportProblemItem::RegistryLine {
                line: 4,
                problem: RegistryLineItem::NotADword {
                    name: "PortNumber".into()
                }
            }
        );
        assert_eq!(
            problem_of(ImportSourceItem::Winsshterm, b"<Connections/>"),
            ImportProblemItem::NotWinSshTerm {
                root: "Connections".into()
            }
        );
        assert!(matches!(
            problem_of(
                ImportSourceItem::Winsshterm,
                b"Windows Registry Editor Version 5.00"
            ),
            ImportProblemItem::NotXml { .. }
        ));
    }

    #[test]
    fn the_preview_names_servers_profiles_and_what_is_not_imported_by_line() {
        let found = import_openssh(
            "Host bastion\n  HostName b.example\n  User ops\n\nHost web\n  HostName w.example\n  \
             ProxyJump bastion\n  Port 2222\n  Compression yes\n\nMatch host *\n  User x\n",
            "openssh",
        );
        let shown = preview(&PathBuf::from("/home/ana/.ssh/config"), "openssh", &found);
        let web = shown
            .servers
            .iter()
            .find(|server| server.alias == "web")
            .expect("web");
        assert_eq!(web.host, "w.example");
        assert_eq!(web.port, Some(2222));
        assert_eq!(web.line, Some(5));
        assert!(web.profile.is_some(), "{web:?}");
        assert_eq!(shown.profiles.len(), 1);
        assert_eq!(shown.profiles[0].hops, ["b.example"]);
        // The report's lines are values, the file's words as written (SSH-248).
        assert!(
            shown.notes.contains(&ImportNoteItem {
                line: Some(9),
                host: None,
                reason: NoteReasonItem::NoField {
                    written: "Compression yes".into(),
                    block: OpensshBlockItem::Host {
                        patterns: "web".into()
                    },
                },
            }),
            "{:?}",
            shown.notes
        );
        assert!(
            shown.notes.contains(&ImportNoteItem {
                line: Some(11),
                host: None,
                reason: NoteReasonItem::MatchBlock,
            }),
            "{:?}",
            shown.notes
        );
    }

    #[test]
    fn a_file_not_written_says_why_as_a_value_not_an_english_sentence() {
        assert_eq!(
            not_written(ImportWriteError::ProfileNotWritten {
                profile: "openssh/via-b".into()
            }),
            CommandError::NotSaved {
                reason: ReasonItem::ImportProfileNotWritten {
                    profile: "openssh/via-b".into()
                }
            }
        );
        assert_eq!(
            not_written(ImportWriteError::Server(
                spelaionssh_config::SaveError::InvalidId {
                    id: "putty/con".into(),
                    reason: spelaionssh_config::IdProblem::Reserved,
                }
            )),
            CommandError::Refused {
                reason: crate::refusals::RefusalItem::InvalidId {
                    id: "putty/con".into(),
                    problem: IdProblemItem::Reserved,
                }
            }
        );
    }

    #[test]
    fn a_profiles_proxy_comes_before_its_hops_in_the_preview() {
        let reg = "Windows Registry Editor Version 5.00\n\n\
                   [HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\app]\n\
                   \"HostName\"=\"app.example.test\"\n\"ProxyMethod\"=dword:00000002\n\
                   \"ProxyHost\"=\"socks.example.test\"\n";
        let sessions = putty_sessions_from_reg(reg.as_bytes(), &mut Vec::new()).unwrap();
        let found = import_putty(&sessions, "putty");
        let shown = preview(&PathBuf::from("sessions.reg"), "putty", &found);
        assert_eq!(shown.profiles[0].hops, ["socks.example.test"]);
        assert_eq!(shown.servers[0].line, Some(3));
    }

    #[test]
    fn without_a_path_each_source_reads_its_own_place() {
        let home = std::env::home_dir().expect("home");
        assert_eq!(
            chosen(ImportSourceItem::Openssh, " ").unwrap(),
            home.join(".ssh/config")
        );
        assert_eq!(
            chosen(ImportSourceItem::Winsshterm, "").unwrap(),
            home.join("Documents/WinSSHTerm/config/connections.xml")
        );
        // On Windows PuTTY's sessions are in the registry: the person exports them.
        assert_eq!(chosen(ImportSourceItem::Putty, "").is_err(), cfg!(windows));
        assert_eq!(
            chosen(ImportSourceItem::Putty, "/x/sessions.reg").unwrap(),
            PathBuf::from("/x/sessions.reg")
        );
    }
}
