//! The parts of a session's failure the core types since SSH-236, as the page reads them: what
//! failed at a hop, the route, a hop's connection, a password of the route, a before-connect
//! tool's program and arguments. Values only; `detail` is what a server, the SSH library, the
//! system or another program said, shown as given.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::tools::{ArgumentProblem, ProgramMissing};
use spelaionssh_core::{
    AlgorithmFailure, CertificateFailure, ChannelAsked, ChannelStepFailure, ConnectFailure,
    HopCommandFailure, HopFailure, HostLineFailure, KeyFailure, KeychainFailure,
    LegacySwitchFailure, ProgramHow, RouteFailure, Said, SecretFailure, SecretProgram, SecretWhose,
};

use crate::sessions::FailedHopItem;

fn path(path: std::path::PathBuf) -> String {
    path.display().to_string()
}

fn small(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Why a key file gave no key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KeyFailureItem {
    /// It could not be read, or reads as no key: the system's or the key reader's words.
    Unreadable {
        path: String,
        detail: String,
    },
    UnsupportedCipher {
        path: String,
        cipher: String,
    },
    WrongPassphrase {
        path: String,
        asked: u32,
    },
}

impl From<KeyFailure> for KeyFailureItem {
    fn from(problem: KeyFailure) -> Self {
        match problem {
            KeyFailure::Unreadable { path: p, detail } => Self::Unreadable {
                path: path(p),
                detail,
            },
            KeyFailure::UnsupportedCipher { path: p, cipher } => Self::UnsupportedCipher {
                path: path(p),
                cipher,
            },
            KeyFailure::WrongPassphrase { path: p, asked } => Self::WrongPassphrase {
                path: path(p),
                asked,
            },
        }
    }
}

/// Why a host certificate is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CertificateFailureItem {
    NotHostCertificate,
    NotValidYet,
    Expired,
    BadSignature,
    CriticalOptions,
    NoPrincipals,
    NotForHost {
        host: String,
        principals: Vec<String>,
    },
}

impl From<CertificateFailure> for CertificateFailureItem {
    fn from(problem: CertificateFailure) -> Self {
        match problem {
            CertificateFailure::NotHostCertificate => Self::NotHostCertificate,
            CertificateFailure::NotValidYet => Self::NotValidYet,
            CertificateFailure::Expired => Self::Expired,
            CertificateFailure::BadSignature => Self::BadSignature,
            CertificateFailure::CriticalOptions => Self::CriticalOptions,
            CertificateFailure::NoPrincipals => Self::NoPrincipals,
            CertificateFailure::NotForHost { host, principals } => {
                Self::NotForHost { host, principals }
            }
        }
    }
}

/// Why a `known_hosts` line that names the host cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HostLineFailureItem {
    InvalidEntry,
    InvalidKey,
    InvalidHashedHost,
    UnknownMarker,
    Certificate { problem: CertificateFailureItem },
}

impl From<HostLineFailure> for HostLineFailureItem {
    fn from(problem: HostLineFailure) -> Self {
        match problem {
            HostLineFailure::InvalidEntry => Self::InvalidEntry,
            HostLineFailure::InvalidKey => Self::InvalidKey,
            HostLineFailure::InvalidHashedHost => Self::InvalidHashedHost,
            HostLineFailure::UnknownMarker => Self::UnknownMarker,
            HostLineFailure::Certificate { problem } => Self::Certificate {
                problem: problem.into(),
            },
        }
    }
}

/// What a session channel asked its server for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChannelAskedItem {
    Terminal,
    Variable { name: String },
    AgentForwarding,
    X11Forwarding,
    Shell,
    Command,
    Subsystem { name: String },
}

impl From<ChannelAsked> for ChannelAskedItem {
    fn from(asked: ChannelAsked) -> Self {
        match asked {
            ChannelAsked::Terminal => Self::Terminal,
            ChannelAsked::Variable { name } => Self::Variable { name },
            ChannelAsked::AgentForwarding => Self::AgentForwarding,
            ChannelAsked::X11Forwarding => Self::X11Forwarding,
            ChannelAsked::Shell => Self::Shell,
            ChannelAsked::Command => Self::Command,
            ChannelAsked::Subsystem { name } => Self::Subsystem { name },
        }
    }
}

