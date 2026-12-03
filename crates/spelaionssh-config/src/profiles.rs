//! Network profiles (ADR-017, ADR-006, ROUTE-4): the files of `tunnels/`, a server's route.
//!
//! The file is SpelaionDB's, in its format: [`ProfileFile`] mirrors its
//! `crates/spelaion-config/src/model.rs` (`TunnelFile`, `HopConfig`, `ProxyConfig`, `SsmConfig`,
//! `KubernetesProfileConfig`) field for field, in the same order, with the same defaults and the
//! same fields left out when written, so this program refuses what it refuses, reads what it
//! writes, and writes what it reads. A profile is checked as its `validate_tunnel` checks it.
//! SpelaionSSH never adds a field to one, and edits one keeping every line it does not change
//! ([`save_personal_profile`]).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use toml_edit::DocumentMut;

use crate::atomic;
use crate::model::{PasswordRef, check_version};
use crate::problem::{FileProblem, ProblemKind};
use crate::{
    AuthMethod, FolderRoot, NetworkOptions, ProxyKind, ResolvedHop, ResolvedProxy, ResolvedRoute,
    SecretOwner, secret_reference,
};

/// The directory of a layer that holds its network profiles, shared with SpelaionDB.
pub const TUNNELS_DIR: &str = "tunnels";

/// Longest keep-alive interval, count and connect timeout a profile may give (SpelaionDB's
/// `TunnelFile` constants).
const MAX_KEEPALIVE_INTERVAL: u32 = 86_400;
const MAX_KEEPALIVE_COUNT: u32 = 1_000;
const MAX_CONNECT_TIMEOUT: u32 = 600;

/// SpelaionDB's `TunnelFile`: a network profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileFile {
    pub schema_version: u32,
    /// Seconds between keep-alives; 15 when absent, 0 sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive_interval: Option<u32>,
    /// Unanswered keep-alives before the route is down; 3 when absent, 0 never gives up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive_count: Option<u32>,
    /// Seconds each hop may take to answer; 15 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_timeout: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProfileProxy>,
    /// AWS SSM: read so that SpelaionDB's profiles load, refused for a server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssm: Option<ProfileSsm>,
    /// Kubernetes: read so that SpelaionDB's profiles load, refused for a server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kubernetes: Option<ProfileKubernetes>,
    /// Hops in order; the last one is the one that reaches the server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hops: Vec<ProfileHop>,
}

/// SpelaionDB's `ProxyConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileProxy {
    #[serde(rename = "type")]
    pub kind: ProfileProxyKind,
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<PasswordRef>,
}

/// SpelaionDB's `ProxyType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProfileProxyKind {
    Socks5,
    Http,
}

/// SpelaionDB's `SsmConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSsm {
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws: Option<String>,
}

/// SpelaionDB's `KubernetesProfileConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileKubernetes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kubeconfig: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kubectl: Option<String>,
}

/// SpelaionDB's `HopConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileHop {
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub user: String,
    /// `["agent"]` when absent; always written, as SpelaionDB writes it.
    #[serde(default = "default_auth")]
    pub auth: Vec<AuthMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<PasswordRef>,
    /// An external command as the way to this hop (`%h`, `%p`). First hop only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

fn default_auth() -> Vec<AuthMethod> {
    vec![AuthMethod::Agent]
}

/// Reads a profile's text, checked as SpelaionDB checks it when it loads. `file` only names it
/// in the problem. A password written as text is refused without being repeated.
pub fn parse_profile(file: &Path, text: &str) -> Result<ProfileFile, FileProblem> {
    check_version(file, text)?;
    let profile: ProfileFile =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    validate(&profile).map_err(|message| FileProblem::new(file, ProblemKind::Invalid, message))?;
    Ok(profile)
}

