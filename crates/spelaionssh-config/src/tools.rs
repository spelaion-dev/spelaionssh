//! External tools (ADR-018, CONN-8, SSH-127): a named way to open a server in another program.
//!
//! Only the person chooses a program. A tool is one the app brings (`rdp`, `vnc`, `browser`,
//! each starting what the person's system has for it) or one the person wrote in their own
//! `ssh/tools.toml`. A server's file and a `_folder.toml` name tools, never programs; a
//! `tools.toml` inside a repository is never read (`spelaionssh check` refuses it).
//!
//! A tool's arguments are a list, each of which may hold placeholders for the server's values:
//! `{name}`, `{host}`, `{port}`, `{user}`, `{tags}`, and for a web page `{scheme}` and `{path}`.
//! There is none for a secret.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::invalid::{ArgumentProblem, ToolsProblem, WebPathProblem};
use crate::model::SCHEMA_VERSION;
use crate::problem::{FileProblem, ProblemKind};

/// The person's tools, under the personal folder.
pub const TOOLS_FILE: &str = "ssh/tools.toml";

/// Seconds a tool that runs before connecting may take when its definition says none.
pub const DEFAULT_TIME_LIMIT: u32 = 60;

/// The most seconds a tool that runs before connecting may be given.
pub const MAX_TIME_LIMIT: u32 = 3600;

/// The placeholders a tool's argument may hold.
pub const PLACEHOLDERS: [&str; 7] = ["name", "host", "port", "user", "tags", "scheme", "path"];

/// The longest page path a server may name.
pub const MAX_WEB_PATH: usize = 2048;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolsFile {
    schema_version: u32,
    #[serde(default)]
    tool: Vec<ToolEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolEntry {
    name: String,
    /// A program's path, or its name to find on the `PATH`.
    program: String,
    #[serde(default)]
    args: Vec<String>,
    /// The server's port it reaches when the server's file names none.
    #[serde(default)]
    port: Option<u16>,
    /// Seconds it may run when it runs before a session connects.
    #[serde(default)]
    time_limit: Option<u32>,
}

/// A tool: what program it starts, with which arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDefinition {
    pub name: String,
    /// A path, or a name to find on the `PATH` (on Windows, with `PATHEXT`).
    pub program: String,
    /// Each one argument, placeholders included.
    pub args: Vec<String>,
    /// The server's port it reaches when the server's file names none; `None` for a tool that
    /// reaches no port of the server.
    pub port: Option<u16>,
    /// One the app brings, rather than one of the person's.
    pub built_in: bool,
    /// The program hands the server to another and returns at once (a system's opener of
    /// URLs): a forward made for it stays until the person closes it, not until it ends.
    pub detaches: bool,
    /// Seconds it may run when it runs before a session connects (ADR-018): past them it is
    /// stopped, and the connection does not start.
    pub time_limit: u32,
}

/// `ssh/tools.toml` as loaded, with the app's own tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ToolsState {
    Loaded(Vec<ToolDefinition>),
    /// It does not load: only the app's own tools are there until it does.
    Broken(FileProblem),
}

impl ToolsState {
    /// The tool called `name`: the person's, which can redefine one the app brings, else the
    /// app's.
    pub(crate) fn find(&self, name: &str) -> Option<ToolDefinition> {
        let own = match self {
            ToolsState::Loaded(tools) => tools.iter().find(|tool| tool.name == name).cloned(),
            ToolsState::Broken(_) => None,
        };
        own.or_else(|| built_in().into_iter().find(|tool| tool.name == name))
    }

    /// Every tool there is, the person's first, for the window's lists.
    pub(crate) fn all(&self) -> Vec<ToolDefinition> {
        let mut tools = match self {
            ToolsState::Loaded(tools) => tools.clone(),
            ToolsState::Broken(_) => Vec::new(),
        };
        for tool in built_in() {
            if !tools.iter().any(|own| own.name == tool.name) {
                tools.push(tool);
            }
        }
        tools
    }

    pub(crate) fn problem(&self) -> Option<&FileProblem> {
        match self {
            ToolsState::Broken(problem) => Some(problem),
            ToolsState::Loaded(_) => None,
        }
    }
}

