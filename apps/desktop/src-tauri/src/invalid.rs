//! Why a connection, a network profile, a cluster entry, the tools, a scheme or a snippet is not
//! one the files can hold, as the page reads it (SSH-236, SSH-250): the configuration's typed problems with their
//! values. A field is named as its file writes it (`host`, `session.start_directory`); `detail`
//! is what the TOML reader or writer said.

use serde::Serialize;
use specta::Type;
use spelaionssh_config::{
    ArgumentProblem, BeforeProblem, BeforeText, ClusterProblem, ConnectionProblem, InvalidCluster,
    InvalidConnection, InvalidProfile, ProfileProblem, ProfileText, ProfileValue, RouteProblem,
    SchemeProblem, SecretReferenceProblem, Section, ServerProblem, SnippetProblem, ToolsProblem,
    TunnelProblem, VariableError, VariableLabel, VariableProblem, WebPathProblem,
};

use crate::problems::FileProblemItem;
use crate::reasons::ShortcutProblemItem;
use crate::refusals::IdProblemItem;

fn path(path: &std::path::Path) -> String {
    path.display().to_string()
}

fn small(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Why the files do not make a usable connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InvalidConnectionItem {
    /// The server's file does not load.
    DoesNotLoad { problem: FileProblemItem },
    /// A folder's defaults file does not load, so the server is not used until it does.
    FolderDoesNotLoad { problem: FileProblemItem },
    /// Variables of the file that cannot be replaced.
    Variables {
        file: String,
        problems: Vec<VariableProblemItem>,
    },
    /// What of the file cannot be used.
    Problems {
        file: String,
        problems: Vec<ConnectionProblemItem>,
    },
    /// A local shell's program, named by its path, is no file.
    ProgramNotAFile { program: String },
    /// A local shell's program, named by its name, is on no folder of the `PATH`.
    ProgramNotOnPath { program: String },
}

impl From<InvalidConnection> for InvalidConnectionItem {
    fn from(invalid: InvalidConnection) -> Self {
        match invalid {
            InvalidConnection::DoesNotLoad(problem) => Self::DoesNotLoad {
                problem: FileProblemItem::from(&*problem),
            },
            InvalidConnection::FolderDoesNotLoad(problem) => Self::FolderDoesNotLoad {
                problem: FileProblemItem::from(&*problem),
            },
            InvalidConnection::Variables { file, problems } => Self::Variables {
                file: path(&file),
                problems: problems.into_iter().map(Into::into).collect(),
            },
            InvalidConnection::Problems { file, problems } => Self::Problems {
                file: path(&file),
                problems: problems.into_iter().map(Into::into).collect(),
            },
            InvalidConnection::ProgramNotAFile { program } => Self::ProgramNotAFile { program },
            InvalidConnection::ProgramNotOnPath { program } => Self::ProgramNotOnPath { program },
        }
    }
}

/// Why a cluster entry's file does not make a usable entry (SSH-250).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InvalidClusterItem {
    /// The entry's file does not load.
    DoesNotLoad { problem: FileProblemItem },
    /// Variables of the file that cannot be replaced.
    Variables {
        file: String,
        problems: Vec<VariableProblemItem>,
    },
    /// What of the file cannot be used.
    Problems {
        file: String,
        problems: Vec<ClusterProblemItem>,
    },
}

impl From<InvalidCluster> for InvalidClusterItem {
    fn from(invalid: InvalidCluster) -> Self {
        match invalid {
            InvalidCluster::DoesNotLoad(problem) => Self::DoesNotLoad {
                problem: FileProblemItem::from(&*problem),
            },
            InvalidCluster::Variables { file, problems } => Self::Variables {
                file: path(&file),
                problems: problems.into_iter().map(Into::into).collect(),
            },
            InvalidCluster::Problems { file, problems } => Self::Problems {
                file: path(&file),
                problems: problems.into_iter().map(Into::into).collect(),
            },
        }
    }
}

