//! The transport's typed problems as a session's failure kinds (SSH-236): the same values,
//! in types the window reads, with no sentence of English.

use spelaion_transport::{
    AlgorithmKind, CertificateProblem, ChannelRequest, ChannelStep, CommandProblem, ConnectProblem,
    HopProblem, HostLineProblem, KeyProblem, LegacySwitch, RouteProblem,
};

use crate::before_connect::Stopped;
use crate::secrets::SecretError;
use crate::session::{
    AlgorithmFailure, CertificateFailure, ChannelAsked, ChannelStepFailure, ConnectFailure,
    FailedHop, FailureKind, HopCommandFailure, HopFailure, HostLineFailure, KeyFailure,
    LegacySwitchFailure, RouteFailure,
};

/// Why a host was not reached for something other than a session (the explorer, a container,
/// `kubectl` on a host): as a session's failure kind, with what the tool that runs before
/// connecting said when it stopped it. It prints in the English the CLI and the agents read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", .0.english)]
pub struct Unreached(Box<Why>);

/// What [`Unreached`] holds, boxed: a failure kind is large, and errors are passed by value.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Why {
    kind: FailureKind,
    said: Option<String>,
    english: String,
}

impl Unreached {
    /// Why, as a session's failure would say it.
    pub fn kind(&self) -> &FailureKind {
        &self.0.kind
    }

    /// The last of what the tool that runs before connecting printed, when it stopped the
    /// connection and printed something: its own words.
    pub fn said(&self) -> Option<&str> {
        self.0.said.as_deref()
    }

    /// A transport error.
    pub(crate) fn transport(error: &spelaion_transport::TransportError) -> Self {
        Self(Box::new(Why {
            kind: crate::actor::failure_kind(error),
            said: None,
            english: error.to_string(),
        }))
    }

    /// The tool that runs before connecting stopped it.
    pub(crate) fn stopped(stopped: &Stopped) -> Self {
        Self(Box::new(Why {
            kind: stopped.kind.clone(),
            said: stopped.output_tail(),
            english: stopped.described(),
        }))
    }

    /// A password of the route was not read. Its English is the person's, with what the
    /// program wrote to its error output: it is shown to the person alone.
    pub(crate) fn secrets(error: &SecretError) -> Self {
        Self(Box::new(Why {
            kind: FailureKind::Secrets {
                problem: error.failure(),
            },
            said: None,
            english: error.for_person(),
        }))
    }

    /// Reading the route's passwords stopped before it ended.
    pub(crate) fn secrets_stopped() -> Self {
        Self(Box::new(Why {
            kind: FailureKind::SecretsStopped,
            said: None,
            english: "reading the route's passwords stopped".into(),
        }))
    }

    /// The core is closing.
    pub fn closing() -> Self {
        Self(Box::new(Why {
            kind: FailureKind::CoreClosing,
            said: None,
            english: "the core is closing".into(),
        }))
    }

    /// A channel the route could not give: unreached, or refused for being full.
    pub(crate) fn unavailable(
        unavailable: crate::routes::Unavailable,
    ) -> Result<Self, crate::routes::Refusal> {
        match unavailable {
            crate::routes::Unavailable::Failed(error) => Ok(Self::transport(&error)),
            crate::routes::Unavailable::BeforeConnect(stopped) => Ok(Self::stopped(&stopped)),
            crate::routes::Unavailable::Closing => Ok(Self::closing()),
            crate::routes::Unavailable::Refused(refused) => Err(refused),
        }
    }

    /// An agent's refusal, in the words the agent reads (`kubectl` on a host for an agent):
    /// never shown in the window, which never asks for it.
    pub(crate) fn for_agent(message: String) -> Self {
        Self(Box::new(Why {
            kind: FailureKind::Other {
                detail: message.clone(),
            },
            said: None,
            english: message,
        }))
    }
}