/// Whether `name` can name a tool: lower-case letters, digits, `-` and `_`.
pub fn valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// What is wrong with `argument`'s placeholders: an unknown one, a `{` left open, or one that
/// would hand over a secret.
pub fn argument_problem(argument: &str) -> Option<ArgumentProblem> {
    let mut rest = argument;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            return Some(ArgumentProblem::Unclosed {
                argument: argument.to_owned(),
            });
        };
        let name = &after[..close];
        if !PLACEHOLDERS.contains(&name) {
            let secret = ["password", "secret", "passphrase", "key", "token"]
                .iter()
                .any(|word| name.to_ascii_lowercase().contains(word));
            let name = name.to_owned();
            return Some(if secret {
                ArgumentProblem::Secret { name }
            } else {
                ArgumentProblem::NotAPlaceholder { name }
            });
        }
        rest = &after[close + 1..];
    }
    None
}

pub(crate) fn load_tools(personal: &Path) -> ToolsState {
    let file = personal.join(TOOLS_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return ToolsState::Loaded(Vec::new());
        }
        Err(error) => {
            return ToolsState::Broken(FileProblem::new(
                &file,
                ProblemKind::Unreadable,
                format!("it could not be read: {error}"),
            ));
        }
    };
    if let Err(problem) = crate::model::check_version(&file, &text) {
        return ToolsState::Broken(problem);
    }
    let parsed: ToolsFile = match toml::from_str(&text) {
        Ok(parsed) => parsed,
        Err(error) => return ToolsState::Broken(FileProblem::from_toml(&file, &text, &error)),
    };
    debug_assert_eq!(parsed.schema_version, SCHEMA_VERSION);
    let own: Vec<OwnTool> = parsed.tool.into_iter().map(OwnTool::from).collect();
    if let Some(problem) = own_tools_problem(&own) {
        return ToolsState::Broken(FileProblem::new(
            &file,
            ProblemKind::Invalid,
            problem.to_string(),
        ));
    }
    ToolsState::Loaded(
        own.into_iter()
            .map(|tool| ToolDefinition {
                name: tool.name.trim().to_owned(),
                program: tool.program.trim().to_owned(),
                args: tool.args,
                port: tool.port.filter(|port| *port > 0),
                built_in: false,
                detaches: false,
                time_limit: tool.time_limit.unwrap_or(DEFAULT_TIME_LIMIT),
            })
            .collect(),
    )
}

/// One of the person's own tools, as their `ssh/tools.toml` writes it: what Settings' Tools
/// shows and saves (SSH-128).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnTool {
    pub name: String,
    /// A program's path, or its name to find on the `PATH`.
    pub program: String,
    /// Each one argument, placeholders included.
    pub args: Vec<String>,
    /// The server's port it reaches when the server's file names none.
    pub port: Option<u16>,
    /// Seconds it may run when it runs before a session connects; the default when `None`.
    pub time_limit: Option<u32>,
}

impl From<ToolEntry> for OwnTool {
    fn from(entry: ToolEntry) -> Self {
        Self {
            name: entry.name,
            program: entry.program,
            args: entry.args,
            port: entry.port,
            time_limit: entry.time_limit,
        }
    }
}

/// What is wrong with a list of the person's tools, the first thing found: a name a tool cannot
/// have or one given twice, no program, a placeholder that is not one (or a secret), or a time
/// limit out of range.
fn own_tools_problem(tools: &[OwnTool]) -> Option<ToolsProblem> {
    let mut names: Vec<&str> = Vec::new();
    for tool in tools {
        let name = tool.name.trim();
        if !valid_tool_name(name) {
            return Some(ToolsProblem::ToolName {
                name: name.to_owned(),
            });
        }
        if tool.program.trim().is_empty() {
            return Some(ToolsProblem::NoProgram {
                name: name.to_owned(),
            });
        }
        if tool.program.chars().any(char::is_control) {
            return Some(ToolsProblem::ProgramControlCharacter {
                name: name.to_owned(),
            });
        }
        if let Some(problem) = tool.args.iter().find_map(|arg| argument_problem(arg)) {
            return Some(ToolsProblem::Argument {
                name: name.to_owned(),
                problem,
            });
        }
        if names.contains(&name) {
            return Some(ToolsProblem::DefinedTwice {
                name: name.to_owned(),
            });
        }
        let time_limit = tool.time_limit.unwrap_or(DEFAULT_TIME_LIMIT);
        if !(1..=MAX_TIME_LIMIT).contains(&time_limit) {
            return Some(ToolsProblem::TimeLimit {
                name: name.to_owned(),
                max: MAX_TIME_LIMIT,
            });
        }
        names.push(name);
    }
    None
}

