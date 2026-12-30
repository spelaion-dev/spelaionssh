//! Network profiles (ADR-017, ADR-006, ROUTE-4): the files of `tunnels/`, a server's route.
//!
//! Reading one, checking it and saving it keeping every line that does not change are
//! `spelaion-files`' (ADR-043), as SpelaionDB does them. What is here is what this product makes of
//! one: the route of a server ([`route_of`]), which refuses the ways it does not speak, and the
//! personal folder's names. The program a profile runs first is `profile_before_connect`'s.

use std::io;
use std::path::{Path, PathBuf};

use spelaion_files::FileOf;
pub use spelaion_files::before::{BeforeProblem, BeforeText, ProfileBefore};
use spelaion_files::edit::SaveError;
pub(crate) use spelaion_files::profiles::find_profiles;
use spelaion_files::profiles::{
    MAX_CONNECT_TIMEOUT, MAX_KEEPALIVE_COUNT, MAX_KEEPALIVE_INTERVAL, save_profile,
};
pub use spelaion_files::profiles::{
    ProfileFile, ProfileHop, ProfileKubernetes, ProfileProxy, ProfileProxyKind, ProfileSsm,
    ProfileWay, TUNNELS_DIR, parse_profile,
};

use crate::invalid::{ProfileText, RouteProblem};
use crate::problem::FileProblem;
use crate::profile_before_connect::{self, ServerOf};
use crate::{
    FolderRoot, NetworkOptions, ProfileProblem, ProfileValue, ProxyKind, ResolvedHop,
    ResolvedProxy, ResolvedRoute, SecretOwner, secret_reference,
};

