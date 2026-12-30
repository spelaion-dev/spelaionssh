//! Why a connection, a network profile, a cluster entry, a tool, a scheme or a snippet is not
//! valid, with only the values the interface words it with (SSH-236, SSH-250), as
//! `SettingProblem` is for the settings.
//! Each `Display` is the English sentence the command line, the MCP server and `check` show;
//! the window words the variant in its own language instead. What the system, a parser or
//! another program said stays in its words (`detail`); what SpelaionSSH says is a variant.
//!
//! None of these holds a secret: a password written where a reference goes is named, never
//! repeated.

use std::fmt;
use std::path::{Path, PathBuf};

use spelaion_files::before::BeforeProblem;
use spelaion_files::reference::ReferenceProblem;

use crate::problem::FileProblem;
use crate::{Field, FolderRoot, IdProblem, ShortcutProblem};

/// ` (from <folder file>)` when a value came from a folder file above the server, else nothing.
struct FromSuffix<'a>(&'a Option<PathBuf>);

impl fmt::Display for FromSuffix<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(file) => write!(f, " (from {})", file.display()),
            None => Ok(()),
        }
    }
}

/// Each item, with `separator` between them.
struct Joined<'a, T>(&'a [T], &'a str);

impl<T: fmt::Display> fmt::Display for Joined<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, item) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(self.1)?;
            }
            write!(f, "{item}")?;
        }
        Ok(())
    }
}

/// Each item as `<file>: <item>`, with `; ` between them.
struct EachInFile<'a, T>(&'a Path, &'a [T]);

impl<T: fmt::Display> fmt::Display for EachInFile<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, item) in self.1.iter().enumerate() {
            if index > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{}: {item}", self.0.display())?;
        }
        Ok(())
    }
}

/// Why the files do not make a usable connection: [`crate::ResolveError::Invalid`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidConnection {
    /// The server's own file does not load.
    #[error("{0}")]
    DoesNotLoad(Box<FileProblem>),
    /// A folder file above the server does not load: its defaults would apply.
    #[error(
        "{0}; that folder's defaults apply to this server, which is not used until the file loads"
    )]
    FolderDoesNotLoad(Box<FileProblem>),
    /// Variables that cannot be replaced, all of them, in the server's file `file`.
    #[error("{}: {}", file.display(), Joined(problems, "; "))]
    Variables {
        file: PathBuf,
        problems: Vec<VariableProblem>,
    },
    /// Every reason the server's file `file` (with its folders' defaults) is not valid.
    #[error("{}: {}", file.display(), Joined(problems, "; "))]
    Problems {
        file: PathBuf,
        problems: Vec<ConnectionProblem>,
    },
    /// A local shell's program, a path, is not a file of this machine.
    #[error("{program} is not on this machine")]
    ProgramNotAFile { program: String },
    /// A local shell's program, a name, is in no folder of the `PATH`.
    #[error("{program} is not on this machine (it is not on the PATH)")]
    ProgramNotOnPath { program: String },
}

/// One reason a server is not valid: the field it is about, when it is about one (`check`
/// points at its line), and the folder file its value came from when it is not the server's
/// own. Its `Display` is the sentence, then ` (from <folder file>)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionProblem {
    pub field: Option<Field>,
    /// The folder file the field's value came from; `None` for the server's own file.
    pub from: Option<PathBuf>,
    pub problem: ServerProblem,
}

impl fmt::Display for ConnectionProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.problem, FromSuffix(&self.from))
    }
}

/// A table of a server's file, as a sentence names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// `[session]`.
    Session,
    /// `[files]`.
    Files,
    /// `[container]`.
    Container,
}

impl fmt::Display for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Section::Session => "[session]",
            Section::Files => "[files]",
            Section::Container => "[container]",
        })
    }
}