/// The person's own tools, as their `ssh/tools.toml` writes them: none when there is no file.
pub fn read_own_tools(personal: &Path) -> Result<Vec<OwnTool>, FileProblem> {
    let file = personal.join(TOOLS_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(FileProblem::new(
                &file,
                ProblemKind::Unreadable,
                format!("it could not be read: {error}"),
            ));
        }
    };
    crate::model::check_version(&file, &text)?;
    let parsed: ToolsFile =
        toml::from_str(&text).map_err(|error| FileProblem::from_toml(&file, &text, &error))?;
    Ok(parsed.tool.into_iter().map(OwnTool::from).collect())
}

/// Why the person's tools were not saved.
#[derive(Debug, thiserror::Error)]
pub enum ToolsWriteError {
    /// What was given is not a list of tools the file can hold.
    #[error("{0}")]
    Invalid(ToolsProblem),
    /// The file there does not load: it is never overwritten.
    #[error("{0}")]
    Broken(FileProblem),
    #[error("{file} could not be written: {source}")]
    Io {
        file: std::path::PathBuf,
        source: io::Error,
    },
}

/// Saves the person's own tools in their `ssh/tools.toml`, created if missing: its `[[tool]]`
/// list becomes `tools`, checked as loading checks it, and every comment outside that list is
/// kept. A file that does not load is refused, never overwritten. Only the person's folder is
/// written: a team folder never defines a tool (ADR-018).
pub fn save_own_tools(personal: &Path, tools: &[OwnTool]) -> Result<(), ToolsWriteError> {
    if let Some(problem) = own_tools_problem(tools) {
        return Err(ToolsWriteError::Invalid(problem));
    }
    let file = personal.join(TOOLS_FILE);
    let io_error = |source| ToolsWriteError::Io {
        file: file.clone(),
        source,
    };
    if let ToolsState::Broken(problem) = load_tools(personal) {
        return Err(ToolsWriteError::Broken(problem));
    }
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(io_error(error)),
    };
    let mut document: toml_edit::DocumentMut =
        text.parse().map_err(|error: toml_edit::TomlError| {
            ToolsWriteError::Broken(FileProblem::new(
                &file,
                ProblemKind::Invalid,
                error.message().to_owned(),
            ))
        })?;
    if !document.contains_key("schema_version") {
        document["schema_version"] = toml_edit::value(i64::from(SCHEMA_VERSION));
    }
    document.remove("tool");
    if !tools.is_empty() {
        let mut entries = toml_edit::ArrayOfTables::new();
        for tool in tools {
            let mut table = toml_edit::Table::new();
            table["name"] = toml_edit::value(tool.name.trim());
            table["program"] = toml_edit::value(tool.program.trim());
            let mut args = toml_edit::Array::new();
            for arg in &tool.args {
                args.push(arg.as_str());
            }
            table["args"] = toml_edit::value(args);
            if let Some(port) = tool.port.filter(|port| *port > 0) {
                table["port"] = toml_edit::value(i64::from(port));
            }
            if let Some(time_limit) = tool.time_limit {
                table["time_limit"] = toml_edit::value(i64::from(time_limit));
            }
            entries.push(table);
        }
        document["tool"] = toml_edit::Item::ArrayOfTables(entries);
    }
    let written = document.to_string();
    // What is written must load back as what was given, or nothing is written.
    let back: ToolsFile = toml::from_str(&written).map_err(|error| {
        ToolsWriteError::Invalid(ToolsProblem::WouldNotReadBack {
            detail: error.message().to_owned(),
        })
    })?;
    debug_assert_eq!(back.tool.len(), tools.len());
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    crate::atomic::replace(&file, written.as_bytes()).map_err(io_error)
}