/// A key file's problem as a failure kind reads it (the keys page's agent loading, too).
pub fn key_failure(problem: &KeyProblem) -> KeyFailure {
    match problem {
        KeyProblem::Unreadable { path, detail } => KeyFailure::Unreadable {
            path: path.clone(),
            detail: detail.clone(),
        },
        KeyProblem::UnsupportedCipher { path, cipher } => KeyFailure::UnsupportedCipher {
            path: path.clone(),
            cipher: cipher.clone(),
        },
        KeyProblem::WrongPassphrase { path, asked } => KeyFailure::WrongPassphrase {
            path: path.clone(),
            asked: *asked,
        },
    }
}

fn certificate_failure(problem: &CertificateProblem) -> CertificateFailure {
    match problem {
        CertificateProblem::NotHostCertificate => CertificateFailure::NotHostCertificate,
        CertificateProblem::NotValidYet => CertificateFailure::NotValidYet,
        CertificateProblem::Expired => CertificateFailure::Expired,
        CertificateProblem::BadSignature => CertificateFailure::BadSignature,
        CertificateProblem::CriticalOptions => CertificateFailure::CriticalOptions,
        CertificateProblem::NoPrincipals => CertificateFailure::NoPrincipals,
        CertificateProblem::NotForHost { host, principals } => CertificateFailure::NotForHost {
            host: host.clone(),
            principals: principals.clone(),
        },
    }
}

fn host_line_failure(problem: &HostLineProblem) -> HostLineFailure {
    match problem {
        HostLineProblem::InvalidEntry => HostLineFailure::InvalidEntry,
        HostLineProblem::InvalidKey => HostLineFailure::InvalidKey,
        HostLineProblem::InvalidHashedHost => HostLineFailure::InvalidHashedHost,
        HostLineProblem::UnknownMarker => HostLineFailure::UnknownMarker,
        HostLineProblem::Certificate(problem) => HostLineFailure::Certificate {
            problem: certificate_failure(problem),
        },
    }
}

fn channel_asked(request: &ChannelRequest) -> ChannelAsked {
    match request {
        ChannelRequest::Terminal => ChannelAsked::Terminal,
        ChannelRequest::Variable { name } => ChannelAsked::Variable { name: name.clone() },
        ChannelRequest::AgentForwarding => ChannelAsked::AgentForwarding,
        ChannelRequest::X11Forwarding => ChannelAsked::X11Forwarding,
        ChannelRequest::Shell => ChannelAsked::Shell,
        ChannelRequest::Command => ChannelAsked::Command,
        ChannelRequest::Subsystem { name } => ChannelAsked::Subsystem { name: name.clone() },
    }
}

fn channel_step(step: &ChannelStep) -> ChannelStepFailure {
    match step {
        ChannelStep::OpenSession => ChannelStepFailure::OpenSession,
        ChannelStep::RemoteForward => ChannelStepFailure::RemoteForward,
        ChannelStep::Ask(request) => ChannelStepFailure::Ask {
            request: channel_asked(request),
        },
        ChannelStep::Resize => ChannelStepFailure::Resize,
        ChannelStep::Send => ChannelStepFailure::Send,
        ChannelStep::SendEnd => ChannelStepFailure::SendEnd,
    }
}

pub(crate) fn hop_failure(problem: &HopProblem) -> HopFailure {
    match problem {
        HopProblem::Said { detail } => HopFailure::Said {
            detail: detail.clone(),
        },
        HopProblem::Key(problem) => HopFailure::Key {
            problem: key_failure(problem),
        },
        HopProblem::CertificateUnreadable { path, detail } => HopFailure::CertificateUnreadable {
            path: path.clone(),
            detail: detail.clone(),
        },
        HopProblem::CertificateNotForKey { certificate, key } => HopFailure::CertificateNotForKey {
            certificate: certificate.clone(),
            key: key.clone(),
        },
        HopProblem::AgentSigning { detail } => HopFailure::AgentSigning {
            detail: detail.clone(),
        },
        HopProblem::KnownHostsUnreadable { file, detail } => HopFailure::KnownHostsUnreadable {
            file: file.clone(),
            detail: detail.clone(),
        },
        HopProblem::KnownHostsLine {
            file,
            line,
            problem,
        } => HopFailure::KnownHostsLine {
            file: file.clone(),
            line: *line,
            problem: host_line_failure(problem),
        },
        HopProblem::FingerprintNotStored { file, detail } => HopFailure::FingerprintNotStored {
            file: file.clone(),
            detail: detail.clone(),
        },
        HopProblem::Channel { step, detail } => HopFailure::Channel {
            step: channel_step(step),
            detail: detail.clone(),
        },
        HopProblem::Refused { request } => HopFailure::Refused {
            request: channel_asked(request),
        },
        HopProblem::ChannelClosed => HopFailure::ChannelClosed,
        HopProblem::ServerClosed { detail } => HopFailure::ServerClosed {
            detail: detail.clone(),
        },
        HopProblem::ConnectionEnded => HopFailure::ConnectionEnded,
    }
}