/// What of a cluster entry's file cannot be used, with its values as the file wrote them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClusterProblemItem {
    Context {
        context: String,
    },
    Namespace {
        namespace: String,
    },
    SelectorAndWorkload,
    SelectorEmpty,
    SelectorKey {
        label: String,
    },
    SelectorValue {
        label: String,
        value: String,
    },
    WorkloadName {
        name: String,
    },
    ServerId {
        id: String,
        reason: IdProblemItem,
    },
    /// No server of that id in the entry's own folder: a team folder's when `team`.
    NoSuchServer {
        id: String,
        team: bool,
    },
    EnvUnknown {
        label: String,
        id: String,
        known: Vec<String>,
    },
    EnvTypesDoNotLoad {
        label: String,
        problem: FileProblemItem,
    },
}

impl From<ClusterProblem> for ClusterProblemItem {
    fn from(problem: ClusterProblem) -> Self {
        match problem {
            ClusterProblem::Context { context } => Self::Context { context },
            ClusterProblem::Namespace { namespace } => Self::Namespace { namespace },
            ClusterProblem::SelectorAndWorkload => Self::SelectorAndWorkload,
            ClusterProblem::SelectorEmpty => Self::SelectorEmpty,
            ClusterProblem::SelectorKey { label } => Self::SelectorKey { label },
            ClusterProblem::SelectorValue { label, value } => Self::SelectorValue { label, value },
            ClusterProblem::WorkloadName { name } => Self::WorkloadName { name },
            ClusterProblem::ServerId { id, reason } => Self::ServerId {
                id,
                reason: reason.into(),
            },
            ClusterProblem::NoSuchServer { id, team } => Self::NoSuchServer { id, team },
            ClusterProblem::EnvUnknown { label, id, known } => {
                Self::EnvUnknown { label, id, known }
            }
            ClusterProblem::EnvTypesDoNotLoad { label, problem } => Self::EnvTypesDoNotLoad {
                label,
                problem: FileProblemItem::from(&*problem),
            },
        }
    }
}

/// One problem of a server's file; `from` is the folder file a value was inherited from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ConnectionProblemItem {
    pub problem: ServerProblemItem,
    pub from: Option<String>,
}

impl From<ConnectionProblem> for ConnectionProblemItem {
    fn from(problem: ConnectionProblem) -> Self {
        Self {
            problem: problem.problem.into(),
            from: problem.from.as_deref().map(path),
        }
    }
}

/// A section of a server's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SectionItem {
    Session,
    Files,
    Container,
}

/// What of a server's file cannot be used, with its values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ServerProblemItem {
    LocalInTeamFolder,
    NotALocalShell,
    EnvNotAType {
        id: String,
    },
    EnvTypesDoNotLoad {
        label: String,
        problem: FileProblemItem,
    },
    EnvUnknown {
        label: String,
        id: String,
        known: Vec<String>,
    },
    EnvTypesDoNotLoadYet {
        label: String,
        problem: FileProblemItem,
    },
    Empty {
        field: String,
    },
    Zero {
        field: String,
    },
    NoHomeFolder {
        field: String,
    },
    NotForTelnet {
        field: String,
    },
    SessionNotForTelnet,
    FilesNotForTelnet,
    ContainerNotForTelnet,
    ForwardsNotForTelnet,
    NotForLocal {
        field: String,
    },
    SectionNotForLocal {
        section: SectionItem,
    },
    ProgramEmpty,
    ProgramControlCharacter,
    ArgsWithoutProgram,
    ArgControlCharacter,
    StartDirectoryEmpty,
    /// Its command counts from 1.
    LoginCommandEmpty {
        number: u32,
    },
    LoginCommandControlCharacter {
        number: u32,
    },
    NoUser,
    NoAuth,
    Password {
        problem: SecretReferenceProblemItem,
    },
    ContainerNameAndLabel,
    ContainerNoNameNorLabel,
    ContainerName {
        name: String,
    },
    ContainerLabel {
        label: String,
    },
    ToolName {
        name: String,
    },
    ToolListedTwice {
        name: String,
    },
    ToolPortZero {
        name: String,
    },
    ToolPath {
        name: String,
        problem: WebPathProblemItem,
    },
    SeveralToolsOpen,
    /// Its forward counts from 1.
    ForwardNeedsTarget {
        number: u32,
    },
    DynamicForwardTarget {
        number: u32,
    },
    KnockPause {
        max: u32,
    },
    KnockPortZero,
    KnockThroughProxy,
    KnockByCommand,
    ConnectTimeoutZero,
    Tunnel {
        problem: TunnelProblemItem,
    },
    Route {
        file: String,
        problem: RouteProblemItem,
    },
}

