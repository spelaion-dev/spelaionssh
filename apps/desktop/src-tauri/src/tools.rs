//! External tools in the window (SSH-128, CONN-8, ADR-018): a server opened in Remote Desktop,
//! a VNC viewer, the browser or a tool of the person's, through a forward on its route when it
//! has one. Every decision is the core's and the configuration's: which tools a server names,
//! what each starts, with which values, and whether its program is on this machine. These
//! commands carry the person's choice there and the core's state back, and Settings' Tools
//! saves the person's own `ssh/tools.toml` through the configuration, which checks it.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    Config, ConnectionKey, OwnTool, ToolDefinition, ToolsWriteError, personal_folder,
    read_own_tools, save_own_tools,
};
use spelaionssh_core::tools::{
    ToolAvailability, ToolEvent, ToolId, ToolState, ToolSummary, tool_availability,
};
use spelaionssh_desktop_macros::command;
use tauri::{AppHandle, State, WebviewWindow};
use tauri_specta::Event;

use crate::connections::ConnectionKeyItem;
use crate::error::{CmdResult, CommandError};
use crate::forwards::ForwardIdItem;
use crate::problems::FileProblemItem;
use crate::sessions::Sessions;

/// A started tool's id on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct ToolIdItem(#[specta(type = u32)] pub u64);

/// A started tool's lifecycle, as the core has it (`ToolState`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolStateItem {
    /// Its route and its forward are being opened.
    Starting,
    /// Its program runs; `forward` is the forward that carries it, when there is one.
    Running {
        forward: Option<ForwardIdItem>,
    },
    /// Its program ended with this exit code (`null`: stopped, or a code the system has not).
    Ended {
        code: Option<i32>,
    },
    Failed {
        message: String,
    },
}

impl From<ToolState> for ToolStateItem {
    fn from(state: ToolState) -> Self {
        match state {
            ToolState::Starting => Self::Starting,
            ToolState::Running { forward } => Self::Running {
                forward: forward.map(|id| ForwardIdItem(id.0)),
            },
            ToolState::Ended { code } => Self::Ended { code },
            ToolState::Failed { message } => Self::Failed { message },
        }
    }
}

/// A started tool, as the window lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ToolRunItem {
    pub id: ToolIdItem,
    pub key: ConnectionKeyItem,
    /// The tool's name, as the server's file names it.
    pub tool: String,
    pub state: ToolStateItem,
}

impl From<ToolSummary> for ToolRunItem {
    fn from(summary: ToolSummary) -> Self {
        Self {
            id: ToolIdItem(summary.id.0),
            key: ConnectionKeyItem::from(&summary.connection),
            tool: summary.tool,
            state: summary.state.into(),
        }
    }
}

/// Whether this machine can start a tool (`ToolAvailability`): never a reason to hide it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolSetupItem {
    Ready,
    /// No tool of that name: neither the person's `ssh/tools.toml` nor the app has one.
    NotSetUp,
    /// Defined, but its program is not on this machine.
    ProgramMissing {
        program: String,
    },
}

impl From<ToolAvailability> for ToolSetupItem {
    fn from(availability: ToolAvailability) -> Self {
        match availability {
            ToolAvailability::Ready => Self::Ready,
            ToolAvailability::NotSetUp => Self::NotSetUp,
            ToolAvailability::ProgramMissing { program } => Self::ProgramMissing { program },
        }
    }
}

/// One tool a server names, for its menu, the palette and the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerToolItem {
    pub name: String,
    /// It opens when the server is opened, instead of a terminal.
    pub opens: bool,
    /// One the app brings (`rdp`, `vnc`, `browser`), which the page names in its language.
    pub built_in: bool,
    pub setup: ToolSetupItem,
}

/// The tools of every server of a listing, each looked up once: what each name starts and
/// whether its program is here.
pub(crate) struct ToolLookup {
    tools: Vec<(ToolDefinition, ToolSetupItem)>,
}

impl ToolLookup {
    pub(crate) fn of(config: &Config) -> Self {
        Self {
            tools: config
                .tools()
                .into_iter()
                .map(|definition| {
                    let setup = tool_availability(Some(&definition)).into();
                    (definition, setup)
                })
                .collect(),
        }
    }