/// What a connection was doing on a channel when it failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChannelStepItem {
    OpenSession,
    RemoteForward,
    Ask { request: ChannelAskedItem },
    Resize,
    Send,
    SendEnd,
}

impl From<ChannelStepFailure> for ChannelStepItem {
    fn from(step: ChannelStepFailure) -> Self {
        match step {
            ChannelStepFailure::OpenSession => Self::OpenSession,
            ChannelStepFailure::RemoteForward => Self::RemoteForward,
            ChannelStepFailure::Ask { request } => Self::Ask {
                request: request.into(),
            },
            ChannelStepFailure::Resize => Self::Resize,
            ChannelStepFailure::Send => Self::Send,
            ChannelStepFailure::SendEnd => Self::SendEnd,
        }
    }
}

/// What failed at a hop that was reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HopFailureItem {
    /// What the SSH library or the server said.
    Said {
        detail: String,
    },
    Key {
        problem: KeyFailureItem,
    },
    CertificateUnreadable {
        path: String,
        detail: String,
    },
    CertificateNotForKey {
        certificate: String,
        key: String,
    },
    AgentSigning {
        detail: String,
    },
    KnownHostsUnreadable {
        file: String,
        detail: String,
    },
    /// Its line counts from 1.
    KnownHostsLine {
        file: String,
        line: u32,
        problem: HostLineFailureItem,
    },
    FingerprintNotStored {
        file: String,
        detail: String,
    },
    Channel {
        step: ChannelStepItem,
        detail: String,
    },
    Refused {
        request: ChannelAskedItem,
    },
    ChannelClosed,
    ServerClosed {
        detail: String,
    },
    ConnectionEnded,
}

impl From<HopFailure> for HopFailureItem {
    fn from(problem: HopFailure) -> Self {
        match problem {
            HopFailure::Said { detail } => Self::Said { detail },
            HopFailure::Key { problem } => Self::Key {
                problem: problem.into(),
            },
            HopFailure::CertificateUnreadable { path: p, detail } => Self::CertificateUnreadable {
                path: path(p),
                detail,
            },
            HopFailure::CertificateNotForKey { certificate, key } => Self::CertificateNotForKey {
                certificate: path(certificate),
                key: path(key),
            },
            HopFailure::AgentSigning { detail } => Self::AgentSigning { detail },
            HopFailure::KnownHostsUnreadable { file, detail } => Self::KnownHostsUnreadable {
                file: path(file),
                detail,
            },
            HopFailure::KnownHostsLine {
                file,
                line,
                problem,
            } => Self::KnownHostsLine {
                file: path(file),
                line: small(line),
                problem: problem.into(),
            },
            HopFailure::FingerprintNotStored { file, detail } => Self::FingerprintNotStored {
                file: path(file),
                detail,
            },
            HopFailure::Channel { step, detail } => Self::Channel {
                step: step.into(),
                detail,
            },
            HopFailure::Refused { request } => Self::Refused {
                request: request.into(),
            },
            HopFailure::ChannelClosed => Self::ChannelClosed,
            HopFailure::ServerClosed { detail } => Self::ServerClosed { detail },
            HopFailure::ConnectionEnded => Self::ConnectionEnded,
        }
    }
}

/// Why a route could not be opened or used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RouteFailureItem {
    NoHops,
    ConnectionNeedsHop,
    NoSession,
    NoX11Cookie,
    Down {
        hop: FailedHopItem,
        problem: HopFailureItem,
    },
    Closed,
    ClosedWhileOpening,
    KnockThroughProxy,
    KnockBeforeCommand,
    CommandBehindProxy,
    CommandNotFirst,
}