impl From<ServerProblem> for ServerProblemItem {
    fn from(problem: ServerProblem) -> Self {
        match problem {
            ServerProblem::LocalInTeamFolder => Self::LocalInTeamFolder,
            ServerProblem::NotALocalShell => Self::NotALocalShell,
            ServerProblem::EnvNotAType { id } => Self::EnvNotAType { id },
            ServerProblem::EnvTypesDoNotLoad { label, problem } => Self::EnvTypesDoNotLoad {
                label,
                problem: FileProblemItem::from(&*problem),
            },
            ServerProblem::EnvUnknown { label, id, known } => Self::EnvUnknown { label, id, known },
            ServerProblem::EnvTypesDoNotLoadYet { label, problem } => Self::EnvTypesDoNotLoadYet {
                label,
                problem: FileProblemItem::from(&*problem),
            },
            ServerProblem::Empty { field } => Self::Empty {
                field: field.to_string(),
            },
            ServerProblem::Zero { field } => Self::Zero {
                field: field.to_string(),
            },
            ServerProblem::NoHomeFolder { field } => Self::NoHomeFolder {
                field: field.to_string(),
            },
            ServerProblem::NotForTelnet { field } => Self::NotForTelnet {
                field: field.to_string(),
            },
            ServerProblem::SessionNotForTelnet => Self::SessionNotForTelnet,
            ServerProblem::FilesNotForTelnet => Self::FilesNotForTelnet,
            ServerProblem::ContainerNotForTelnet => Self::ContainerNotForTelnet,
            ServerProblem::ForwardsNotForTelnet => Self::ForwardsNotForTelnet,
            ServerProblem::NotForLocal { field } => Self::NotForLocal {
                field: field.to_string(),
            },
            ServerProblem::SectionNotForLocal { section } => Self::SectionNotForLocal {
                section: match section {
                    Section::Session => SectionItem::Session,
                    Section::Files => SectionItem::Files,
                    Section::Container => SectionItem::Container,
                },
            },
            ServerProblem::ProgramEmpty => Self::ProgramEmpty,
            ServerProblem::ProgramControlCharacter => Self::ProgramControlCharacter,
            ServerProblem::ArgsWithoutProgram => Self::ArgsWithoutProgram,
            ServerProblem::ArgControlCharacter => Self::ArgControlCharacter,
            ServerProblem::StartDirectoryEmpty => Self::StartDirectoryEmpty,
            ServerProblem::LoginCommandEmpty { number } => Self::LoginCommandEmpty {
                number: small(number),
            },
            ServerProblem::LoginCommandControlCharacter { number } => {
                Self::LoginCommandControlCharacter {
                    number: small(number),
                }
            }
            ServerProblem::NoUser => Self::NoUser,
            ServerProblem::NoAuth => Self::NoAuth,
            ServerProblem::Password(problem) => Self::Password {
                problem: problem.into(),
            },
            ServerProblem::ContainerNameAndLabel => Self::ContainerNameAndLabel,
            ServerProblem::ContainerNoNameNorLabel => Self::ContainerNoNameNorLabel,
            ServerProblem::ContainerName { name } => Self::ContainerName { name },
            ServerProblem::ContainerLabel { label } => Self::ContainerLabel { label },
            ServerProblem::ToolName { name } => Self::ToolName { name },
            ServerProblem::ToolListedTwice { name } => Self::ToolListedTwice { name },
            ServerProblem::ToolPortZero { name } => Self::ToolPortZero { name },
            ServerProblem::ToolPath { name, problem } => Self::ToolPath {
                name,
                problem: problem.into(),
            },
            ServerProblem::SeveralToolsOpen => Self::SeveralToolsOpen,
            ServerProblem::ForwardNeedsTarget { number } => Self::ForwardNeedsTarget {
                number: small(number),
            },
            ServerProblem::DynamicForwardTarget { number } => Self::DynamicForwardTarget {
                number: small(number),
            },
            ServerProblem::KnockPause { max } => Self::KnockPause { max },
            ServerProblem::KnockPortZero => Self::KnockPortZero,
            ServerProblem::KnockThroughProxy => Self::KnockThroughProxy,
            ServerProblem::KnockByCommand => Self::KnockByCommand,
            ServerProblem::ConnectTimeoutZero => Self::ConnectTimeoutZero,
            ServerProblem::Tunnel(problem) => Self::Tunnel {
                problem: problem.into(),
            },
            ServerProblem::Route { file, problem } => Self::Route {
                file: path(&file),
                problem: problem.into(),
            },
        }
    }
}