/// Why a server (or one of the person's local shells) is not valid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ServerProblem {
    /// A team folder's file says `protocol = "local"`.
    #[error(
        "`protocol = \"local\"` opens a program of this computer, and only the personal folder \
         can name one: a team folder cannot hold a local shell"
    )]
    LocalInTeamFolder,
    /// Opened as a local shell, and its file says no `protocol = "local"`.
    #[error("it is not a local shell: its file says no `protocol = \"local\"`")]
    NotALocalShell,
    /// A local shell's `env` names no environment type.
    #[error("`env = \"{id}\"` is no environment type")]
    EnvNotAType { id: String },
    /// A local shell's `env` needs the environment types, and their file does not load.
    #[error("`env = \"{label}\"` needs the environment types, and {problem}")]
    EnvTypesDoNotLoad {
        label: String,
        problem: Box<FileProblem>,
    },
    /// A server's `env` names no environment type: `id` is none of `known`.
    #[error(
        "`env = \"{label}\"` names no environment type: `{id}` is not one of {}",
        Joined(&known.iter().map(|known| format!("`{known}`")).collect::<Vec<_>>(), ", ")
    )]
    EnvUnknown {
        label: String,
        id: String,
        known: Vec<String>,
    },
    /// A server's `env` needs the environment types, and their file does not load.
    #[error(
        "`env = \"{label}\"` needs the environment types, and {problem}; a server with a type \
         waits until the file loads"
    )]
    EnvTypesDoNotLoadYet {
        label: String,
        problem: Box<FileProblem>,
    },
    /// `host`, `user`, `identity_file`, `certificate`, `terminal.type`, `terminal.encoding`,
    /// `terminal.scheme` or `files.name_encoding` is empty.
    #[error("`{field}` is empty")]
    Empty { field: Field },
    /// `port` or `files.port` is 0.
    #[error("`{field}` is 0")]
    Zero { field: Field },
    /// `identity_file` or `certificate` starts with `~/`, and there is no home folder.
    #[error("`{field}` starts with `~/`, and there is no home folder")]
    NoHomeFolder { field: Field },
    /// A field of a Telnet server's own file that only an SSH server has.
    #[error("`{field}` is not for a Telnet server: the device asks, and the person answers")]
    NotForTelnet { field: Field },
    #[error("`[session]` is not for a Telnet server: the device asks, and the person answers")]
    SessionNotForTelnet,
    #[error("`[files]` is not for a Telnet server: it has no file transfer")]
    FilesNotForTelnet,
    #[error("`[container]` is not for a Telnet server: containers are reached over SSH")]
    ContainerNotForTelnet,
    #[error("a Telnet server has no forwards")]
    ForwardsNotForTelnet,
    /// A field of a local shell's own file that only a server has.
    #[error("`{field}` is not for a local shell: it has no server")]
    NotForLocal { field: Field },
    /// A table of a local shell's own file that only a server has.
    #[error("`{section}` is not for a local shell: it has no server")]
    SectionNotForLocal { section: Section },
    #[error("`program` is empty")]
    ProgramEmpty,
    #[error("`program` has a control character")]
    ProgramControlCharacter,
    #[error("`args` needs a `program`")]
    ArgsWithoutProgram,
    #[error("an argument of `args` has a control character")]
    ArgControlCharacter,
    #[error("`session.start_directory` is empty: `~` is the home directory")]
    StartDirectoryEmpty,
    /// Login command `number` (from 1) is empty.
    #[error("`session.login_commands`: command {number} is empty")]
    LoginCommandEmpty { number: usize },
    /// Login command `number` (from 1) has a line break or another control character.
    #[error(
        "`session.login_commands`: command {number} has a line break or another control \
         character: each command is one line"
    )]
    LoginCommandControlCharacter { number: usize },
    #[error("an SSH server needs a `user`")]
    NoUser,
    #[error("`auth` lists no way to authenticate")]
    NoAuth,
    /// The server's `password` is not a secret reference it can have.
    #[error("`password`: {0}")]
    Password(SecretReferenceProblem),
    #[error("`[container]` says both `name` and `label`: give one")]
    ContainerNameAndLabel,
    #[error("`[container]` says neither `name` nor `label`: give one")]
    ContainerNoNameNorLabel,
    #[error(
        "`[container] name` `{name}` is not a container's name: letters, digits, `_`, `.` and \
         `-`, starting with a letter or a digit"
    )]
    ContainerName { name: String },
    #[error(
        "`[container] label` `{label}` is not `key=value`, each of letters, digits, `_`, `.`, \
         `-`, `/` and `:`, starting with a letter or a digit"
    )]
    ContainerLabel { label: String },
    /// A tool's name in `tools` or `before_connect` (the field says which).
    #[error("`{name}` cannot name a tool: lower-case letters, digits, `-` and `_`")]
    ToolName { name: String },
    #[error("the tool `{name}` is listed twice")]
    ToolListedTwice { name: String },
    #[error("the tool `{name}`: port 0 is not a port")]
    ToolPortZero { name: String },
    #[error("the tool `{name}`: {problem}")]
    ToolPath {
        name: String,
        problem: WebPathProblem,
    },
    #[error("more than one tool says `open = true`: at most one opens instead of a terminal")]
    SeveralToolsOpen,
    /// Forward `number` (from 1).
    #[error("forward {number}: a local or remote forward needs `to_host` and `to_port`")]
    ForwardNeedsTarget { number: usize },
    /// Forward `number` (from 1).
    #[error(
        "forward {number}: a dynamic forward goes where each connection asks: no `to_host` or \
         `to_port`"
    )]
    DynamicForwardTarget { number: usize },
    /// `max` is ten seconds, in milliseconds.
    #[error("`knock_pause_ms` is at most {max} (ten seconds)")]
    KnockPause { max: u32 },
    #[error("`knock` has a port 0")]
    KnockPortZero,
    #[error(
        "`knock` cannot be used with a network profile that starts with a proxy: knocking \
         through it would open the port to everyone behind the proxy"
    )]
    KnockThroughProxy,
    #[error("`knock` cannot be used when the first hop is reached by an external command")]
    KnockByCommand,
    #[error("`connect_timeout` is 0: it would never wait")]
    ConnectTimeoutZero,
    /// The network profile the server's `tunnel` names cannot be found or used.
    #[error("{0}")]
    Tunnel(TunnelProblem),
    /// The network profile `file`, the server's route, cannot be a server's route.
    #[error("{}: {problem}", file.display())]
    Route {
        file: PathBuf,
        problem: RouteProblem,
    },
}

