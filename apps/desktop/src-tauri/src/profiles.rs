//! The network profiles of the personal folder (ROUTE-4, ADR-017), listed, edited and deleted
//! through `spelaionssh-config`, and the connection test of a server or a profile (ROUTE-5)
//! through the core. A profile is SpelaionDB's file: the configuration writes only the fields
//! it has and keeps every line it does not change; these commands only translate.

use std::collections::HashMap;
use std::sync::Mutex;

use futures_util::future::{AbortHandle, Aborted, abortable};
use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_config::{
    Config, PasswordPlace, PasswordRef, ProfileBefore, ProfileFile, ProfileHop, ProfileProxy,
    ProfileProxyKind, ProfileWay, personal_folder,
};
use spelaionssh_core::{CheckError, CheckOutcome, CheckPart, ConnectionCheck, Said};
use spelaionssh_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::connections::{AuthMethodItem, ConnectionKeyItem};
use crate::error::{CmdResult, CommandError};
use crate::folders::sessions;
use crate::sessions::{FailureKindItem, Sessions};

fn load() -> CmdResult<Config> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    Ok(Config::load(&personal, &[]))
}

/// A personal network profile in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfileItem {
    /// Its path under `tunnels/` without `.toml`: what a server's network profile names.
    pub name: String,
    /// The program it runs before its route opens, as its file writes it.
    pub before: Option<String>,
    /// Its proxy's `host:port`, when it starts with one.
    pub proxy: Option<String>,
    /// Its hops' hosts, in order.
    pub hops: Vec<String>,
    /// Its file does not load: why, with its file and line.
    pub problem: Option<crate::problems::FileProblemItem>,
    /// The ids of the servers that go through it.
    pub used_by: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProxyKindItem {
    Socks5,
    /// A user id and no password.
    Socks4,
    Http,
}

/// A profile's proxy as the editor shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ProxyFields {
    pub kind: ProxyKindItem,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    /// Its password's reference, never a password.
    pub password: Option<String>,
}

/// One hop as the editor shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HopFields {
    pub host: String,
    pub port: Option<u16>,
    pub user: String,
    pub auth: Vec<AuthMethodItem>,
    pub identity_file: Option<String>,
    pub password: Option<String>,
    /// An external command as the way to this hop (`%h`, `%p`): the first hop only.
    pub command: Option<String>,
}

/// The program that runs before the route opens (`[before]`, ADR-046) as the editor shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct BeforeFields {
    pub program: String,
    /// Each its own text, never a line of shell.
    pub args: Vec<String>,
    /// Its time limit, in seconds.
    pub timeout: Option<u32>,
}

/// What the profile editor shows and saves: every field of SpelaionDB's file that a shell's
/// route uses. Its AWS SSM and Kubernetes tables, which SpelaionSSH does not speak, are kept as
/// the file has them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfileFields {
    pub connect_timeout: Option<u32>,
    pub keepalive_interval: Option<u32>,
    pub keepalive_count: Option<u32>,
    pub before: Option<BeforeFields>,
    pub proxy: Option<ProxyFields>,
    pub hops: Vec<HopFields>,
}