/// A profile, as the route of a server: the hops and proxy of the contract, and the network
/// options its hops take. `base` is the folder its relative paths hang from (the personal
/// folder, or a team folder's repository), and `replaced` its `[before]` with the variables
/// replaced. Every reason it cannot be a server's route is returned together; each is about the
/// profile's file.
pub(crate) fn route_of(
    profile: &ProfileFile,
    base: &Path,
    layer: Option<&FolderRoot>,
    server: ServerOf<'_>,
    name: &str,
    replaced: Option<&ProfileBefore>,
) -> Result<(ResolvedRoute, NetworkOptions), Vec<RouteProblem>> {
    let mut problems = Vec::new();
    let mut problem = |found: RouteProblem| problems.push(found);
    // The route carries the program that has to run first, or is refused: it is never opened as if
    // it had none. What else is wrong with it is said too.
    let before = profile.before.as_ref().and_then(|written| {
        profile_before_connect::may_run(written, layer, server)
            .and_then(|()| {
                profile_before_connect::resolve(name, written, replaced.unwrap_or(written))
            })
            .map_err(&mut problem)
            .ok()
    });
    let way = profile.way_as_written();
    if way.ssm.is_some() {
        problem(RouteProblem::Ssm);
    }
    if way.kubernetes.is_some() {
        problem(RouteProblem::Kubernetes);
    }
    let proxy = way.proxy.as_ref().map(|proxy| {
        let password = proxy.password.as_ref().and_then(|reference| {
            let owner = SecretOwner::ProfileProxy {
                layer: layer.cloned(),
                profile: name.to_owned(),
            };
            secret_reference(&reference.secret, &owner)
                .map_err(|found| problem(RouteProblem::ProxyPassword(found)))
                .ok()
        });
        ResolvedProxy {
            kind: match proxy.kind {
                ProfileProxyKind::Socks5 => ProxyKind::Socks5,
                ProfileProxyKind::Socks4 => ProxyKind::Socks4,
                ProfileProxyKind::Http => ProxyKind::Http,
            },
            host: proxy.host.trim().to_owned(),
            port: proxy.port,
            user: proxy.user.clone(),
            password,
        }
    });
    let mut hops = Vec::with_capacity(way.hops.len());
    for (index, hop) in way.hops.iter().enumerate() {
        let number = index + 1;
        if hop.host.trim().is_empty() {
            problem(RouteProblem::HopNoHost { hop: number });
        }
        if hop.user.trim().is_empty() {
            problem(RouteProblem::HopNoUser { hop: number });
        }
        if hop.port == Some(0) {
            problem(RouteProblem::HopPortZero { hop: number });
        }
        if hop.auth.is_empty() {
            problem(RouteProblem::HopNoAuth { hop: number });
        }
        let password = hop.password.as_ref().and_then(|reference| {
            let owner = SecretOwner::ProfileHop {
                layer: layer.cloned(),
                profile: name.to_owned(),
                hop: index,
            };
            secret_reference(&reference.secret, &owner)
                .map_err(|found| {
                    problem(RouteProblem::HopPassword {
                        hop: number,
                        problem: found,
                    });
                })
                .ok()
        });
        if hop.command.is_some() && layer.is_some() {
            problem(RouteProblem::HopCommandInTeamFolder { hop: number });
        }
        if hop.command.is_some() && index > 0 {
            problem(RouteProblem::HopCommandNotFirst { hop: number });
        }
        let identity_file = hop
            .identity_file
            .as_deref()
            .map(|path| resolve_path(path, base));
        hops.push(ResolvedHop {
            host: hop.host.trim().to_owned(),
            port: hop.port.unwrap_or(22),
            user: hop.user.trim().to_owned(),
            auth: hop.auth.clone(),
            identity_file,
            password,
            command: hop.command.clone(),
            // A profile is SpelaionDB's file and names no certificate (ADR-017): a hop of it
            // has only the one beside its key.
            certificate: None,
        });
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let defaults = NetworkOptions::default();
    let network = NetworkOptions {
        keepalive_interval: match profile.keepalive_interval {
            Some(0) => None,
            Some(seconds) => Some(seconds),
            None => defaults.keepalive_interval,
        },
        keepalive_count: profile.keepalive_count.unwrap_or(defaults.keepalive_count),
        connect_timeout: profile.connect_timeout.unwrap_or(defaults.connect_timeout),
    };
    let route = ResolvedRoute {
        before,
        proxy,
        hops,
    };
    Ok((route, network))
}

/// SpelaionDB's `resolve_path`: `~/` is the home folder, an absolute path is itself, and a
/// relative one hangs from `base`.
pub(crate) fn resolve_path(value: &str, base: &Path) -> PathBuf {
    if let Some(rest) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
        && let Some(home) = crate::folder::home_dir()
    {
        return home.join(rest);
    }
    let path = Path::new(value);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

/// The text values of a profile's way that a route uses, where variables are replaced, labelled as
/// in the file. Not a password (a reference, read as written) nor a command (a program is never
/// chosen by a variable).
pub(crate) fn texts_mut(way: &mut ProfileWay) -> Vec<(ProfileText, &mut String)> {
    let mut texts: Vec<(ProfileText, &mut String)> = Vec::new();
    if let Some(proxy) = &mut way.proxy {
        texts.push((ProfileText::ProxyHost, &mut proxy.host));
        if let Some(user) = &mut proxy.user {
            texts.push((ProfileText::ProxyUser, user));
        }
    }
    for (index, hop) in way.hops.iter_mut().enumerate() {
        let number = index + 1;
        texts.push((ProfileText::HopHost { hop: number }, &mut hop.host));
        texts.push((ProfileText::HopUser { hop: number }, &mut hop.user));
        if let Some(identity_file) = &mut hop.identity_file {
            texts.push((ProfileText::HopIdentityFile { hop: number }, identity_file));
        }
    }
    texts
}

/// Why a profile was not saved or deleted. Its file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("`{name}` cannot be a network profile's name: {reason}")]
    InvalidName {
        name: String,
        reason: crate::IdProblem,
    },

    #[error("{0}")]
    Invalid(ProfileProblem),

    /// The file as it is does not load: it is never rewritten, so nothing in it is lost.
    #[error("not saved, the file as it is does not load: {0}")]
    Refused(FileProblem),

    /// Servers name the profile: deleting it would leave them without a route.
    #[error("the network profile `{name}` is the route of {}: change their `tunnel` first", servers.join(", "))]
    InUse { name: String, servers: Vec<String> },

    #[error("there is no network profile `{name}` in the personal folder")]
    NotFound { name: String },

    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },

    /// What would be written does not read back as the profile given: a fault of this program,
    /// refused rather than written.
    #[error("{}: not saved, the new file would not read back as saved: {detail}", file.display())]
    WouldNotReadBack { file: PathBuf, detail: String },
}

/// The file of profile `name` under the personal folder's `tunnels/`, or why `name` cannot be
/// one: the same rules as a server's id.
pub(crate) fn profile_path(personal: &Path, name: &str) -> Result<PathBuf, ProfileError> {
    profile_file(personal, name).map_err(|reason| ProfileError::InvalidName {
        name: name.to_owned(),
        reason,
    })
}

/// [`profile_path`], with why `name` cannot be a profile's as the id's problem.
pub(crate) fn profile_file(personal: &Path, name: &str) -> Result<PathBuf, crate::IdProblem> {
    if let Some(reason) = crate::folder::invalid_id(name) {
        return Err(reason);
    }
    let mut path = personal.join(TUNNELS_DIR);
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_some() {
            path.push(part);
        } else {
            path.push(format!("{part}.toml"));
        }
    }
    Ok(path)
}