/// Why a server's `tunnel` names no usable network profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TunnelProblemItem {
    Several { name: String, folders: Vec<String> },
    NotFound { name: String, folder: String },
    NotInRepository { name: String, folder: String },
    Untrusted { name: String, folder: String },
    Changed { name: String, folder: String },
    DoesNotLoad { problem: FileProblemItem },
}

impl From<TunnelProblem> for TunnelProblemItem {
    fn from(problem: TunnelProblem) -> Self {
        match problem {
            TunnelProblem::Several { name, folders } => Self::Several {
                name,
                folders: folders.iter().map(|root| path(root.as_path())).collect(),
            },
            TunnelProblem::NotFound { name, folder } => Self::NotFound {
                name,
                folder: path(&folder),
            },
            TunnelProblem::NotInRepository { name, folder } => Self::NotInRepository {
                name,
                folder: path(&folder),
            },
            TunnelProblem::Untrusted { name, folder } => Self::Untrusted {
                name,
                folder: path(folder.as_path()),
            },
            TunnelProblem::Changed { name, folder } => Self::Changed {
                name,
                folder: path(folder.as_path()),
            },
            TunnelProblem::DoesNotLoad(problem) => Self::DoesNotLoad {
                problem: FileProblemItem::from(&*problem),
            },
        }
    }
}

/// Why a network profile is not a route a server can use. A hop counts from 1. `program` is the one
/// its `[before]` names, as the file writes it: never its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RouteProblemItem {
    /// A team folder's profile may not run a program (ADR-046).
    ProgramBeforeInTeamFolder {
        program: String,
    },
    /// A team folder's server may not make the person's profile run its program.
    ProgramBeforeForTeamServer {
        program: String,
    },
    /// The program or an argument cannot be used once its variables are replaced.
    ProgramBeforeReplaced {
        problem: BeforeProblemItem,
    },
    /// Where its program is cannot be told on this machine.
    ProgramBeforeElsewhere {
        program: String,
    },
    Ssm,
    Kubernetes,
    ProxyPassword {
        problem: SecretReferenceProblemItem,
    },
    HopNoHost {
        hop: u32,
    },
    HopNoUser {
        hop: u32,
    },
    HopPortZero {
        hop: u32,
    },
    HopNoAuth {
        hop: u32,
    },
    HopPassword {
        hop: u32,
        problem: SecretReferenceProblemItem,
    },
    HopCommandInTeamFolder {
        hop: u32,
    },
    HopCommandNotFirst {
        hop: u32,
    },
}