/// Why the network profile a server's `tunnel = "<name>"` names is not its route.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TunnelProblem {
    /// A personal server's: several open team folders have one of that name.
    #[error(
        "`tunnel = \"{name}\"`: several open team folders have a network profile of that name \
         ({}); it is refused rather than one picked: copy the one you mean to your personal \
         folder",
        Joined(folders, ", ")
    )]
    Several {
        name: String,
        folders: Vec<FolderRoot>,
    },
    /// No layer has one; `folder` is the personal folder's `tunnels/`.
    #[error(
        "`tunnel = \"{name}\"`: there is no network profile of that name in {}",
        folder.display()
    )]
    NotFound { name: String, folder: PathBuf },
    /// `check`: the team folder's own `tunnels/` (`folder`) has none.
    #[error(
        "`tunnel = \"{name}\"`: there is no network profile of that name in {}; `check` reads \
         only the repository, so a server of a team folder names a profile of its own folder",
        folder.display()
    )]
    NotInRepository { name: String, folder: PathBuf },
    #[error(
        "`tunnel = \"{name}\"`: the network profile is in the team folder {folder}, which is not \
         trusted yet"
    )]
    Untrusted { name: String, folder: FolderRoot },
    #[error(
        "`tunnel = \"{name}\"`: the network profile in the team folder {folder} changed since it \
         was trusted: review it first"
    )]
    Changed { name: String, folder: FolderRoot },
    /// The profile's file does not load.
    #[error(
        "{0}; that network profile is the server's route, which is not used until the file loads"
    )]
    DoesNotLoad(Box<FileProblem>),
}