/// What the personal profile `name` says on disk now; `None` when it has no file.
pub fn personal_profile_on_disk(
    personal: &Path,
    name: &str,
) -> Result<Option<ProfileFile>, ProfileError> {
    let file = profile_path(personal, name)?;
    match std::fs::read_to_string(&file) {
        Ok(text) => parse_profile(&file, &text)
            .map(Some)
            .map_err(ProfileError::Refused),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(source) => Err(ProfileError::Io { file, source }),
    }
}

/// Saves `profile` as `name` in the personal folder's `tunnels/`. An existing file keeps its
/// comments, its order and every value that did not change: only the lines of what changed
/// change, so SpelaionDB still reads it. A file that does not load is never rewritten. Returns
/// the file. Its places may have passwords saved for the servers of before
/// ([`password_changes`](crate::password_changes)): who calls this has seen to them.
pub fn save_personal_profile(
    personal: &Path,
    name: &str,
    profile: &ProfileFile,
) -> Result<PathBuf, ProfileError> {
    let file = profile_path(personal, name)?;
    match save_profile(&file, profile, FileOf::Person) {
        Ok(()) => Ok(file),
        Err(SaveError::Invalid(problem)) => Err(match problem_said(&problem.message) {
            Some(problem) => ProfileError::Invalid(problem),
            // Not the profile's own: its `schema_version`, which this program writes.
            None => ProfileError::WouldNotReadBack {
                file,
                detail: problem.message,
            },
        }),
        Err(SaveError::Refused(problem)) => Err(ProfileError::Refused(problem)),
        Err(SaveError::Io { file, source }) => Err(ProfileError::Io { file, source }),
        Err(SaveError::WouldNotReadBack { file, detail }) => {
            Err(ProfileError::WouldNotReadBack { file, detail })
        }
    }
}

/// The reason `message` says: the shared crate gives why a profile was not saved as its sentence,
/// and the window words the reason in its own language.
fn problem_said(message: &str) -> Option<ProfileProblem> {
    let values = [
        ProfileValue::KubernetesContext,
        ProfileValue::KubernetesNamespace,
        ProfileValue::KubernetesResource,
        ProfileValue::KubernetesKubeconfig,
        ProfileValue::KubernetesKubectl,
        ProfileValue::SsmTarget,
        ProfileValue::SsmRegion,
        ProfileValue::SsmProfile,
        ProfileValue::SsmAws,
    ];
    let of_its_program = [BeforeText::Program, BeforeText::Args]
        .into_iter()
        .flat_map(|text| {
            [
                BeforeProblem::TooLong {
                    text,
                    max: ProfileBefore::MAX_TEXT,
                },
                BeforeProblem::HiddenCharacters { text },
                BeforeProblem::OtherVariable { text },
            ]
        })
        .chain([
            BeforeProblem::NoProgram,
            BeforeProblem::SpacesAround,
            BeforeProblem::Relative,
            BeforeProblem::TooManyArguments {
                max: ProfileBefore::MAX_ARGS,
            },
            BeforeProblem::Timeout {
                max: ProfileBefore::MAX_TIMEOUT,
            },
        ])
        .map(ProfileProblem::Before);
    let of_a_value = values.into_iter().flat_map(|value| {
        [
            ProfileProblem::Empty { value },
            ProfileProblem::HiddenCharacters { value },
        ]
    });
    [
        ProfileProblem::KubernetesWithOthers,
        ProfileProblem::KubernetesSshSettings,
        ProfileProblem::KubernetesResource,
        ProfileProblem::NoWay,
        ProfileProblem::SsmAndProxy,
        ProfileProblem::CommandAndSsm,
        ProfileProblem::SsmNoTarget,
        ProfileProblem::ProxyNoHost,
        ProfileProblem::ProxyPort,
        ProfileProblem::ProxyPasswordWithoutUser,
        ProfileProblem::Socks4Password,
        ProfileProblem::CommandAndProxy,
        ProfileProblem::KeepaliveInterval {
            max: MAX_KEEPALIVE_INTERVAL,
        },
        ProfileProblem::KeepaliveCount {
            max: MAX_KEEPALIVE_COUNT,
        },
        ProfileProblem::ConnectTimeout {
            max: MAX_CONNECT_TIMEOUT,
        },
    ]
    .into_iter()
    .chain(of_a_value)
    .chain(of_its_program)
    .find(|problem| problem.to_string() == message)
}