impl From<RouteProblem> for RouteProblemItem {
    fn from(problem: RouteProblem) -> Self {
        match problem {
            RouteProblem::ProgramBeforeInTeamFolder { program } => {
                Self::ProgramBeforeInTeamFolder { program }
            }
            RouteProblem::ProgramBeforeForTeamServer { program } => {
                Self::ProgramBeforeForTeamServer { program }
            }
            RouteProblem::ProgramBeforeReplaced(problem) => Self::ProgramBeforeReplaced {
                problem: problem.into(),
            },
            RouteProblem::ProgramBeforeElsewhere { program } => {
                Self::ProgramBeforeElsewhere { program }
            }
            RouteProblem::Ssm => Self::Ssm,
            RouteProblem::Kubernetes => Self::Kubernetes,
            RouteProblem::ProxyPassword(problem) => Self::ProxyPassword {
                problem: problem.into(),
            },
            RouteProblem::HopNoHost { hop } => Self::HopNoHost { hop: small(hop) },
            RouteProblem::HopNoUser { hop } => Self::HopNoUser { hop: small(hop) },
            RouteProblem::HopPortZero { hop } => Self::HopPortZero { hop: small(hop) },
            RouteProblem::HopNoAuth { hop } => Self::HopNoAuth { hop: small(hop) },
            RouteProblem::HopPassword { hop, problem } => Self::HopPassword {
                hop: small(hop),
                problem: problem.into(),
            },
            RouteProblem::HopCommandInTeamFolder { hop } => {
                Self::HopCommandInTeamFolder { hop: small(hop) }
            }
            RouteProblem::HopCommandNotFirst { hop } => {
                Self::HopCommandNotFirst { hop: small(hop) }
            }
        }
    }
}

/// Why a password's reference cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SecretReferenceProblemItem {
    RunsAProgram,
    ReservedName,
    Vault,
    NotAReference,
}

impl From<SecretReferenceProblem> for SecretReferenceProblemItem {
    fn from(problem: SecretReferenceProblem) -> Self {
        match problem {
            SecretReferenceProblem::RunsAProgram => Self::RunsAProgram,
            SecretReferenceProblem::ReservedName => Self::ReservedName,
            SecretReferenceProblem::Vault => Self::Vault,
            SecretReferenceProblem::NotAReference => Self::NotAReference,
        }
    }
}

/// Where a variable is written: a server's field, a value of a network profile, a cluster's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VariableLabelItem {
    Server { field: String },
    Profile { name: String, text: ProfileTextItem },
    Cluster { key: String },
}

impl From<VariableLabel> for VariableLabelItem {
    fn from(label: VariableLabel) -> Self {
        match label {
            VariableLabel::Server(field) => Self::Server {
                field: field.to_string(),
            },
            VariableLabel::Profile { name, text } => Self::Profile {
                name,
                text: text.into(),
            },
            VariableLabel::Cluster(key) => Self::Cluster { key },
        }
    }
}

/// A text value of a network profile. A hop counts from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProfileTextItem {
    BeforeProgram,
    /// An argument of its `[before]`, counted from 1.
    BeforeArg {
        number: u32,
    },
    ProxyHost,
    ProxyUser,
    HopHost {
        hop: u32,
    },
    HopUser {
        hop: u32,
    },
    HopIdentityFile {
        hop: u32,
    },
}

impl From<ProfileText> for ProfileTextItem {
    fn from(text: ProfileText) -> Self {
        match text {
            ProfileText::BeforeProgram => Self::BeforeProgram,
            ProfileText::BeforeArg { number } => Self::BeforeArg {
                number: small(number),
            },
            ProfileText::ProxyHost => Self::ProxyHost,
            ProfileText::ProxyUser => Self::ProxyUser,
            ProfileText::HopHost { hop } => Self::HopHost { hop: small(hop) },
            ProfileText::HopUser { hop } => Self::HopUser { hop: small(hop) },
            ProfileText::HopIdentityFile { hop } => Self::HopIdentityFile { hop: small(hop) },
        }
    }
}

/// A variable that cannot be replaced, where it is written, and the folder file it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VariableProblemItem {
    Malformed {
        label: VariableLabelItem,
        from: Option<String>,
        error: VariableErrorItem,
    },
    UserFileDoesNotLoad {
        label: VariableLabelItem,
        from: Option<String>,
        name: String,
        problem: FileProblemItem,
    },
    NotInEnvironment {
        label: VariableLabelItem,
        from: Option<String>,
        name: String,
    },
}