/// A text the person left empty is not said.
fn said(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

impl ProfileFields {
    fn of(profile: &ProfileFile) -> Self {
        let way = profile.way_as_written();
        Self {
            connect_timeout: profile.connect_timeout,
            keepalive_interval: profile.keepalive_interval,
            keepalive_count: profile.keepalive_count,
            before: profile.before.as_ref().map(|before| BeforeFields {
                program: before.program.clone(),
                args: before.args.clone(),
                timeout: before.timeout,
            }),
            proxy: way.proxy.as_ref().map(|proxy| ProxyFields {
                kind: match proxy.kind {
                    ProfileProxyKind::Socks5 => ProxyKindItem::Socks5,
                    ProfileProxyKind::Socks4 => ProxyKindItem::Socks4,
                    ProfileProxyKind::Http => ProxyKindItem::Http,
                },
                host: proxy.host.clone(),
                port: proxy.port,
                user: proxy.user.clone(),
                password: proxy.password.as_ref().map(|r| r.secret.clone()),
            }),
            hops: way
                .hops
                .iter()
                .map(|hop| HopFields {
                    host: hop.host.clone(),
                    port: hop.port,
                    user: hop.user.clone(),
                    auth: hop.auth.iter().copied().map(Into::into).collect(),
                    identity_file: hop.identity_file.clone(),
                    password: hop.password.as_ref().map(|r| r.secret.clone()),
                    command: hop.command.clone(),
                })
                .collect(),
        }
    }

    /// Writes these values into `profile`, keeping what the editor does not show.
    fn apply_to(self, profile: &mut ProfileFile) {
        profile.connect_timeout = self.connect_timeout;
        profile.keepalive_interval = self.keepalive_interval;
        profile.keepalive_count = self.keepalive_count;
        profile.before = self.before.map(|before| ProfileBefore {
            program: before.program.trim().to_owned(),
            args: before.args,
            timeout: before.timeout,
        });
        let mut way = profile.way_as_written();
        way.proxy = self.proxy.map(|proxy| ProfileProxy {
            kind: match proxy.kind {
                ProxyKindItem::Socks5 => ProfileProxyKind::Socks5,
                ProxyKindItem::Socks4 => ProfileProxyKind::Socks4,
                ProxyKindItem::Http => ProfileProxyKind::Http,
            },
            host: proxy.host.trim().to_owned(),
            port: proxy.port,
            user: said(proxy.user),
            password: said(proxy.password).map(PasswordRef::new),
        });
        way.hops = self
            .hops
            .into_iter()
            .map(|hop| ProfileHop {
                host: hop.host.trim().to_owned(),
                port: hop.port,
                user: hop.user.trim().to_owned(),
                auth: hop.auth.into_iter().map(Into::into).collect(),
                identity_file: said(hop.identity_file),
                password: said(hop.password).map(PasswordRef::new),
                command: said(hop.command),
            })
            .collect();
        profile.set_way(way);
    }
}

/// The personal folder's network profiles, sorted by name, with the servers that use each.
#[command]
pub async fn list_profiles() -> CmdResult<Vec<ProfileItem>> {
    let config = load()?;
    Ok(config
        .personal_profiles()
        .into_iter()
        .map(|summary| {
            let used_by = config
                .servers_naming_profile(&summary.name)
                .iter()
                .filter(|key| key.folder.is_none())
                .map(|key| key.id.as_str().to_owned())
                .collect();
            match summary.state {
                Ok(profile) => {
                    let way = profile.way_as_written();
                    ProfileItem {
                        name: summary.name,
                        before: profile.before.as_ref().map(|before| before.program.clone()),
                        proxy: way
                            .proxy
                            .as_ref()
                            .map(|proxy| format!("{}:{}", proxy.host, proxy.port)),
                        hops: way.hops.iter().map(|hop| hop.host.clone()).collect(),
                        problem: None,
                        used_by,
                    }
                }
                Err(problem) => ProfileItem {
                    name: summary.name,
                    before: None,
                    proxy: None,
                    hops: Vec::new(),
                    problem: Some((&problem).into()),
                    used_by,
                },
            }
        })
        .collect())
}

/// The values the profile editor edits, from the profile's file.
#[command]
pub async fn profile_fields(name: String) -> CmdResult<ProfileFields> {
    let config = load()?;
    let summary = config
        .personal_profiles()
        .into_iter()
        .find(|summary| summary.name == name)
        .ok_or(CommandError::NotFound)?;
    match summary.state {
        Ok(profile) => Ok(ProfileFields::of(&profile)),
        Err(problem) => Err(CommandError::DoesNotLoad {
            problem: crate::problems::FileProblemItem::from(&problem),
        }),
    }
}

/// A profile saved, and what the keychain did not do of its passwords.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSavedItem {
    /// The hops (from 1) that only changed their place, and whose saved password did not go along.
    pub hops_asked_again: Vec<u32>,
    /// The entries that nothing uses now and may still be there.
    pub passwords_left: Vec<String>,
}