/// SpelaionDB's `validate_tunnel`, with its `check_ssm` and `check_kubernetes_profile`: what it
/// refuses is refused here too.
fn validate(profile: &ProfileFile) -> Result<(), String> {
    if let Some(kubernetes) = &profile.kubernetes {
        if !profile.hops.is_empty() || profile.proxy.is_some() || profile.ssm.is_some() {
            return Err(
                "a Kubernetes profile reaches its target through kubectl: it has no \
                        [[hops]], [proxy] or [ssm]"
                    .into(),
            );
        }
        if profile.keepalive_interval.is_some()
            || profile.keepalive_count.is_some()
            || profile.connect_timeout.is_some()
        {
            return Err(
                "keepalive_interval, keepalive_count and connect_timeout are SSH \
                        settings: a Kubernetes profile has none"
                    .into(),
            );
        }
        for (name, value) in [
            ("context", &kubernetes.context),
            ("namespace", &kubernetes.namespace),
            ("resource", &kubernetes.resource),
            ("kubeconfig", &kubernetes.kubeconfig),
            ("kubectl", &kubernetes.kubectl),
        ] {
            check_plain(&format!("kubernetes.{name}"), value.as_ref())?;
        }
        return Ok(());
    }
    if profile.hops.is_empty() && profile.proxy.is_none() && profile.ssm.is_none() {
        return Err(
            "a network profile needs at least one hop in [[hops]], a [proxy], [ssm] or \
             [kubernetes]"
                .into(),
        );
    }
    if let Some(ssm) = &profile.ssm {
        if profile.proxy.is_some() {
            return Err("AWS SSM and a [proxy] cannot both lead to the first hop: keep one".into());
        }
        if profile
            .hops
            .first()
            .is_some_and(|hop| hop.command.is_some())
        {
            return Err(
                "the first hop's command already is the way to it: it cannot go \
                        through AWS SSM too"
                    .into(),
            );
        }
        if ssm.target.trim().is_empty() {
            return Err("ssm.target needs the managed node (i-…, mi-… or an ECS target)".into());
        }
        for (name, value) in [
            ("target", Some(&ssm.target)),
            ("region", ssm.region.as_ref()),
            ("profile", ssm.profile.as_ref()),
            ("aws", ssm.aws.as_ref()),
        ] {
            check_plain(&format!("ssm.{name}"), value)?;
        }
    }
    if let Some(proxy) = &profile.proxy {
        if proxy.host.trim().is_empty() {
            return Err("the proxy needs a host".into());
        }
        if proxy.port == 0 {
            return Err("the proxy's port must be from 1 to 65535".into());
        }
        if proxy.password.is_some() && proxy.user.is_none() {
            return Err(
                "the proxy's password goes with a user: add `user` or remove `password`".into(),
            );
        }
        if profile
            .hops
            .first()
            .is_some_and(|hop| hop.command.is_some())
        {
            return Err(
                "the first hop's command already is the way to it: it cannot go \
                        through the proxy too"
                    .into(),
            );
        }
    }
    if profile
        .keepalive_interval
        .is_some_and(|seconds| seconds > MAX_KEEPALIVE_INTERVAL)
    {
        return Err(format!(
            "keepalive_interval is in seconds, at most {MAX_KEEPALIVE_INTERVAL} (0 turns \
             keep-alives off)"
        ));
    }
    if profile
        .keepalive_count
        .is_some_and(|count| count > MAX_KEEPALIVE_COUNT)
    {
        return Err(format!(
            "keepalive_count is at most {MAX_KEEPALIVE_COUNT} (0 never gives up)"
        ));
    }
    if profile
        .connect_timeout
        .is_some_and(|seconds| seconds == 0 || seconds > MAX_CONNECT_TIMEOUT)
    {
        return Err(format!(
            "connect_timeout is in seconds, from 1 to {MAX_CONNECT_TIMEOUT}"
        ));
    }
    Ok(())
}

/// A value that, when given, is not empty and has no character that hides text (SpelaionDB's
/// `is_hidden_char`: controls, bidirectional overrides, zero-width marks).
fn check_plain(name: &str, value: Option<&String>) -> Result<(), String> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.trim().is_empty() {
        return Err(format!("{name} is empty: leave it out instead"));
    }
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
    };
    if value.chars().any(hidden) {
        return Err(format!("{name} has hidden characters"));
    }
    Ok(())
}

/// A profile file found under a layer's `tunnels/`, read or not.
pub(crate) struct FoundProfile {
    /// Its path under `tunnels/` without the extension, with `/` between folders, as
    /// SpelaionDB names it.
    pub name: String,
    pub file: PathBuf,
    pub state: Result<ProfileFile, FileProblem>,
}

