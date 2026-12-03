//! External tools (ADR-018, CONN-8, SSH-127): a named way to open a server in another program.
//!
//! Only the person chooses a program. A tool is one the app brings (`rdp`, `vnc`, `browser`,
//! each starting what the person's system has for it) or one the person wrote in their own
//! `ssh/tools.toml`. A server's file and a `_folder.toml` name tools, never programs; a
//! `tools.toml` inside a repository is never read (`spelaionssh check` refuses it).
//!
//! A tool's arguments are a list, each of which may hold placeholders for the server's values:
//! `{name}`, `{host}`, `{port}`, `{user}` and `{tags}`. There is none for a secret.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::model::SCHEMA_VERSION;
use crate::problem::{FileProblem, ProblemKind};

/// The person's tools, under the personal folder.
pub const TOOLS_FILE: &str = "ssh/tools.toml";

/// Seconds a tool that runs before connecting may take when its definition says none.
pub const DEFAULT_TIME_LIMIT: u32 = 60;

/// The most seconds a tool that runs before connecting may be given.
pub const MAX_TIME_LIMIT: u32 = 3600;

/// The placeholders a tool's argument may hold.
pub const PLACEHOLDERS: [&str; 5] = ["name", "host", "port", "user", "tags"];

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
pub fn argument_problem(argument: &str) -> Option<String> {
    let mut rest = argument;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            return Some(format!("`{argument}`: a `{{` is not closed"));
        };
        let name = &after[..close];
        if !PLACEHOLDERS.contains(&name) {
            let secret = ["password", "secret", "passphrase", "key", "token"]
                .iter()
                .any(|word| name.to_ascii_lowercase().contains(word));
            return Some(if secret {
                format!("`{{{name}}}`: no secret is ever handed to a tool")
            } else {
                format!(
                    "`{{{name}}}` is not a placeholder: {{name}}, {{host}}, {{port}}, {{user}} or \
                     {{tags}}"
                )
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
    let mut tools = Vec::new();
    for entry in parsed.tool {
        let name = entry.name.trim().to_owned();
        let invalid = |message: String| {
            ToolsState::Broken(FileProblem::new(&file, ProblemKind::Invalid, message))
        };
        if !valid_tool_name(&name) {
            return invalid(format!(
                "`{name}` cannot name a tool: lower-case letters, digits, `-` and `_`"
            ));
        }
        if entry.program.trim().is_empty() {
            return invalid(format!("the tool `{name}` names no program"));
        }
        if let Some(problem) = entry.args.iter().find_map(|arg| argument_problem(arg)) {
            return invalid(format!("the tool `{name}`: {problem}"));
        }
        if tools.iter().any(|tool: &ToolDefinition| tool.name == name) {
            return invalid(format!("the tool `{name}` is defined twice"));
        }
        let time_limit = entry.time_limit.unwrap_or(DEFAULT_TIME_LIMIT);
        if !(1..=MAX_TIME_LIMIT).contains(&time_limit) {
            return invalid(format!(
                "the tool `{name}`: `time_limit` is seconds, from 1 to {MAX_TIME_LIMIT}"
            ));
        }
        tools.push(ToolDefinition {
            name,
            program: entry.program.trim().to_owned(),
            args: entry.args,
            port: entry.port.filter(|port| *port > 0),
            built_in: false,
            detaches: false,
            time_limit,
        });
    }
    ToolsState::Loaded(tools)
}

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
                &["url.dll,FileProtocolHandler", "http://{host}:{port}/"],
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
            tool("browser", "open", &["http://{host}:{port}/"], 80, true),
        ]
    } else {
        vec![
            tool("rdp", "xfreerdp", &["/v:{host}:{port}"], 3389, false),
            tool("vnc", "vncviewer", &["{host}::{port}"], 5900, false),
            tool("browser", "xdg-open", &["http://{host}:{port}/"], 80, true),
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
                .contains("no secret")
        );
        assert!(
            argument_problem("{PassPhrase}")
                .unwrap()
                .contains("no secret")
        );
        assert!(
            argument_problem("{hostname}")
                .unwrap()
                .contains("not a placeholder")
        );
        assert!(argument_problem("{host").unwrap().contains("not closed"));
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