/// Saves the editor's values as the personal profile `name`: a new file, or the existing one
/// changed only in the lines of what changed. `create` refuses a name already taken. A saved
/// password goes with its server, never to another.
#[command]
pub async fn save_profile(
    name: String,
    fields: ProfileFields,
    create: bool,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<ProfileSavedItem> {
    let config = load()?;
    let name = name.trim().trim_matches('/').to_owned();
    let exists = config
        .personal_profiles()
        .iter()
        .any(|summary| summary.name == name);
    if create && exists {
        return Err(CommandError::NotSaved {
            reason: crate::reasons::ReasonItem::ProfileExists { name },
        });
    }
    let was = config.personal_profile(&name);
    if exists && was.is_none() {
        return Err(CommandError::Unreadable {
            reason: crate::reasons::ReasonItem::ProfileDoesNotLoad { name },
        });
    }
    let mut profile = match was {
        Some(profile) => profile.clone(),
        None => ProfileFile::new(ProfileWay::default()),
    };
    fields.apply_to(&mut profile);
    let sessions = sessions(&state)?;
    let saved = sessions.reloaded_core()?.save_profile(&name, was, &profile);
    sessions.reloaded_core()?;
    let saved = saved.map_err(|error| {
        crate::reasons::profile_change(error).into_error(crate::reasons::not_saved)
    })?;
    Ok(ProfileSavedItem {
        hops_asked_again: saved
            .passwords_lost
            .into_iter()
            .filter_map(|place| match place {
                PasswordPlace::Hop(hop) => Some(crate::refusals::count(hop + 1)),
                // There is one place for a proxy: its password never moves.
                PasswordPlace::Proxy => None,
            })
            .collect(),
        passwords_left: saved.passwords_left,
    })
}

/// Deletes the personal profile `name`, unless a server goes through it, with its saved passwords.
/// The keychain's entries where one may still be.
#[command]
pub async fn delete_profile(
    name: String,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<String>> {
    let sessions = sessions(&state)?;
    let left = sessions.reloaded_core()?.delete_profile(&name);
    sessions.reloaded_core()?;
    left.map_err(|error| {
        crate::reasons::profile_change(error).into_error(crate::reasons::not_deleted)
    })
}

/// One part of a tested route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CheckPartItem {
    /// The person's tool that the server runs before connecting.
    Tool {
        name: String,
    },
    /// The program the network profile runs before its route opens.
    Program {
        profile: String,
        program: String,
    },
    Proxy {
        host: String,
        port: u16,
    },
    Hop {
        number: u32,
        host: String,
        port: u16,
    },
    Server {
        host: String,
        port: u16,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CheckOutcomeItem {
    Reached,
    /// Why, as a kind with its values for the page to word, exactly as a session that did not
    /// connect (SSH-153).
    Failed {
        failure: FailureKindItem,
    },
    NotTried,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CheckStepItem {
    pub part: CheckPartItem,
    pub outcome: CheckOutcomeItem,
    /// The last of what the tool or the profile's program wrote when it stopped the test, as it
    /// wrote it.
    #[specta(type = Option<String>)]
    pub said: Option<Said>,
}

/// The steps of a test, for the page.
fn steps_of(check: ConnectionCheck) -> Vec<CheckStepItem> {
    check
        .steps
        .into_iter()
        .map(|step| CheckStepItem {
            said: step.said,
            part: match step.part {
                CheckPart::Tool { name } => CheckPartItem::Tool { name },
                CheckPart::Program { profile, program } => {
                    CheckPartItem::Program { profile, program }
                }
                CheckPart::Proxy { host, port } => CheckPartItem::Proxy { host, port },
                CheckPart::Hop { number, host, port } => CheckPartItem::Hop {
                    number: u32::try_from(number).unwrap_or(u32::MAX),
                    host,
                    port,
                },
                CheckPart::Server { host, port } => CheckPartItem::Server { host, port },
            },
            outcome: match step.outcome {
                CheckOutcome::Reached => CheckOutcomeItem::Reached,
                CheckOutcome::Failed { kind, .. } => CheckOutcomeItem::Failed {
                    failure: kind.into(),
                },
                CheckOutcome::NotTried => CheckOutcomeItem::NotTried,
            },
        })
        .collect()
}

/// The tests running, one per window at most, so the window can cancel its own.
static RUNNING: Mutex<Option<HashMap<String, AbortHandle>>> = Mutex::new(None);

fn running<T>(change: impl FnOnce(&mut HashMap<String, AbortHandle>) -> T) -> T {
    change(
        RUNNING
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_or_insert_with(HashMap::new),
    )
}

/// Runs `test` as the window's one test, until it ends or the window cancels it. Cancelling
/// drops it, which closes whatever it had opened.
async fn as_the_windows_test(
    window: &WebviewWindow,
    test: impl Future<Output = Result<ConnectionCheck, CheckError>>,
) -> CmdResult<Option<Vec<CheckStepItem>>> {
    let (test, handle) = abortable(test);
    let label = window.label().to_owned();
    if let Some(previous) = running(|tests| tests.insert(label.clone(), handle)) {
        previous.abort();
    }
    let result = test.await;
    running(|tests| tests.remove(&label));
    match result {
        Err(Aborted) => Ok(None),
        Ok(Ok(check)) => Ok(Some(steps_of(check))),
        Ok(Err(error)) => Err(crate::reasons::check(error).into_error(crate::reasons::not_tested)),
    }
}

/// Tests a connection (ROUTE-5): what runs before connecting, then each part of its route in order,
/// its questions asked in this window. The files are read again first. `null` when the window
/// cancelled it.
#[command]
pub async fn test_connection(
    key: ConnectionKeyItem,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Option<Vec<CheckStepItem>>> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let core = sessions.reloaded_core()?;
    let key: spelaionssh_core::ConnectionKey = key.into();
    // The name its questions show, as a session's do.
    let name = load()
        .ok()
        .and_then(|config| config.resolve(&key).ok())
        .map_or_else(|| key.id.to_string(), |connection| connection.name);
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, name);
    as_the_windows_test(&window, core.check_connection(&key, interaction)).await
}

/// Tests the personal network profile `name` alone: its proxy and hops in order, the last hop
/// logged in to. `null` when the window cancelled it.
#[command]
pub async fn test_profile(
    name: String,
    window: WebviewWindow,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<Option<Vec<CheckStepItem>>> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let core = sessions.reloaded_core()?;
    let interaction = crate::prompts::interaction(&sessions.prompts, &window, name.clone());
    as_the_windows_test(&window, core.check_profile(&name, interaction)).await
}

/// Cancels this window's test, if one is running.
#[command]
pub fn cancel_test(window: WebviewWindow) {
    if let Some(handle) = running(|tests| tests.remove(window.label())) {
        handle.abort();
    }
}