impl From<VariableProblem> for VariableProblemItem {
    fn from(problem: VariableProblem) -> Self {
        match problem {
            VariableProblem::Malformed { label, from, error } => Self::Malformed {
                label: label.into(),
                from: from.as_deref().map(path),
                error: error.into(),
            },
            VariableProblem::UserFileDoesNotLoad {
                label,
                from,
                name,
                problem,
            } => Self::UserFileDoesNotLoad {
                label: label.into(),
                from: from.as_deref().map(path),
                name,
                problem: FileProblemItem::from(&*problem),
            },
            VariableProblem::NotInEnvironment { label, from, name } => Self::NotInEnvironment {
                label: label.into(),
                from: from.as_deref().map(path),
                name,
            },
        }
    }
}

/// Why `${…}` is not a variable; `inside` is what it holds, as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VariableErrorItem {
    Unclosed,
    NotAVariable { inside: String },
    InvalidName { inside: String },
}

impl From<VariableError> for VariableErrorItem {
    fn from(error: VariableError) -> Self {
        match error {
            VariableError::Unclosed => Self::Unclosed,
            VariableError::NotAVariable { inside } => Self::NotAVariable { inside },
            VariableError::InvalidName { inside } => Self::InvalidName { inside },
        }
    }
}

/// Why a network profile does not make a route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InvalidProfileItem {
    DoesNotLoad {
        problem: FileProblemItem,
    },
    Variables {
        file: String,
        problems: Vec<VariableProblemItem>,
    },
    Route {
        file: String,
        problems: Vec<RouteProblemItem>,
    },
}

impl From<InvalidProfile> for InvalidProfileItem {
    fn from(invalid: InvalidProfile) -> Self {
        match invalid {
            InvalidProfile::DoesNotLoad(problem) => Self::DoesNotLoad {
                problem: FileProblemItem::from(&*problem),
            },
            InvalidProfile::Variables { file, problems } => Self::Variables {
                file: path(&file),
                problems: problems.into_iter().map(Into::into).collect(),
            },
            InvalidProfile::Route { file, problems } => Self::Route {
                file: path(&file),
                problems: problems.into_iter().map(Into::into).collect(),
            },
        }
    }
}

/// A value of a network profile, as its file writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProfileValueItem {
    KubernetesContext,
    KubernetesNamespace,
    KubernetesResource,
    KubernetesKubeconfig,
    KubernetesKubectl,
    SsmTarget,
    SsmRegion,
    SsmProfile,
    SsmAws,
}

/// Why a network profile is not one its file can hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProfileProblemItem {
    Before { problem: BeforeProblemItem },
    KubernetesWithOthers,
    KubernetesSshSettings,
    KubernetesResource,
    Empty { value: ProfileValueItem },
    HiddenCharacters { value: ProfileValueItem },
    NoWay,
    SsmAndProxy,
    CommandAndSsm,
    SsmNoTarget,
    ProxyNoHost,
    ProxyPort,
    ProxyPasswordWithoutUser,
    Socks4Password,
    CommandAndProxy,
    KeepaliveInterval { max: u32 },
    KeepaliveCount { max: u32 },
    ConnectTimeout { max: u32 },
}

/// A text of a profile's `[before]`, as its file writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum BeforeTextItem {
    Program,
    Args,
}

/// Why a profile's `[before]` is not one its file can hold. Never what was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BeforeProblemItem {
    NoProgram,
    SpacesAround,
    Relative,
    TooManyArguments { max: u32 },
    TooLong { text: BeforeTextItem, max: u32 },
    HiddenCharacters { text: BeforeTextItem },
    OtherVariable { text: BeforeTextItem },
    Timeout { max: u32 },
}

impl From<BeforeText> for BeforeTextItem {
    fn from(text: BeforeText) -> Self {
        match text {
            BeforeText::Program => Self::Program,
            BeforeText::Args => Self::Args,
        }
    }
}