impl From<RouteFailure> for RouteFailureItem {
    fn from(problem: RouteFailure) -> Self {
        match problem {
            RouteFailure::NoHops => Self::NoHops,
            RouteFailure::ConnectionNeedsHop => Self::ConnectionNeedsHop,
            RouteFailure::NoSession => Self::NoSession,
            RouteFailure::NoX11Cookie => Self::NoX11Cookie,
            RouteFailure::Down { hop, problem } => Self::Down {
                hop: hop.into(),
                problem: problem.into(),
            },
            RouteFailure::Closed => Self::Closed,
            RouteFailure::ClosedWhileOpening => Self::ClosedWhileOpening,
            RouteFailure::KnockThroughProxy => Self::KnockThroughProxy,
            RouteFailure::KnockBeforeCommand => Self::KnockBeforeCommand,
            RouteFailure::CommandBehindProxy => Self::CommandBehindProxy,
            RouteFailure::CommandNotFirst => Self::CommandNotFirst,
        }
    }
}

/// The kind of algorithm a handshake found nothing in common for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AlgorithmItem {
    KeyExchange,
    HostKeyType,
    Cipher,
    Mac,
    Compression,
}

/// Where the `legacy_algorithms` switch stands for a hop that offers legacy algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LegacySwitchItem {
    Off,
    JumpServer,
}

/// Why the first hop's external command did not reach it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HopCommandItem {
    QuoteNotClosed,
    Empty,
    HostIsOption { host: String },
    NotLaunched { program: String, detail: String },
    NotTied { program: String, detail: String },
}

impl From<HopCommandFailure> for HopCommandItem {
    fn from(problem: HopCommandFailure) -> Self {
        match problem {
            HopCommandFailure::QuoteNotClosed => Self::QuoteNotClosed,
            HopCommandFailure::Empty => Self::Empty,
            HopCommandFailure::HostIsOption { host } => Self::HostIsOption { host },
            HopCommandFailure::NotLaunched { program, detail } => {
                Self::NotLaunched { program, detail }
            }
            HopCommandFailure::NotTied { program, detail } => Self::NotTied { program, detail },
        }
    }
}

/// Why a hop could not be connected to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConnectFailureItem {
    Said {
        detail: String,
    },
    NoCommonAlgorithm {
        algorithm: AlgorithmItem,
        server: Vec<String>,
        ours: Vec<String>,
        legacy: Vec<String>,
        switch: Option<LegacySwitchItem>,
    },
    Command {
        problem: HopCommandItem,
    },
    /// The handshake through the hop's command failed, and the command said `said`.
    CommandSaid {
        problem: Box<ConnectFailureItem>,
        said: String,
    },
}

impl From<ConnectFailure> for ConnectFailureItem {
    fn from(problem: ConnectFailure) -> Self {
        match problem {
            ConnectFailure::Said { detail } => Self::Said { detail },
            ConnectFailure::NoCommonAlgorithm {
                algorithm,
                server,
                ours,
                legacy,
                switch,
            } => Self::NoCommonAlgorithm {
                algorithm: match algorithm {
                    AlgorithmFailure::KeyExchange => AlgorithmItem::KeyExchange,
                    AlgorithmFailure::HostKeyType => AlgorithmItem::HostKeyType,
                    AlgorithmFailure::Cipher => AlgorithmItem::Cipher,
                    AlgorithmFailure::Mac => AlgorithmItem::Mac,
                    AlgorithmFailure::Compression => AlgorithmItem::Compression,
                },
                server,
                ours,
                legacy,
                switch: switch.map(|switch| match switch {
                    LegacySwitchFailure::Off => LegacySwitchItem::Off,
                    LegacySwitchFailure::JumpServer => LegacySwitchItem::JumpServer,
                }),
            },
            ConnectFailure::Command { problem } => Self::Command {
                problem: problem.into(),
            },
            ConnectFailure::CommandSaid { problem, said } => Self::CommandSaid {
                problem: Box::new((*problem).into()),
                said,
            },
        }
    }
}

/// Whose password could not be read: a hop's, counted from 1, or the proxy's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SecretWhoseItem {
    Hop { number: u32, host: String },
    Proxy { host: String },
}

impl From<SecretWhose> for SecretWhoseItem {
    fn from(whose: SecretWhose) -> Self {
        match whose {
            SecretWhose::Hop { number, host } => Self::Hop { number, host },
            SecretWhose::Proxy { host } => Self::Proxy { host },
        }
    }
}