/// Why a network profile that loads cannot be a server's route. `hop` counts from 1.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RouteProblem {
    /// A team folder's profile has a `[before]`: the program as written, never its arguments.
    #[error(
        "it needs the program `{program}` to run before its route opens (`[before]`), and a team \
         folder's file never chooses a program to run: a server cannot use it. Write the profile, \
         and a server that goes through it, in your own folder"
    )]
    ProgramBeforeInTeamFolder { program: String },
    /// A team folder's server names a personal profile that has a `[before]`.
    #[error(
        "your network profile runs the program `{program}` before its route opens (`[before]`), \
         and a team folder's server never makes a program of yours run: add the server to your own \
         folder to go through it"
    )]
    ProgramBeforeForTeamServer { program: String },
    /// The `[before]` is not valid once its variables are replaced. Never what a value says.
    #[error("once the variables of its `[before]` are replaced, {0}")]
    ProgramBeforeReplaced(BeforeProblem),
    /// The `[before]` names a path of another system: the program as written.
    #[error("`before.program` is not a path on this system: `{program}`")]
    ProgramBeforeElsewhere { program: String },
    #[error(
        "it goes through AWS SSM (`[ssm]`), which SpelaionSSH does not speak: a server cannot \
         use it"
    )]
    Ssm,
    #[error(
        "it is a Kubernetes port-forward (`[kubernetes]`), which SpelaionSSH does not speak: a \
         server cannot use it"
    )]
    Kubernetes,
    #[error("the proxy's `password`: {0}")]
    ProxyPassword(SecretReferenceProblem),
    #[error("hop {hop} has no host")]
    HopNoHost { hop: usize },
    #[error("hop {hop} has no user")]
    HopNoUser { hop: usize },
    #[error("hop {hop}'s port is 0")]
    HopPortZero { hop: usize },
    #[error("hop {hop}'s `auth` lists no way to authenticate")]
    HopNoAuth { hop: usize },
    #[error("hop {hop}'s `password`: {problem}")]
    HopPassword {
        hop: usize,
        problem: SecretReferenceProblem,
    },
    #[error("hop {hop}: a team folder's file never chooses a program to run (`command`)")]
    HopCommandInTeamFolder { hop: usize },
    #[error("hop {hop}: only the first hop can be reached by a command")]
    HopCommandNotFirst { hop: usize },
}

impl RouteProblem {
    /// Whether it is about the program the profile runs before its route.
    pub(crate) fn is_about_the_program_before(&self) -> bool {
        match self {
            Self::ProgramBeforeInTeamFolder { .. }
            | Self::ProgramBeforeForTeamServer { .. }
            | Self::ProgramBeforeReplaced(_)
            | Self::ProgramBeforeElsewhere { .. } => true,
            Self::Ssm
            | Self::Kubernetes
            | Self::ProxyPassword(_)
            | Self::HopNoHost { .. }
            | Self::HopNoUser { .. }
            | Self::HopPortZero { .. }
            | Self::HopNoAuth { .. }
            | Self::HopPassword { .. }
            | Self::HopCommandInTeamFolder { .. }
            | Self::HopCommandNotFirst { .. } => false,
        }
    }
}

/// Why a secret reference (`password = { secret = "…" }`) cannot be one, as this product says it.
/// Never what is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SecretReferenceProblem {
    /// `op://…` or `cmd:…` in a team folder's file.
    #[error(
        "this reference runs a program, and a team folder's file never chooses a program to run"
    )]
    RunsAProgram,
    #[error(
        "a named keychain entry cannot start with `~/`, `repo:`, `key:`, `ssh~/` or `ssh-repo:`: \
         those are other entries' names"
    )]
    ReservedName,
    #[error("Vault is not supported yet: use `env:`, `op://` or `cmd:`")]
    Vault,
    #[error(
        "not a secret reference: write `keychain`, `keychain:<name>`, `prompt`, `env:<VAR>`, \
         `op://…` or `cmd:<command>`"
    )]
    NotAReference,
}

impl From<ReferenceProblem> for SecretReferenceProblem {
    fn from(problem: ReferenceProblem) -> Self {
        match problem {
            ReferenceProblem::RunsAProgram => Self::RunsAProgram,
            ReferenceProblem::ReservedName => Self::ReservedName,
            ReferenceProblem::Vault => Self::Vault,
            ReferenceProblem::NotAReference => Self::NotAReference,
        }
    }
}

/// A text a variable was in, as a problem names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum VariableLabel {
    /// A field of a server's file.
    Server(Field),
    /// A text of the network profile `name`.
    Profile { name: String, text: ProfileText },
    /// A field of a cluster entry, as its file writes it (`context`, `selector.app`).
    Cluster(String),
}