/// What is wrong with a page's path a server names for its tool (`{path}`): it starts with
/// `/`, is at most [`MAX_WEB_PATH`] long, and holds only what a web address may (letters,
/// digits and `-._~!$&'()*+,;=:@/?#%`), so no space, quote, backslash or control character
/// ever reaches a program's argument.
pub fn web_path_problem(path: &str) -> Option<WebPathProblem> {
    if !path.starts_with('/') {
        return Some(WebPathProblem::NoLeadingSlash {
            path: path.to_owned(),
        });
    }
    if path.len() > MAX_WEB_PATH {
        return Some(WebPathProblem::TooLong { max: MAX_WEB_PATH });
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || "-._~!$&'()*+,;=:@/?#%".contains(c);
    path.chars()
        .find(|c| !allowed(*c))
        .map(|character| WebPathProblem::Character {
            path: path.to_owned(),
            character,
        })
}

/// The server's port a tool reaches when the server's file names none: the tool's own, and for
/// a web page (the tool's own port is 80) over `https`, 443.
pub(crate) fn default_port(
    definition: Option<&ToolDefinition>,
    scheme: crate::model::ToolScheme,
) -> Option<u16> {
    let port = definition.and_then(|definition| definition.port);
    match (scheme, port) {
        (crate::model::ToolScheme::Https, Some(80)) => Some(443),
        (crate::model::ToolScheme::Https | crate::model::ToolScheme::Http, port) => port,
    }
}

/// The web page the app's browser opens.
const WEB_ADDRESS: &str = "{scheme}://{host}:{port}{path}";

/// The tools the app brings, as this system starts them.
pub fn built_in() -> Vec<ToolDefinition> {
    let tool =
        |name: &str, program: &str, args: &[&str], port: u16, detaches: bool| ToolDefinition {
            name: name.into(),
            program: program.into(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            port: Some(port),
            built_in: true,
            detaches,
            time_limit: DEFAULT_TIME_LIMIT,
        };
    if cfg!(windows) {
        vec![
            tool("rdp", "mstsc.exe", &["/v:{host}:{port}"], 3389, true),
            tool("vnc", "vncviewer.exe", &["{host}::{port}"], 5900, false),
            // The system's handler of web addresses, which returns at once.
            tool(
                "browser",
                "rundll32.exe",
                &["url.dll,FileProtocolHandler", WEB_ADDRESS],
                80,
                true,
            ),
        ]
    } else if cfg!(target_os = "macos") {
        vec![
            tool(
                "rdp",
                "open",
                &["rdp://full%20address=s:{host}:{port}"],
                3389,
                true,
            ),
            tool("vnc", "open", &["vnc://{host}:{port}"], 5900, true),
            tool("browser", "open", &[WEB_ADDRESS], 80, true),
        ]
    } else {
        vec![
            tool("rdp", "xfreerdp", &["/v:{host}:{port}"], 3389, false),
            tool("vnc", "vncviewer", &["{host}::{port}"], 5900, false),
            tool("browser", "xdg-open", &[WEB_ADDRESS], 80, true),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_checked_and_no_secret_is_one() {
        assert_eq!(argument_problem("/v:{host}:{port}"), None);
        assert_eq!(argument_problem("--title={name} [{tags}] as {user}"), None);
        assert!(
            argument_problem("{password}")
                .unwrap()
                .to_string()
                .contains("no secret")
        );
        assert!(
            argument_problem("{PassPhrase}")
                .unwrap()
                .to_string()
                .contains("no secret")
        );
        assert!(
            argument_problem("{hostname}")
                .unwrap()
                .to_string()
                .contains("not a placeholder")
        );
        assert!(
            argument_problem("{host")
                .unwrap()
                .to_string()
                .contains("not closed")
        );
        for name in ["rdp", "my-tool_2"] {
            assert!(valid_tool_name(name), "{name}");
        }
        for name in ["", "RDP", "a b", "a;b", "../x"] {
            assert!(!valid_tool_name(name), "{name}");
        }
        for tool in built_in() {
            assert!(tool.args.iter().all(|arg| argument_problem(arg).is_none()));
        }
    }
}