/// Every `*.toml` under `tunnels` (hidden folders aside), read, sorted by name; and what could
/// not be read. A layer with no `tunnels/` has none.
pub(crate) fn find_profiles(tunnels: &Path) -> (Vec<FoundProfile>, Vec<FileProblem>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    if fs::symlink_metadata(tunnels).is_ok() {
        walk(tunnels, "", &mut found, &mut problems);
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    (found, problems)
}

fn walk(dir: &Path, prefix: &str, found: &mut Vec<FoundProfile>, problems: &mut Vec<FileProblem>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            problems.push(FileProblem::new(
                dir,
                ProblemKind::Unreadable,
                format!("the folder could not be read: {error}"),
            ));
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            problems.push(FileProblem::new(
                &path,
                ProblemKind::Unreadable,
                "its name is not valid text",
            ));
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if !name.starts_with('.') {
                walk(&path, &format!("{prefix}{name}/"), found, problems);
            }
            continue;
        }
        let Some(stem) = name.strip_suffix(".toml") else {
            continue;
        };
        let state = fs::read_to_string(&path)
            .map_err(|error| {
                FileProblem::new(
                    &path,
                    ProblemKind::Unreadable,
                    format!("it could not be read: {error}"),
                )
            })
            .and_then(|text| parse_profile(&path, &text));
        found.push(FoundProfile {
            name: format!("{prefix}{stem}"),
            file: path,
            state,
        });
    }
}