impl fmt::Display for VariableLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VariableLabel::Server(field) => write!(f, "{field}"),
            VariableLabel::Profile { name, text } => write!(f, "network profile `{name}`, {text}"),
            VariableLabel::Cluster(field) => f.write_str(field),
        }
    }
}

/// A text of a network profile where variables are replaced. `hop` counts from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileText {
    /// `proxy.host`.
    ProxyHost,
    /// `proxy.user`.
    ProxyUser,
    /// `hop <n>'s host`.
    HopHost { hop: usize },
    /// `hop <n>'s user`.
    HopUser { hop: usize },
    /// `hop <n>'s identity_file`.
    HopIdentityFile { hop: usize },
    /// `before.program`.
    BeforeProgram,
    /// An argument of `before.args`, counted from 1.
    BeforeArg { number: usize },
}

impl fmt::Display for ProfileText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProfileText::ProxyHost => f.write_str("proxy.host"),
            ProfileText::ProxyUser => f.write_str("proxy.user"),
            ProfileText::HopHost { hop } => write!(f, "hop {hop}'s host"),
            ProfileText::HopUser { hop } => write!(f, "hop {hop}'s user"),
            ProfileText::HopIdentityFile { hop } => write!(f, "hop {hop}'s identity_file"),
            ProfileText::BeforeProgram => f.write_str("before.program"),
            ProfileText::BeforeArg { number } => write!(f, "before.args, argument {number}"),
        }
    }
}

/// Why a text's variables cannot be replaced. `from` is the folder file the text came from,
/// when it is not the server's own (and always `None` for a profile's or a cluster's).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VariableProblem {
    /// The text is malformed.
    #[error("`{label}`: {error}{}", FromSuffix(from))]
    Malformed {
        label: VariableLabel,
        from: Option<PathBuf>,
        error: VariableError,
    },
    /// It names `${user.<name>}`, and `user.toml` does not load.
    #[error(
        "`{label}` names `${{user.{name}}}`{}, and {problem}",
        FromSuffix(from)
    )]
    UserFileDoesNotLoad {
        label: VariableLabel,
        from: Option<PathBuf>,
        name: String,
        problem: Box<FileProblem>,
    },
    /// It names `${env:<name>}`, and the app's environment has none (or an empty one).
    #[error(
        "`{label}` names `${{env:{name}}}`{}, and the app's environment has no {name}",
        FromSuffix(from)
    )]
    NotInEnvironment {
        label: VariableLabel,
        from: Option<PathBuf>,
        name: String,
    },
}

/// Why a text is not well formed for its variables. `inside` is what is between `${` and `}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum VariableError {
    #[error("a `${{` is not closed with `}}` (write `$$` for a `$`)")]
    Unclosed,
    #[error("`${{{inside}}}` is not a variable: write `${{user.<name>}}` or `${{env:<NAME>}}`")]
    NotAVariable { inside: String },
    #[error("`${{{inside}}}` has no valid name: letters, digits, `_`, `-` and `.`")]
    InvalidName { inside: String },
}

/// Why a personal network profile cannot be tested: [`crate::ProfileResolveError::Invalid`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidProfile {
    /// Its file does not load.
    #[error("{0}")]
    DoesNotLoad(Box<FileProblem>),
    /// Variables that cannot be replaced, all of them, in its file `file`.
    #[error("{}: {}", file.display(), Joined(problems, "; "))]
    Variables {
        file: PathBuf,
        problems: Vec<VariableProblem>,
    },
    /// Every reason its file `file` cannot be a route.
    #[error("{}", EachInFile(file, problems))]
    Route {
        file: PathBuf,
        problems: Vec<RouteProblem>,
    },
}

/// Why a masking pattern of a `connection-types.toml` is not one. SpelaionDB masks columns by
/// them, and SpelaionSSH only keeps them: the file does not load in either until it is mended.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MaskPatternProblem {
    /// The environment type's id, as `[types.<id>]` names it.
    pub type_id: String,
    pub fault: MaskPatternFault,
}

/// `number` counts a type's patterns from 1. `pattern` is as it can be shown: what hides text
/// written as an escape, and a long one cut.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MaskPatternFault {
    TooMany {
        max: usize,
    },
    Empty {
        number: usize,
    },
    TooLong {
        number: usize,
        pattern: String,
        max: usize,
    },
    HiddenCharacters {
        number: usize,
        pattern: String,
    },
}