    /// A server's tools as its merged files name them, in order.
    pub(crate) fn server_tools(&self, uses: &[spelaionssh_config::ToolUse]) -> Vec<ServerToolItem> {
        uses.iter()
            .map(|tool| {
                let name = tool.name.trim().to_owned();
                let found = self
                    .tools
                    .iter()
                    .find(|(definition, _)| definition.name == name);
                ServerToolItem {
                    opens: tool.open.unwrap_or(false),
                    built_in: found.is_some_and(|(definition, _)| definition.built_in),
                    setup: found.map_or(ToolSetupItem::NotSetUp, |(_, setup)| setup.clone()),
                    name,
                }
            })
            .collect()
    }
}

/// One of the person's own tools, as Settings' Tools edits it (`OwnTool`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OwnToolItem {
    pub name: String,
    /// A program's path, or its name to find on the `PATH`.
    pub program: String,
    /// Each one argument, placeholders included.
    pub args: Vec<String>,
    pub port: Option<u16>,
    /// Seconds it may run before a session connects; `null` for the default.
    pub time_limit: Option<u32>,
}

impl From<OwnTool> for OwnToolItem {
    fn from(tool: OwnTool) -> Self {
        Self {
            name: tool.name,
            program: tool.program,
            args: tool.args,
            port: tool.port,
            time_limit: tool.time_limit,
        }
    }
}

impl From<OwnToolItem> for OwnTool {
    fn from(tool: OwnToolItem) -> Self {
        Self {
            name: tool.name,
            program: tool.program,
            args: tool.args,
            port: tool.port,
            time_limit: tool.time_limit,
        }
    }
}

/// A tool there is, for Settings' Tools and the server editor: what it starts and whether it
/// can start here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinitionItem {
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    /// The server's port it reaches when a server names none.
    pub port: Option<u16>,
    pub built_in: bool,
    pub setup: ToolSetupItem,
}

/// Settings' Tools: the person's own tools as their file writes them, and every tool there is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolsPageItem {
    /// `[]` while the file does not load: `problem` says why.
    pub own: Vec<OwnToolItem>,
    /// Every tool, the person's first, then the app's they do not redefine.
    pub all: Vec<ToolDefinitionItem>,
    pub problem: Option<FileProblemItem>,
}

/// A started tool changed, told to every window.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ToolChanged {
    pub id: ToolIdItem,
    pub state: ToolStateItem,
}

/// The finished tools were cleared, told to every window: each lists them again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ToolsCleared;

/// Tells every window of every change of the started tools, in order.
pub fn announce_to(sessions: &Sessions, app: AppHandle) {
    let mut events = sessions.core().tools().subscribe();
    tauri::async_runtime::spawn(async move {
        while let Some(ToolEvent { id, state }) = events.recv().await {
            let _ = ToolChanged {
                id: ToolIdItem(id.0),
                state: state.into(),
            }
            .emit(&app);
        }
    });
}

fn sessions<'a>(state: &'a State<'_, Option<Sessions>>) -> CmdResult<&'a Sessions> {
    state.as_ref().ok_or(CommandError::NoPersonalFolder)
}

/// Every started tool, oldest first.
#[command]
pub async fn tools_list(state: State<'_, Option<Sessions>>) -> CmdResult<Vec<ToolRunItem>> {
    Ok(sessions(&state)?
        .core()
        .tools()
        .list()
        .into_iter()
        .map(ToolRunItem::from)
        .collect())
}

/// Opens a server in one of its tools, as the person asked from its menu, the palette or by
/// opening it: the core reloads the files, refuses what it must (an untrusted or changed team
/// server, a tool not set up, a program not on this machine) and starts it, its route's
/// questions in this window. Returns at once, `Starting`.
#[command]
pub async fn tool_start(
    key: ConnectionKeyItem,
    tool: String,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ToolIdItem> {
    let sessions = sessions(&state)?;
    let core = sessions.reloaded_core()?;
    let key: ConnectionKey = key.into();
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, key.id.to_string());
    let id = core
        .start_tool(&key, &tool, interaction)
        .await
        .map_err(|detail| CommandError::NotOpened { detail })?;
    Ok(ToolIdItem(id.0))
}