impl From<BeforeProblem> for BeforeProblemItem {
    fn from(problem: BeforeProblem) -> Self {
        match problem {
            BeforeProblem::NoProgram => Self::NoProgram,
            BeforeProblem::SpacesAround => Self::SpacesAround,
            BeforeProblem::Relative => Self::Relative,
            BeforeProblem::TooManyArguments { max } => Self::TooManyArguments { max: small(max) },
            BeforeProblem::TooLong { text, max } => Self::TooLong {
                text: text.into(),
                max: small(max),
            },
            BeforeProblem::HiddenCharacters { text } => {
                Self::HiddenCharacters { text: text.into() }
            }
            BeforeProblem::OtherVariable { text } => Self::OtherVariable { text: text.into() },
            BeforeProblem::Timeout { max } => Self::Timeout { max },
        }
    }
}

fn profile_value(value: ProfileValue) -> ProfileValueItem {
    match value {
        ProfileValue::KubernetesContext => ProfileValueItem::KubernetesContext,
        ProfileValue::KubernetesNamespace => ProfileValueItem::KubernetesNamespace,
        ProfileValue::KubernetesResource => ProfileValueItem::KubernetesResource,
        ProfileValue::KubernetesKubeconfig => ProfileValueItem::KubernetesKubeconfig,
        ProfileValue::KubernetesKubectl => ProfileValueItem::KubernetesKubectl,
        ProfileValue::SsmTarget => ProfileValueItem::SsmTarget,
        ProfileValue::SsmRegion => ProfileValueItem::SsmRegion,
        ProfileValue::SsmProfile => ProfileValueItem::SsmProfile,
        ProfileValue::SsmAws => ProfileValueItem::SsmAws,
    }
}

impl From<ProfileProblem> for ProfileProblemItem {
    fn from(problem: ProfileProblem) -> Self {
        match problem {
            ProfileProblem::Before(problem) => Self::Before {
                problem: problem.into(),
            },
            ProfileProblem::KubernetesWithOthers => Self::KubernetesWithOthers,
            ProfileProblem::KubernetesSshSettings => Self::KubernetesSshSettings,
            ProfileProblem::KubernetesResource => Self::KubernetesResource,
            ProfileProblem::Empty { value } => Self::Empty {
                value: profile_value(value),
            },
            ProfileProblem::HiddenCharacters { value } => Self::HiddenCharacters {
                value: profile_value(value),
            },
            ProfileProblem::NoWay => Self::NoWay,
            ProfileProblem::SsmAndProxy => Self::SsmAndProxy,
            ProfileProblem::CommandAndSsm => Self::CommandAndSsm,
            ProfileProblem::SsmNoTarget => Self::SsmNoTarget,
            ProfileProblem::ProxyNoHost => Self::ProxyNoHost,
            ProfileProblem::ProxyPort => Self::ProxyPort,
            ProfileProblem::ProxyPasswordWithoutUser => Self::ProxyPasswordWithoutUser,
            ProfileProblem::Socks4Password => Self::Socks4Password,
            ProfileProblem::CommandAndProxy => Self::CommandAndProxy,
            ProfileProblem::KeepaliveInterval { max } => Self::KeepaliveInterval { max },
            ProfileProblem::KeepaliveCount { max } => Self::KeepaliveCount { max },
            ProfileProblem::ConnectTimeout { max } => Self::ConnectTimeout { max },
        }
    }
}

/// Why a tool's page path is not one a web address holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WebPathProblemItem {
    NoLeadingSlash { path: String },
    TooLong { max: u32 },
    Character { path: String, character: String },
}

impl From<WebPathProblem> for WebPathProblemItem {
    fn from(problem: WebPathProblem) -> Self {
        match problem {
            WebPathProblem::NoLeadingSlash { path } => Self::NoLeadingSlash { path },
            WebPathProblem::TooLong { max } => Self::TooLong { max: small(max) },
            WebPathProblem::Character { path, character } => Self::Character {
                path: path.escape_debug().to_string(),
                character: character.escape_debug().to_string(),
            },
        }
    }
}