impl fmt::Display for MaskPatternProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "type `{}`: ", self.type_id)?;
        match &self.fault {
            MaskPatternFault::TooMany { max } => {
                write!(f, "`mask_columns` has more than {max} patterns")
            }
            MaskPatternFault::Empty { number } => write!(
                f,
                "pattern {number} of `mask_columns` is empty: write a column's name, or remove it"
            ),
            MaskPatternFault::TooLong {
                number,
                pattern,
                max,
            } => write!(
                f,
                "pattern {number} of `mask_columns`, `{pattern}`, has more than {max} characters"
            ),
            MaskPatternFault::HiddenCharacters { number, pattern } => write!(
                f,
                "pattern {number} of `mask_columns`, `{pattern}`, has hidden characters: write it \
                 without them"
            ),
        }
    }
}

/// Why a page's path a server names for its tool (`{path}`) cannot be one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum WebPathProblem {
    #[error("the path `{path}` must start with `/`")]
    NoLeadingSlash { path: String },
    #[error("the path is longer than {max} characters")]
    TooLong { max: usize },
    /// `character` is the first one a web address does not hold.
    #[error(
        "the path `{}` has `{}`, which a web address does not hold: write it encoded (`%20` for \
         a space)",
        path.escape_debug(),
        character.escape_debug()
    )]
    Character { path: String, character: char },
}

/// What is wrong with a tool's argument's placeholders.
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ArgumentProblem {
    #[error("`{argument}`: a `{{` is not closed")]
    Unclosed { argument: String },
    /// `{name}` would hand over a secret.
    #[error("`{{{name}}}`: no secret is ever handed to a tool")]
    Secret { name: String },
    #[error(
        "`{{{name}}}` is not a placeholder: {{name}}, {{host}}, {{port}}, {{user}}, {{tags}}, \
         {{scheme}} or {{path}}"
    )]
    NotAPlaceholder { name: String },
}

/// Why a list of the person's own tools cannot be their `ssh/tools.toml`:
/// [`crate::ToolsWriteError::Invalid`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ToolsProblem {
    #[error("`{name}` cannot name a tool: lower-case letters, digits, `-` and `_`")]
    ToolName { name: String },
    #[error("the tool `{name}` names no program")]
    NoProgram { name: String },
    #[error("the tool `{name}`: its program has a control character")]
    ProgramControlCharacter { name: String },
    #[error("the tool `{name}`: {problem}")]
    Argument {
        name: String,
        problem: ArgumentProblem,
    },
    #[error("the tool `{name}` is defined twice")]
    DefinedTwice { name: String },
    #[error("the tool `{name}`: `time_limit` is seconds, from 1 to {max}")]
    TimeLimit { name: String, max: u32 },
    /// What would be written does not read back: the TOML reader's words.
    #[error("it would not read back: {detail}")]
    WouldNotReadBack { detail: String },
}

/// Why a scheme cannot be saved: [`crate::SchemeError::Invalid`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SchemeProblem {
    #[error("`name` is empty")]
    NameEmpty,
    /// `field` is the color's key in the file (`background`, `colors.red`).
    #[error("`{field}` is not a color written #rrggbb: {color:?}")]
    NotAColor { field: String, color: String },
    /// It could not be written as TOML: the writer's words.
    #[error("{detail}")]
    WouldNotWrite { detail: String },
}

/// Why a snippet cannot be saved: [`crate::SnippetFileError::Invalid`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnippetProblem {
    #[error("a snippet's `line` is empty")]
    LineEmpty,
    #[error("a snippet's `line` has a line break or another control character: it is one line")]
    LineControlCharacter,
    #[error("a `${{` in the snippet's `line` is never closed by `}}`")]
    LineUnclosed,
    /// `${<name>}` is not one of the snippet's variables.
    #[error(
        "`${{{name}}}` is not a snippet's variable: `${{server.name}}`, `${{server.host}}`, \
         `${{server.port}}`, `${{server.user}}` and `${{server.tags}}` are, and `$$` writes a `$` \
         (a shell's `${{{name}}}` is written `$${{{name}}}`)"
    )]
    LineNotAVariable { name: String },
    #[error("a snippet's `keys` is empty: leave it out for none")]
    KeysEmpty,
    #[error("{0}")]
    Keys(ShortcutProblem),
    #[error("`{id}` cannot be a snippet's id: {reason}")]
    InvalidId { id: String, reason: IdProblem },
    /// It could not be written as TOML: the writer's words.
    #[error("{detail}")]
    WouldNotWrite { detail: String },
}