/// Stops a started tool: its program is ended and its forward closed.
#[command]
pub async fn tool_stop(id: ToolIdItem, state: State<'_, Option<Sessions>>) -> CmdResult<()> {
    sessions(&state)?.core().tools().stop(ToolId(id.0));
    Ok(())
}

/// Forgets the tools that ended or failed, in every window. Returns how many.
#[command]
pub async fn tools_clear_finished(
    app: AppHandle,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<u32> {
    let cleared = sessions(&state)?.core().tools().clear_finished();
    let _ = ToolsCleared.emit(&app);
    Ok(u32::try_from(cleared).unwrap_or(u32::MAX))
}

fn definition_item(definition: ToolDefinition) -> ToolDefinitionItem {
    let setup = tool_availability(Some(&definition)).into();
    ToolDefinitionItem {
        name: definition.name,
        program: definition.program,
        args: definition.args,
        port: definition.port,
        built_in: definition.built_in,
        setup,
    }
}

/// Settings' Tools and the server editor's list: the person's own tools and every tool there
/// is, read again from the files.
#[command]
pub async fn tools_page() -> CmdResult<ToolsPageItem> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let config = Config::load(&personal, &[]);
    let (own, problem) = match read_own_tools(&personal) {
        Ok(own) => (own.into_iter().map(OwnToolItem::from).collect(), None),
        Err(problem) => (Vec::new(), Some((&problem).into())),
    };
    // A file that reads but does not check (a placeholder that is not one) is the
    // configuration's problem too.
    let problem = problem.or_else(|| {
        config
            .problems()
            .iter()
            .find(|found| found.file.ends_with(spelaionssh_config::TOOLS_FILE))
            .map(Into::into)
    });
    Ok(ToolsPageItem {
        own,
        all: config.tools().into_iter().map(definition_item).collect(),
        problem,
    })
}

/// Saves the person's own tools in their `ssh/tools.toml`: the configuration checks them as it
/// checks the file, keeps its comments, and never overwrites a file that does not load.
#[command]
pub async fn save_tools(tools: Vec<OwnToolItem>) -> CmdResult<()> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let tools: Vec<OwnTool> = tools.into_iter().map(OwnTool::from).collect();
    save_own_tools(&personal, &tools).map_err(|error| match error {
        ToolsWriteError::Invalid(detail) => CommandError::NotSaved { detail },
        ToolsWriteError::Broken(problem) => CommandError::Unreadable {
            detail: problem.to_string(),
        },
        ToolsWriteError::Io { .. } => CommandError::NotSaved {
            detail: error.to_string(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_reaches_the_page_as_the_core_has_it() {
        assert_eq!(
            serde_json::to_value(ToolStateItem::from(ToolState::Running {
                forward: Some(spelaionssh_core::forwards::ForwardId(7))
            }))
            .unwrap(),
            serde_json::json!({"kind": "running", "forward": 7})
        );
        assert_eq!(
            serde_json::to_value(ToolStateItem::from(ToolState::Failed {
                message: "mstsc.exe could not start".into()
            }))
            .unwrap(),
            serde_json::json!({"kind": "failed", "message": "mstsc.exe could not start"})
        );
        assert_eq!(
            serde_json::to_value(ToolSetupItem::from(ToolAvailability::ProgramMissing {
                program: "vncviewer".into()
            }))
            .unwrap(),
            serde_json::json!({"kind": "programMissing", "program": "vncviewer"})
        );
    }

    #[test]
    fn a_name_no_tool_has_is_listed_as_not_set_up() {
        let lookup = ToolLookup {
            tools: vec![(
                spelaionssh_config::built_in_tools().remove(0),
                ToolSetupItem::Ready,
            )],
        };
        let uses = [
            spelaionssh_config::ToolUse {
                name: "rdp".into(),
                port: None,
                open: Some(true),
                scheme: None,
                path: None,
            },
            spelaionssh_config::ToolUse {
                name: "winbox".into(),
                port: None,
                open: None,
                scheme: None,
                path: None,
            },
        ];
        let listed = lookup.server_tools(&uses);
        assert!(listed[0].opens && listed[0].built_in);
        assert_eq!(listed[0].setup, ToolSetupItem::Ready);
        assert_eq!(listed[1].setup, ToolSetupItem::NotSetUp);
        assert!(!listed[1].built_in);
    }
}