/// Why an argument of a tool, as written, is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolArgumentItem {
    Unclosed { argument: String },
    Secret { name: String },
    NotAPlaceholder { name: String },
}

impl From<ArgumentProblem> for ToolArgumentItem {
    fn from(problem: ArgumentProblem) -> Self {
        match problem {
            ArgumentProblem::Unclosed { argument } => Self::Unclosed { argument },
            ArgumentProblem::Secret { name } => Self::Secret { name },
            ArgumentProblem::NotAPlaceholder { name } => Self::NotAPlaceholder { name },
        }
    }
}

/// Why the person's tools are not a list their file can hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolsProblemItem {
    ToolName {
        name: String,
    },
    NoProgram {
        name: String,
    },
    ProgramControlCharacter {
        name: String,
    },
    Argument {
        name: String,
        problem: ToolArgumentItem,
    },
    DefinedTwice {
        name: String,
    },
    TimeLimit {
        name: String,
        max: u32,
    },
    /// What would be written does not read back: the reader's words.
    WouldNotReadBack {
        detail: String,
    },
}

impl From<ToolsProblem> for ToolsProblemItem {
    fn from(problem: ToolsProblem) -> Self {
        match problem {
            ToolsProblem::ToolName { name } => Self::ToolName { name },
            ToolsProblem::NoProgram { name } => Self::NoProgram { name },
            ToolsProblem::ProgramControlCharacter { name } => {
                Self::ProgramControlCharacter { name }
            }
            ToolsProblem::Argument { name, problem } => Self::Argument {
                name,
                problem: problem.into(),
            },
            ToolsProblem::DefinedTwice { name } => Self::DefinedTwice { name },
            ToolsProblem::TimeLimit { name, max } => Self::TimeLimit { name, max },
            ToolsProblem::WouldNotReadBack { detail } => Self::WouldNotReadBack { detail },
        }
    }
}

/// Why a color scheme is not one its file can hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SchemeProblemItem {
    NameEmpty,
    /// `field` is the scheme's key as written; `color` the value given.
    NotAColor {
        field: String,
        color: String,
    },
    /// The TOML writer's words.
    WouldNotWrite {
        detail: String,
    },
}

impl From<SchemeProblem> for SchemeProblemItem {
    fn from(problem: SchemeProblem) -> Self {
        match problem {
            SchemeProblem::NameEmpty => Self::NameEmpty,
            SchemeProblem::NotAColor { field, color } => Self::NotAColor { field, color },
            SchemeProblem::WouldNotWrite { detail } => Self::WouldNotWrite { detail },
        }
    }
}

/// Why a snippet is not one the app takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SnippetProblemItem {
    LineEmpty,
    LineControlCharacter,
    LineUnclosed,
    LineNotAVariable {
        name: String,
    },
    KeysEmpty,
    Keys {
        problem: ShortcutProblemItem,
    },
    InvalidId {
        id: String,
        problem: IdProblemItem,
    },
    /// The TOML writer's words.
    WouldNotWrite {
        detail: String,
    },
}

impl From<SnippetProblem> for SnippetProblemItem {
    fn from(problem: SnippetProblem) -> Self {
        match problem {
            SnippetProblem::LineEmpty => Self::LineEmpty,
            SnippetProblem::LineControlCharacter => Self::LineControlCharacter,
            SnippetProblem::LineUnclosed => Self::LineUnclosed,
            SnippetProblem::LineNotAVariable { name } => Self::LineNotAVariable { name },
            SnippetProblem::KeysEmpty => Self::KeysEmpty,
            SnippetProblem::Keys(problem) => Self::Keys {
                problem: crate::reasons::shortcut_problem(problem),
            },
            SnippetProblem::InvalidId { id, reason } => Self::InvalidId {
                id,
                problem: reason.into(),
            },
            SnippetProblem::WouldNotWrite { detail } => Self::WouldNotWrite { detail },
        }
    }
}