/// Why a cluster entry's file does not make a usable entry: [`crate::ClusterError::Invalid`]
/// (SSH-250).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidCluster {
    /// The entry's own file does not load.
    #[error("{0}")]
    DoesNotLoad(Box<FileProblem>),
    /// Variables that cannot be replaced, all of them, in the entry's file `file`.
    #[error("{}: {}", file.display(), Joined(problems, "; "))]
    Variables {
        file: PathBuf,
        problems: Vec<VariableProblem>,
    },
    /// Every reason the entry's file `file` is not valid.
    #[error("{}: {}", file.display(), Joined(problems, "; "))]
    Problems {
        file: PathBuf,
        problems: Vec<ClusterProblem>,
    },
}

/// One reason a cluster entry is not valid. A value is as the file wrote it, its control
/// characters shown escaped so a sentence cannot break a line or draw on a terminal.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClusterProblem {
    #[error(
        "`context = \"{context}\"` cannot be a kubeconfig context: it is empty, starts with `-`,          holds a control character or is longer than 253"
    )]
    Context { context: String },
    #[error(
        "`namespace = \"{namespace}\"` is not a namespace: lowercase letters, digits and `-`,          starting and ending with a letter or a digit, at most 63"
    )]
    Namespace { namespace: String },
    #[error("both `selector` and `workload`: give at most one")]
    SelectorAndWorkload,
    #[error("`[selector]` is empty: give a label, or leave it out for every pod")]
    SelectorEmpty,
    /// A selector's label is not a label's key.
    #[error(
        "`selector` label `{label}` is not a label's key: an optional DNS prefix and `/`, then          letters, digits, `-`, `_` and `.`, at most 63"
    )]
    SelectorKey { label: String },
    /// A selector's label has a value that is not a label's value.
    #[error(
        "`selector` label `{label}` = `{value}` is not a label's value: letters, digits, `-`,          `_` and `.`, at most 63"
    )]
    SelectorValue { label: String, value: String },
    #[error(
        "`workload.name = \"{name}\"` is not a workload's name: lowercase letters, digits, `-`          and `.`, at most 253"
    )]
    WorkloadName { name: String },
    #[error("`server = \"{id}\"` is not a server's id: {reason}")]
    ServerId { id: String, reason: IdProblem },
    /// `server` names no server of the entry's own folder: a team folder's when `team`, else
    /// the personal folder's.
    #[error(
        "`server = \"{id}\"`: there is no server of that id in {}; a cluster names a server of          its own folder",
        if *team { "its team folder" } else { "the personal folder" }
    )]
    NoSuchServer { id: String, team: bool },
    /// `env` names no environment type: `id` is none of `known`.
    #[error(
        "`env = \"{label}\"` names no environment type: `{id}` is not one of {}",
        known.join(", ")
    )]
    EnvUnknown {
        label: String,
        id: String,
        known: Vec<String>,
    },
    /// `env` needs the environment types, and their file does not load.
    #[error(
        "`env = \"{label}\"` needs the environment types, and {problem}; a cluster with a type          waits until the file loads"
    )]
    EnvTypesDoNotLoad {
        label: String,
        problem: Box<FileProblem>,
    },
}