/// The program that gives a password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SecretProgramItem {
    OnePassword,
    Command,
}

/// How a program that gives a password failed; `detail` and `status` are the system's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProgramHowItem {
    NotRun { program: String, detail: String },
    Exited { program: String, status: String },
    TimedOut { program: String, seconds: u32 },
    PartlyStopped { program: String, seconds: u32 },
    NotText { program: String },
    NoPassword,
}

/// Why the keychain did not give a password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KeychainFailureItem {
    Unavailable,
    Failed { entry: String, detail: String },
    NotKept { entry: String },
}

/// Why a password of the route was not read. `output` is the start of what the password's
/// program wrote to its error output, its own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SecretFailureItem {
    Keychain {
        whose: SecretWhoseItem,
        problem: KeychainFailureItem,
    },
    Env {
        whose: SecretWhoseItem,
        variable: String,
    },
    Program {
        whose: SecretWhoseItem,
        program: SecretProgramItem,
        how: ProgramHowItem,
        #[specta(type = Option<String>)]
        output: Option<Said>,
    },
}

impl From<SecretFailure> for SecretFailureItem {
    fn from(problem: SecretFailure) -> Self {
        match problem {
            SecretFailure::Keychain { whose, problem } => Self::Keychain {
                whose: whose.into(),
                problem: match problem {
                    KeychainFailure::Unavailable => KeychainFailureItem::Unavailable,
                    KeychainFailure::Failed { entry, detail } => {
                        KeychainFailureItem::Failed { entry, detail }
                    }
                    KeychainFailure::NotKept { entry } => KeychainFailureItem::NotKept { entry },
                },
            },
            SecretFailure::Env { whose, variable } => Self::Env {
                whose: whose.into(),
                variable,
            },
            SecretFailure::Program {
                whose,
                program,
                how,
                output,
            } => Self::Program {
                whose: whose.into(),
                program: match program {
                    SecretProgram::OnePassword => SecretProgramItem::OnePassword,
                    SecretProgram::Command => SecretProgramItem::Command,
                },
                how: match how {
                    ProgramHow::NotRun { program, detail } => {
                        ProgramHowItem::NotRun { program, detail }
                    }
                    ProgramHow::Exited { program, status } => {
                        ProgramHowItem::Exited { program, status }
                    }
                    ProgramHow::TimedOut { program, seconds } => ProgramHowItem::TimedOut {
                        program,
                        seconds: u32::try_from(seconds).unwrap_or(u32::MAX),
                    },
                    ProgramHow::PartlyStopped { program, seconds } => {
                        ProgramHowItem::PartlyStopped {
                            program,
                            seconds: u32::try_from(seconds).unwrap_or(u32::MAX),
                        }
                    }
                    ProgramHow::NotText { program } => ProgramHowItem::NotText { program },
                    ProgramHow::NoPassword => ProgramHowItem::NoPassword,
                },
                output,
            },
        }
    }
}

/// A program this machine was to start, and does not have: as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProgramMissingItem {
    NoFile { program: String },
    NotOnPath { program: String },
}

impl From<ProgramMissing> for ProgramMissingItem {
    fn from(missing: ProgramMissing) -> Self {
        match missing {
            ProgramMissing::NoFile { program } => Self::NoFile { program },
            ProgramMissing::NotOnPath { program } => Self::NotOnPath { program },
        }
    }
}

/// Why a tool's arguments could not be made from a server's values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ArgumentProblemItem {
    BraceNotClosed { argument: String },
    NotAPlaceholder { name: String },
    ControlCharacter { name: String },
    BecomesOption { argument: String },
}

impl From<ArgumentProblem> for ArgumentProblemItem {
    fn from(problem: ArgumentProblem) -> Self {
        match problem {
            ArgumentProblem::BraceNotClosed { argument } => Self::BraceNotClosed { argument },
            ArgumentProblem::NotAPlaceholder { name } => Self::NotAPlaceholder { name },
            ArgumentProblem::ControlCharacter { name } => Self::ControlCharacter { name },
            ArgumentProblem::BecomesOption { argument } => Self::BecomesOption { argument },
        }
    }
}