pub(crate) fn route_failure(problem: &RouteProblem) -> RouteFailure {
    match problem {
        RouteProblem::NoHops => RouteFailure::NoHops,
        RouteProblem::ConnectionNeedsHop => RouteFailure::ConnectionNeedsHop,
        RouteProblem::NoSession => RouteFailure::NoSession,
        RouteProblem::NoX11Cookie => RouteFailure::NoX11Cookie,
        RouteProblem::Down { hop, host, problem } => RouteFailure::Down {
            hop: FailedHop::at(*hop, host),
            problem: hop_failure(problem),
        },
        RouteProblem::Closed => RouteFailure::Closed,
        RouteProblem::ClosedWhileOpening => RouteFailure::ClosedWhileOpening,
        RouteProblem::KnockThroughProxy => RouteFailure::KnockThroughProxy,
        RouteProblem::KnockBeforeCommand => RouteFailure::KnockBeforeCommand,
        RouteProblem::CommandBehindProxy => RouteFailure::CommandBehindProxy,
        RouteProblem::CommandNotFirst => RouteFailure::CommandNotFirst,
    }
}

fn command_failure(problem: &CommandProblem) -> HopCommandFailure {
    match problem {
        CommandProblem::QuoteNotClosed => HopCommandFailure::QuoteNotClosed,
        CommandProblem::Empty => HopCommandFailure::Empty,
        CommandProblem::HostIsOption { host } => {
            HopCommandFailure::HostIsOption { host: host.clone() }
        }
        CommandProblem::NotLaunched { program, detail } => HopCommandFailure::NotLaunched {
            program: program.clone(),
            detail: detail.clone(),
        },
        CommandProblem::NotTied { program, detail } => HopCommandFailure::NotTied {
            program: program.clone(),
            detail: detail.clone(),
        },
    }
}

pub(crate) fn connect_failure(problem: &ConnectProblem) -> ConnectFailure {
    match problem {
        ConnectProblem::Said { detail } => ConnectFailure::Said {
            detail: detail.clone(),
        },
        ConnectProblem::NoCommonAlgorithm(none) => {
            let (legacy, switch) = match &none.legacy {
                None => (Vec::new(), None),
                Some((legacy, switch)) => (
                    legacy.clone(),
                    Some(match switch {
                        LegacySwitch::Off => LegacySwitchFailure::Off,
                        LegacySwitch::JumpServer => LegacySwitchFailure::JumpServer,
                    }),
                ),
            };
            ConnectFailure::NoCommonAlgorithm {
                algorithm: match none.kind {
                    AlgorithmKind::KeyExchange => AlgorithmFailure::KeyExchange,
                    AlgorithmKind::HostKeyType => AlgorithmFailure::HostKeyType,
                    AlgorithmKind::Cipher => AlgorithmFailure::Cipher,
                    AlgorithmKind::Mac => AlgorithmFailure::Mac,
                    AlgorithmKind::Compression => AlgorithmFailure::Compression,
                },
                server: none.server.clone(),
                ours: none.ours.clone(),
                legacy,
                switch,
            }
        }
        ConnectProblem::Command(problem) => ConnectFailure::Command {
            problem: command_failure(problem),
        },
        ConnectProblem::CommandSaid { problem, said } => ConnectFailure::CommandSaid {
            problem: Box::new(connect_failure(problem)),
            said: said.clone(),
        },
    }
}