impl ClusterProblem {
    /// The field of the entry's file it is about, as the file writes it (`check` points at its
    /// line): `context`, `selector.<label>`, `workload.name`.
    pub fn field(&self) -> String {
        match self {
            Self::Context { .. } => "context".into(),
            Self::Namespace { .. } => "namespace".into(),
            Self::SelectorAndWorkload => "workload".into(),
            Self::SelectorEmpty => "selector".into(),
            Self::SelectorKey { label } | Self::SelectorValue { label, .. } => {
                format!("selector.{label}")
            }
            Self::WorkloadName { .. } => "workload.name".into(),
            Self::ServerId { .. } | Self::NoSuchServer { .. } => "server".into(),
            Self::EnvUnknown { .. } | Self::EnvTypesDoNotLoad { .. } => "env".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_from_a_folder_file_names_it_after_the_sentence() {
        let problem = ConnectionProblem {
            field: Some(Field::User),
            from: Some(PathBuf::from("servers/_folder.toml")),
            problem: ServerProblem::Empty { field: Field::User },
        };
        assert_eq!(
            problem.to_string(),
            format!(
                "`user` is empty (from {})",
                Path::new("servers/_folder.toml").display()
            )
        );
        let own = ConnectionProblem {
            from: None,
            ..problem
        };
        assert_eq!(own.to_string(), "`user` is empty");
    }

    #[test]
    fn a_variable_names_its_folder_file_where_the_sentence_says_it() {
        let problem = VariableProblem::NotInEnvironment {
            label: VariableLabel::Server(Field::Host),
            from: Some(PathBuf::from("f.toml")),
            name: "REGION".into(),
        };
        assert_eq!(
            problem.to_string(),
            "`host` names `${env:REGION}` (from f.toml), and the app's environment has no REGION"
        );
        let malformed = VariableProblem::Malformed {
            label: VariableLabel::Profile {
                name: "lab".into(),
                text: ProfileText::HopUser { hop: 2 },
            },
            from: None,
            error: VariableError::Unclosed,
        };
        assert_eq!(
            malformed.to_string(),
            "`network profile `lab`, hop 2's user`: a `${` is not closed with `}` (write `$$` for \
             a `$`)"
        );
    }

    #[test]
    fn problems_are_joined_as_before() {
        let invalid = InvalidConnection::Problems {
            file: PathBuf::from("s.toml"),
            problems: vec![
                ConnectionProblem {
                    field: Some(Field::Host),
                    from: None,
                    problem: ServerProblem::Empty { field: Field::Host },
                },
                ConnectionProblem {
                    field: Some(Field::Port),
                    from: None,
                    problem: ServerProblem::Zero { field: Field::Port },
                },
            ],
        };
        assert_eq!(invalid.to_string(), "s.toml: `host` is empty; `port` is 0");
        let route = InvalidProfile::Route {
            file: PathBuf::from("p.toml"),
            problems: vec![
                RouteProblem::HopNoHost { hop: 1 },
                RouteProblem::HopPortZero { hop: 2 },
            ],
        };
        assert_eq!(
            route.to_string(),
            "p.toml: hop 1 has no host; p.toml: hop 2's port is 0"
        );
        let unknown = ServerProblem::EnvUnknown {
            label: "prd".into(),
            id: "prd".into(),
            known: vec!["prod".into(), "dev".into()],
        };
        assert_eq!(
            unknown.to_string(),
            "`env = \"prd\"` names no environment type: `prd` is not one of `prod`, `dev`"
        );
    }

    #[test]
    fn placeholders_and_variables_keep_their_braces() {
        assert_eq!(
            ArgumentProblem::Secret {
                name: "password".into()
            }
            .to_string(),
            "`{password}`: no secret is ever handed to a tool"
        );
        assert_eq!(
            ArgumentProblem::NotAPlaceholder {
                name: "hostname".into()
            }
            .to_string(),
            "`{hostname}` is not a placeholder: {name}, {host}, {port}, {user}, {tags}, {scheme} \
             or {path}"
        );
        assert_eq!(
            SnippetProblem::LineNotAVariable {
                name: "HOME".into()
            }
            .to_string(),
            "`${HOME}` is not a snippet's variable: `${server.name}`, `${server.host}`, \
             `${server.port}`, `${server.user}` and `${server.tags}` are, and `$$` writes a `$` \
             (a shell's `${HOME}` is written `$${HOME}`)"
        );
        assert_eq!(
            VariableError::NotAVariable {
                inside: "other".into()
            }
            .to_string(),
            "`${other}` is not a variable: write `${user.<name>}` or `${env:<NAME>}`"
        );
    }
}