/// A profile, as the route of a server: the hops and proxy of the contract, and the network
/// options its hops take. `base` is the folder its relative paths hang from (the personal
/// folder, or a team folder's repository). Every reason it cannot be a server's route is
/// returned together, each naming the profile's file.
pub(crate) fn route_of(
    profile: &ProfileFile,
    file: &Path,
    base: &Path,
    layer: Option<&FolderRoot>,
    name: &str,
) -> Result<(ResolvedRoute, NetworkOptions), Vec<String>> {
    let mut problems = Vec::new();
    let mut problem = |message: String| problems.push(format!("{}: {message}", file.display()));
    if profile.ssm.is_some() {
        problem(
            "it goes through AWS SSM (`[ssm]`), which SpelaionSSH does not speak: a server \
             cannot use it"
                .into(),
        );
    }
    if profile.kubernetes.is_some() {
        problem(
            "it is a Kubernetes port-forward (`[kubernetes]`), which SpelaionSSH does not speak: \
             a server cannot use it"
                .into(),
        );
    }
    let proxy = profile.proxy.as_ref().map(|proxy| {
        let password = proxy.password.as_ref().and_then(|reference| {
            let owner = SecretOwner::ProfileProxy {
                layer: layer.cloned(),
                profile: name.to_owned(),
            };
            secret_reference(&reference.secret, &owner)
                .map_err(|message| problem(format!("the proxy's `password`: {message}")))
                .ok()
        });
        ResolvedProxy {
            kind: match proxy.kind {
                ProfileProxyKind::Socks5 => ProxyKind::Socks5,
                ProfileProxyKind::Http => ProxyKind::Http,
            },
            host: proxy.host.trim().to_owned(),
            port: proxy.port,
            user: proxy.user.clone(),
            password,
        }
    });
    let mut hops = Vec::with_capacity(profile.hops.len());
    for (index, hop) in profile.hops.iter().enumerate() {
        let number = index + 1;
        if hop.host.trim().is_empty() {
            problem(format!("hop {number} has no host"));
        }
        if hop.user.trim().is_empty() {
            problem(format!("hop {number} has no user"));
        }
        if hop.port == Some(0) {
            problem(format!("hop {number}'s port is 0"));
        }
        if hop.auth.is_empty() {
            problem(format!(
                "hop {number}'s `auth` lists no way to authenticate"
            ));
        }
        let password = hop.password.as_ref().and_then(|reference| {
            let owner = SecretOwner::ProfileHop {
                layer: layer.cloned(),
                profile: name.to_owned(),
                hop: index,
            };
            secret_reference(&reference.secret, &owner)
                .map_err(|message| problem(format!("hop {number}'s `password`: {message}")))
                .ok()
        });
        if hop.command.is_some() && layer.is_some() {
            problem(format!(
                "hop {number}: a team folder's file never chooses a program to run (`command`)"
            ));
        }
        if hop.command.is_some() && index > 0 {
            problem(format!(
                "hop {number}: only the first hop can be reached by a command"
            ));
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
    Ok((ResolvedRoute { proxy, hops }, network))
}

/// SpelaionDB's `resolve_path`: `~/` is the home folder, an absolute path is itself, and a
/// relative one hangs from `base`.
fn resolve_path(value: &str, base: &Path) -> PathBuf {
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

/// The text values of a profile a route uses, where variables are replaced, labelled as in the
/// file. Not a password (a reference, read as written) nor a command (a program is never chosen
/// by a variable).
pub(crate) fn texts_mut(profile: &mut ProfileFile) -> Vec<(String, &mut String)> {
    let mut texts: Vec<(String, &mut String)> = Vec::new();
    if let Some(proxy) = &mut profile.proxy {
        texts.push(("proxy.host".into(), &mut proxy.host));
        if let Some(user) = &mut proxy.user {
            texts.push(("proxy.user".into(), user));
        }
    }
    for (index, hop) in profile.hops.iter_mut().enumerate() {
        let number = index + 1;
        texts.push((format!("hop {number}'s host"), &mut hop.host));
        texts.push((format!("hop {number}'s user"), &mut hop.user));
        if let Some(identity_file) = &mut hop.identity_file {
            texts.push((format!("hop {number}'s identity_file"), identity_file));
        }
    }
    texts
}

/// Why a profile was not saved or deleted. Its file, if it had one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("`{name}` cannot be a network profile's name: {reason}")]
    InvalidName { name: String, reason: &'static str },

    #[error("{0}")]
    Invalid(String),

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
    if let Some(reason) = crate::folder::invalid_id_reason(name) {
        return Err(ProfileError::InvalidName {
            name: name.to_owned(),
            reason,
        });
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

/// Saves `profile` as `name` in the personal folder's `tunnels/`. An existing file keeps its
/// comments, its order and every value that did not change: only the lines of what changed
/// change, so SpelaionDB still reads it. A file that does not load is never rewritten. Returns
/// the file.
pub fn save_personal_profile(
    personal: &Path,
    name: &str,
    profile: &ProfileFile,
) -> Result<PathBuf, ProfileError> {
    let file = profile_path(personal, name)?;
    validate(profile).map_err(ProfileError::Invalid)?;
    let io_error = |source| ProfileError::Io {
        file: file.clone(),
        source,
    };
    let mut fresh: DocumentMut = toml::to_string(profile)
        .map_err(|error| ProfileError::WouldNotReadBack {
            file: file.clone(),
            detail: error.to_string(),
        })?
        .parse()
        .map_err(
            |error: toml_edit::TomlError| ProfileError::WouldNotReadBack {
                file: file.clone(),
                detail: error.message().to_owned(),
            },
        )?;
    // `[proxy]` and each `[[hops]]` stay tables; what is inside them (a password reference) is
    // written inline: `password = { secret = "…" }`.
    let root = fresh.as_table_mut();
    for name in ["proxy", "ssm", "kubernetes"] {
        if let Some(table) = root.get_mut(name).and_then(|item| item.as_table_mut()) {
            crate::save::inline_below(table, &[]);
        }
    }
    if let Some(hops) = root
        .get_mut("hops")
        .and_then(|item| item.as_array_of_tables_mut())
    {
        for hop in hops.iter_mut() {
            crate::save::inline_below(hop, &[]);
        }
    }
    let existing = match fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(io_error(error)),
    };
    let text = match &existing {
        Some(old) => {
            parse_profile(&file, old).map_err(ProfileError::Refused)?;
            let mut document: DocumentMut =
                old.parse().map_err(|error: toml_edit::TomlError| {
                    ProfileError::WouldNotReadBack {
                        file: file.clone(),
                        detail: error.message().to_owned(),
                    }
                })?;
            crate::save::merge_tables(document.as_table_mut(), fresh.as_table(), false);
            document.to_string()
        }
        None => fresh.to_string(),
    };
    match parse_profile(&file, &text) {
        Ok(read_back) if read_back == *profile => {}
        Ok(_) => {
            return Err(ProfileError::WouldNotReadBack {
                file,
                detail: "a value differs".into(),
            });
        }
        Err(problem) => {
            return Err(ProfileError::WouldNotReadBack {
                file,
                detail: problem.message,
            });
        }
    }
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(file);
    }
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(&file, text.as_bytes()).map_err(io_error)?;
    Ok(file)
}
