//! Signed updates of the app itself (SSH-76, PLAT-2). The source is the project's GitHub
//! releases; Tauri's updater plugin downloads a release's installer for this system and
//! verifies its signature, and the version it was signed for, against the public key of
//! `tauri.update.conf.json` before anything is installed. A tampered or wrongly signed update is
//! refused, and nothing of it is installed.
//!
//! Only a release build can update itself: it is built with `tauri.update.conf.json`, which
//! gives the updater its key and where to look (the release workflow). A build from source or
//! the smoke test's has no updater, and says so (`UpdateCheckItem::NotConfigured`).
//!
//! An update is installed only when the person asks, after being told what is under way:
//! installing cuts the sessions, transfers, forwards, runs and files open for editing, and
//! nothing reconnects or is replayed afterwards (the app starts with none, as it always does).
//! What started, or connected again, after they were told is something they were not told of:
//! they are asked again (SSH-421, SSH-424). From the last look at it to the end nothing more
//! starts: on Linux a package waits for the administrator's password meanwhile, for as long as
//! it takes (SSH-423), and all of it goes on until the new version is in place. Not while another
//! copy of the app is open, which the installer would close without asking (SSH-416).
//!
//! On Windows the installer also closes the agents' servers that the app set up, each a process of
//! its own: what agents have under way is asked about and held as the rest is (SSH-428). It is
//! told by a lock, which says that there is some and not which: one that took the place of another
//! is not asked about again.
//!
//! Releases only, unless the settings opt into pre-releases (`[updates] prereleases`): the
//! stable manifest is the one GitHub serves from the latest release, which skips pre-releases;
//! with pre-releases, the newest release of the project's list that has a manifest, pre-release
//! or not. Either way the plugin installs only a version newer than the running one.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_specta::Event;

use crate::error::{CmdResult, CommandError};
use crate::sessions::{Sessions, core};
use crate::settings;
use crate::windows::Windows;
use spelaionssh_core::agents_work::{AgentsHeld, AgentsWork};
use spelaionssh_core::running::{Alone, Running};
use spelaionssh_core::under_way::{Change, Work};
use spelaionssh_core::{Core, HeldWork};
use spelaionssh_desktop_macros::command;

/// The project's releases, newest first, pre-releases included (GitHub's REST API).
const RELEASES_API: &str =
    "https://api.github.com/repos/spelaion-dev/spelaionssh/releases?per_page=30";

/// The update manifest each release carries, written by the release workflow.
pub const MANIFEST: &str = "latest.json";

/// How long a download may go with nothing more arriving before it is given up: its dialog cannot
/// be closed meanwhile.
const STALLED: Duration = Duration::from_secs(60);

/// Whether this build can update itself, and the update found by the last check, kept for the
/// person's answer.
pub struct Updates {
    configured: bool,
    /// This copy among those that are open. `None` without a personal folder to say it in.
    running: Option<Running>,
    /// What agents have under way, where the installer closes their servers: Windows. `None`
    /// elsewhere, as they go on.
    agents: Option<AgentsWork>,
    pending: Mutex<Option<Offered>>,
    /// A window is downloading or installing it ([`UnderWay`]).
    under_way: AtomicBool,
    /// What quitting closes ([`crate::as_it_ends`]) was closed for an installer that is to start.
    closed: AtomicBool,
    /// [`STALLED`], or less in a test.
    stalled: Duration,
}

/// An update kept for the person's answer.
struct Offered {
    update: Update,
    /// Downloaded already, for an answer that had to be asked again: never installed without
    /// being verified once more.
    bytes: Option<Arc<Vec<u8>>>,
}

impl Offered {
    /// Whether `other` is the same package, so that what was downloaded of one serves the other.
    fn is(&self, other: &Self) -> bool {
        self.update.version == other.update.version
            && self.update.signature == other.update.signature
    }
}

/// One update at a time, for every window: the next can start once this is dropped.
struct UnderWay<'a>(&'a AtomicBool);

impl Drop for UnderWay<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Updates {
    /// A build made with `tauri.update.conf.json` has the updater's section in its
    /// configuration; any other build has none. It counts among the open copies all the same: an
    /// installer closes it too.
    pub fn new<R: tauri::Runtime>(context: &tauri::Context<R>, personal: Option<&Path>) -> Self {
        let agents = personal.filter(|_| cfg!(windows)).map(AgentsWork::new);
        if let Some(agents) = &agents {
            // This may be the new version.
            agents.installer_is_over();
        }
        Self {
            configured: context.config().plugins.0.contains_key("updater"),
            running: personal.and_then(|personal| Running::new(personal).ok()),
            agents,
            pending: Mutex::new(None),
            under_way: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            stalled: STALLED,
        }
    }

    pub fn configured(&self) -> bool {
        self.configured
    }

    /// Refused while a window is at it already: the other copy it would find open is this one
    /// (SSH-423).
    fn start(&self) -> CmdResult<UnderWay<'_>> {
        if self.under_way.swap(true, Ordering::SeqCst) {
            return Err(CommandError::UpdateUnderWay);
        }
        Ok(UnderWay(&self.under_way))
    }

    /// Refused while another copy is open (SSH-416). What it gives keeps this one alone until it
    /// is dropped; `None` when there is no telling.
    fn alone(&self) -> CmdResult<Option<Alone<'_>>> {
        match &self.running {
            Some(running) => running
                .alone()
                .map(Some)
                .ok_or(CommandError::UpdateNotAlone),
            None => Ok(None),
        }
    }

    /// Whether agents have something under way that the installer would cut.
    fn agents_under_way(&self) -> bool {
        self.agents.as_ref().is_some_and(AgentsWork::under_way)
    }

    fn pending(&self) -> MutexGuard<'_, Option<Offered>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keeps what a check found, with what was downloaded of it already.
    fn keep(&self, found: Option<Update>) {
        let mut pending = self.pending();
        let before = pending.take();
        *pending = found.map(|update| {
            let mut offered = Offered {
                update,
                bytes: None,
            };
            offered.bytes = before
                .filter(|before| before.is(&offered))
                .and_then(|before| before.bytes);
            offered
        });
    }

    /// Offers again one that was taken and not installed, for the person to try again; unless a
    /// check found another meanwhile.
    fn give_back(&self, offered: Offered) {
        let mut pending = self.pending();
        if pending.as_ref().is_none_or(|other| other.is(&offered)) {
            *pending = Some(offered);
        }
    }

    /// The update last offered, if it is still `version`; taken, so it is installed once.
    fn take(&self, version: &str) -> Option<Offered> {
        let mut pending = self.pending();
        if pending
            .as_ref()
            .is_some_and(|offered| offered.update.version == version)
        {
            pending.take()
        } else {
            None
        }
    }
}

/// The updater plugin, for a build that can update itself. The page is given no permission on
/// its own commands: it goes through this module's.
pub fn plugin<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R, tauri_plugin_updater::Config> {
    tauri_plugin_updater::Builder::new().build()
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UpdateCheckItem {
    /// This build cannot update itself: it was built from source, not by the release workflow.
    NotConfigured { current: String },
    /// No newer version for this system, of the kind the settings offer.
    UpToDate { current: String },
    /// A newer version, kept until the person installs it or checks again.
    Available {
        current: String,
        version: String,
        /// The release's notes, as the release says them.
        notes: Option<String>,
        /// When it was published, RFC 3339.
        date: Option<String>,
    },
}

/// Where the update being installed is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Event)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UpdateProgress {
    Downloading {
        /// Bytes received so far.
        received: u32,
        /// The update's size, when the server says it.
        total: Option<u32>,
    },
    /// It is here and verified, and is being installed. On Linux a package waits for the
    /// administrator's password.
    Installing,
}

/// One release of the project's list, as much of it as choosing one needs.
#[derive(Debug, Clone, Deserialize)]
pub struct ListedRelease {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub assets: Vec<ListedAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ListedAsset {
    pub name: String,
    pub browser_download_url: String,
}

/// The manifest of the newest release in `releases` that has one, pre-releases included, drafts
/// never; or `None` when none is newer than `current`. Only a manifest on the project's own
/// GitHub releases is taken. The plugin checks again that its version is newer, and the
/// signature binds the installer to the version it announces.
pub fn newest_manifest(releases: &[ListedRelease], current: &semver::Version) -> Option<String> {
    const PREFIX: &str = "https://github.com/spelaion-dev/spelaionssh/releases/download/";
    releases
        .iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let version = semver::Version::parse(release.tag_name.trim_start_matches('v')).ok()?;
            let manifest = release
                .assets
                .iter()
                .find(|asset| asset.name == MANIFEST)?
                .browser_download_url
                .clone();
            manifest.starts_with(PREFIX).then_some((version, manifest))
        })
        .filter(|(version, _)| version > current)
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map(|(_, manifest)| manifest)
}

/// The same TLS provider the updater installs for its own requests as it checks.
fn use_tls_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

/// The project's list of releases, for the pre-release channel.
async fn list_releases() -> Result<Vec<ListedRelease>, String> {
    use_tls_provider();
    let client = reqwest::Client::builder()
        .user_agent(concat!("SpelaionSSH/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub answered {} for the list of releases",
            response.status()
        ));
    }
    response
        .json::<Vec<ListedRelease>>()
        .await
        .map_err(|e| e.to_string())
}

/// Looks for a newer version, as the settings say: releases only, or pre-releases too.
pub async fn check(app: &AppHandle, updates: &Updates) -> CmdResult<UpdateCheckItem> {
    let current = app.package_info().version.to_string();
    if !updates.configured() {
        return Ok(UpdateCheckItem::NotConfigured { current });
    }
    let failed = |detail: String| CommandError::UpdateCheckFailed { detail };
    let quitting = app.clone();
    let mut builder = app
        .updater_builder()
        .on_before_exit(move || quit_for_the_installer(&quitting));
    if settings::current().updates.prereleases {
        let releases = list_releases().await.map_err(failed)?;
        match newest_manifest(&releases, &app.package_info().version) {
            Some(manifest) => {
                let url = manifest
                    .parse::<tauri::Url>()
                    .map_err(|e| failed(e.to_string()))?;
                builder = builder
                    .endpoints(vec![url])
                    .map_err(|e| failed(e.to_string()))?;
            }
            None => {
                updates.keep(None);
                return Ok(UpdateCheckItem::UpToDate { current });
            }
        }
    }
    let found = builder
        .build()
        .map_err(|e| failed(e.to_string()))?
        .check()
        .await
        .map_err(|e| failed(e.to_string()))?;
    let item = match &found {
        Some(update) => UpdateCheckItem::Available {
            current,
            version: update.version.clone(),
            notes: update.body.clone(),
            date: update.date.and_then(|date| {
                date.format(&time::format_description::well_known::Rfc3339)
                    .ok()
            }),
        },
        None => UpdateCheckItem::UpToDate { current },
    };
    updates.keep(found);
    Ok(item)
}

/// Why an update that arrived was not installed: refused when it is not what SpelaionSSH's key
/// signed for that version; failed otherwise.
fn not_installed(version: &str, error: tauri_plugin_updater::Error) -> CommandError {
    use tauri_plugin_updater::Error as E;
    if matches!(
        error,
        E::Minisign(_)
            | E::Base64(_)
            | E::SignatureUtf8(_)
            | E::SignedVersionMismatch { .. }
            | E::MissingSignedVersion
    ) {
        CommandError::UpdateRefused {
            version: version.to_owned(),
            detail: error.to_string(),
        }
    } else {
        CommandError::UpdateFailed {
            detail: error.to_string(),
            closed: false,
        }
    }
}

/// Something under way as the person was told of it: a session connected again, or a transfer or a
/// run started again, is another. The numbers are exact on the page up to 2^53, far past any run of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum WorkItem {
    Session(#[specta(type = u32)] u64),
    Transfer(#[specta(type = u32)] u64),
    Forward(#[specta(type = u32)] u64),
    Run(#[specta(type = u32)] u64),
    Edit(#[specta(type = u32)] u64),
    /// A public key being installed on a server.
    PublicKey(#[specta(type = u32)] u64),
    StartupFile(#[specta(type = u32)] u64),
    /// A container being started, stopped or restarted.
    Container(#[specta(type = u32)] u64),
    /// A folder being deleted.
    Deletion(#[specta(type = u32)] u64),
    /// The X server the app started.
    XServer(#[specta(type = u32)] u64),
    /// What agents have under way: a call that runs or a shell of theirs that is open, with no
    /// telling which nor how many.
    Agents,
}

impl From<Work> for WorkItem {
    fn from(work: Work) -> Self {
        match work {
            Work::Session(life) => Self::Session(life.0),
            Work::Transfer(_, start) => Self::Transfer(start.0),
            Work::Forward(id, _) => Self::Forward(id.0),
            Work::Run(_, start) => Self::Run(start.0),
            Work::Edit(id) => Self::Edit(id.0),
            Work::Change(Change::PublicKey, start) => Self::PublicKey(start.0),
            Work::Change(Change::StartupFile, start) => Self::StartupFile(start.0),
            Work::Change(Change::Container, start) => Self::Container(start.0),
            Work::Change(Change::Deletion, start) => Self::Deletion(start.0),
            Work::XServer(start, _) => Self::XServer(start.0),
        }
    }
}

/// `work`, as the page is told of it, and that of the agents if there is some.
fn items(work: &[Work], agents: bool) -> Vec<WorkItem> {
    work.iter()
        .copied()
        .map(WorkItem::from)
        .chain(agents.then_some(WorkItem::Agents))
        .collect()
}

/// Refused when something of `under_way` is not among what the person was told would be cut:
/// which one, not how many, as one may have ended and another started. Told of a session that was
/// still connecting, they were told of the forwards and the X server it brings (SSH-429). Of the
/// agents' work, only that there is some.
fn agreed(told: &[WorkItem], under_way: &[Work], agents: bool) -> CmdResult<()> {
    let known = |work: &Work| {
        told.contains(&WorkItem::from(*work))
            || work
                .came_with()
                .is_some_and(|life| told.contains(&WorkItem::Session(life.0)))
    };
    if under_way.iter().all(known) && (!agents || told.contains(&WorkItem::Agents)) {
        return Ok(());
    }
    Err(CommandError::MoreUnderWay {
        work: items(under_way, agents),
    })
}

/// The windows in sight, which the updater hides on Windows before it starts the installer.
fn in_sight<R: Runtime>(app: &AppHandle<R>) -> Vec<WebviewWindow<R>> {
    app.webview_windows()
        .into_values()
        .filter(|window| window.is_visible().unwrap_or(true))
        .collect()
}

/// An update that is here, verified, with nothing left to ask before it is installed.
struct Ready<'a> {
    update: Update,
    bytes: Arc<Vec<u8>>,
    /// All are kept to the end, whether it is installed or not: no other copy of the app counts,
    /// nothing that would be cut starts, an agent's call included, and no other window installs an
    /// update. That one is the last let go: a window that asked before the others were would be
    /// told of another copy.
    held: Held<'a>,
    _under_way: UnderWay<'a>,
}

/// What the last look holds ([`hold`]).
struct Held<'a> {
    alone: Option<Alone<'a>>,
    _work: Option<HeldWork>,
    _agents: Option<AgentsHeld>,
}

/// Says to every window where the update is.
fn announce<R: Runtime>(app: &AppHandle<R>, progress: &UpdateProgress) {
    let _ = progress.emit(app);
}

fn downloading(received: u64, total: Option<u64>) -> UpdateProgress {
    let small = |bytes| u32::try_from(bytes).unwrap_or(u32::MAX);
    UpdateProgress::Downloading {
        received: small(received),
        total: total.map(small),
    }
}

/// Downloads `update` and verifies it; given up once nothing more arrives for `stalled`.
async fn download<R: Runtime>(
    app: &AppHandle<R>,
    update: &Update,
    stalled: Duration,
) -> CmdResult<Vec<u8>> {
    let arrived = tokio::sync::Notify::new();
    let mut received = 0;
    let download = update.download(
        |chunk, total| {
            arrived.notify_one();
            received += chunk as u64;
            announce(app, &downloading(received, total));
        },
        || {},
    );
    tokio::pin!(download);
    loop {
        tokio::select! {
            result = &mut download => {
                return result.map_err(|error| not_installed(&update.version, error));
            }
            () = arrived.notified() => {}
            () = tokio::time::sleep(stalled) => {
                return Err(CommandError::UpdateStalled {
                    seconds: u32::try_from(stalled.as_secs()).unwrap_or(u32::MAX),
                });
            }
        }
    }
}

/// Downloads `version`, the update the last check offered, and verifies it. `told` is all that the
/// person was told would be cut: with something else under way now, or once the update is here,
/// the page asks again. With another copy of the app open it is refused. Either way nothing
/// closes, and the update can still be installed later, with no second download. One that did not
/// arrive can be asked for again; one that was refused only after another check.
async fn fetch<'a, R: Runtime>(
    app: &AppHandle<R>,
    updates: &'a Updates,
    core: Option<&Core>,
    version: &str,
    told: &[WorkItem],
) -> CmdResult<Ready<'a>> {
    let under_way = updates.start()?;
    // Asked again once it is here: these two are only to say it before the download.
    agreed(
        told,
        &core.map(Core::under_way).unwrap_or_default(),
        updates.agents_under_way(),
    )?;
    drop(updates.alone()?);
    let Offered { update, bytes } = updates.take(version).ok_or(CommandError::UpdateGone)?;
    let bytes = match bytes {
        Some(bytes) => {
            update
                .verify(&bytes)
                .map_err(|error| not_installed(version, error))?;
            announce(
                app,
                &downloading(bytes.len() as u64, Some(bytes.len() as u64)),
            );
            bytes
        }
        None => match download(app, &update, updates.stalled).await {
            Ok(bytes) => Arc::new(bytes),
            Err(error) => {
                if !matches!(error, CommandError::UpdateRefused { .. }) {
                    updates.give_back(Offered {
                        update,
                        bytes: None,
                    });
                }
                return Err(error);
            }
        },
    };
    match hold(updates, core, told).await {
        Ok(held) => Ok(Ready {
            update,
            bytes,
            held,
            _under_way: under_way,
        }),
        Err(error) => {
            // The person closes the other copy, or answers again, and it is here.
            updates.give_back(Offered {
                update,
                bytes: Some(bytes),
            });
            Err(error)
        }
    }
}

/// The last look before anything closes: no other copy of the app is open, nor is anything under
/// way that the person was not told of, and none of either from here on. What agents have under way
/// is looked at, never waited for: a shell of theirs may stay open for hours.
async fn hold<'a>(
    updates: &'a Updates,
    core: Option<&Core>,
    told: &[WorkItem],
) -> CmdResult<Held<'a>> {
    let alone = updates.alone()?;
    let agents = match &updates.agents {
        // A call that was starting did not end doing so: the person is told of it, and by the time
        // they answer it has.
        Some(agents) => Some(agents.hold().await.ok_or_else(|| {
            let work = core.map(Core::under_way).unwrap_or_default();
            CommandError::MoreUnderWay {
                work: items(&work, true),
            }
        })?),
        None => None,
    };
    let work = core.map(Core::hold_new_work);
    agreed(
        told,
        work.as_ref().map(HeldWork::under_way).unwrap_or_default(),
        agents.as_ref().is_some_and(AgentsHeld::under_way),
    )?;
    Ok(Held {
        alone,
        _work: work,
        _agents: agents,
    })
}

/// On Windows the updater calls this once the installer is ready to start, and then ends the app
/// without its exit: what quitting does is done here. What holds the agents' calls ends with the app,
/// before the installer closes their servers: a mark holds them until then.
fn quit_for_the_installer<R: Runtime>(app: &AppHandle<R>) {
    let updates = app.state::<Updates>();
    updates.closed.store(true, Ordering::SeqCst);
    if let Some(agents) = &updates.agents {
        agents.installer_starts();
    }
    crate::as_it_ends(app);
    app.cleanup_before_exit();
}

/// Downloads and verifies `version` ([`fetch`]) and installs it, which ends all that is under
/// way. If it is not installed all of that goes on, and the update can be installed again with no
/// second download. On Windows alone, an installer that does not start finds closed already
/// what quitting closes ([`quit_for_the_installer`]).
pub async fn install<R: Runtime>(
    app: &AppHandle<R>,
    updates: &Updates,
    windows: &Windows,
    core: Option<&Core>,
    version: &str,
    told: &[WorkItem],
) -> CmdResult<()> {
    // Kept whole: what it holds is let go in its order, whatever happens below.
    let ready = fetch(app, updates, core, version, told).await?;
    announce(app, &UpdateProgress::Installing);
    // From here on, a window that closed could end the app with half a program written.
    let _held = windows.hold();
    let in_sight = in_sight(app);
    // A deb or an rpm waits here for the administrator's password, with every window in use: on a
    // thread of its own, for the sessions to go on meanwhile.
    let (update, bytes) = (ready.update.clone(), Arc::clone(&ready.bytes));
    let installed =
        tauri::async_runtime::spawn_blocking(move || update.install(bytes.as_slice())).await;
    let error = match installed {
        Ok(Ok(())) => {
            // Windows has ended the app already: its installer starts the new version. Elsewhere
            // the new version is in place, and starts now, finding the lock shared again. The
            // windows are still held: closing the last would end the app without starting it. So
            // is what would be cut: a session that connected now would end with it. Asked for and
            // waited for, as `restart` does, but without its sleep: this thread may be the only
            // one that serves what the exit waits for, on a computer with one processor, and the
            // app would hang there (SSH-429).
            drop(ready.held.alone);
            app.request_restart();
            std::future::pending().await
        }
        Ok(Err(error)) => not_installed(version, error),
        Err(stopped) => CommandError::UpdateFailed {
            detail: stopped.to_string(),
            closed: false,
        },
    };
    if let Some(agents) = &updates.agents {
        agents.installer_is_over();
    }
    for window in in_sight {
        let _ = window.show();
    }
    Err(match error {
        CommandError::UpdateFailed { detail, .. } => {
            updates.give_back(Offered {
                update: ready.update.clone(),
                bytes: Some(Arc::clone(&ready.bytes)),
            });
            CommandError::UpdateFailed {
                detail,
                closed: updates.closed.swap(false, Ordering::SeqCst),
            }
        }
        refused => refused,
    })
}

/// Looks for a newer version of the app.
#[command]
pub async fn check_for_update(
    app: AppHandle,
    updates: State<'_, Updates>,
) -> CmdResult<UpdateCheckItem> {
    check(&app, &updates).await
}

/// What installing an update would cut.
#[command]
pub async fn work_under_way(
    updates: State<'_, Updates>,
    sessions: State<'_, Option<Sessions>>,
) -> CmdResult<Vec<WorkItem>> {
    let work = core(&sessions).map_or_else(|_| Vec::new(), |core| core.under_way());
    Ok(items(&work, updates.agents_under_way()))
}

/// Installs the update the last check offered, cutting what the person was `told` of; the app
/// then starts again as the new version.
#[command]
pub async fn install_update(
    version: String,
    told: Vec<WorkItem>,
    app: AppHandle,
    updates: State<'_, Updates>,
    windows: State<'_, Windows>,
    sessions: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    let core = core(&sessions).ok();
    install(&app, &updates, &windows, core.as_ref(), &version, &told).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, manifest: bool) -> ListedRelease {
        ListedRelease {
            tag_name: tag.into(),
            draft: false,
            assets: manifest
                .then(|| ListedAsset {
                    name: MANIFEST.into(),
                    browser_download_url: format!(
                        "https://github.com/spelaion-dev/spelaionssh/releases/download/{tag}/latest.json"
                    ),
                })
                .into_iter()
                .collect(),
        }
    }

    fn version(text: &str) -> semver::Version {
        semver::Version::parse(text).unwrap()
    }

    #[test]
    fn the_newest_release_with_a_manifest_is_chosen_pre_release_or_not() {
        let releases = [
            release("v0.2.0", true),
            release("v0.3.0-rc.1", true),
            release("v0.2.1", true),
        ];
        assert_eq!(
            newest_manifest(&releases, &version("0.1.0")).as_deref(),
            Some(
                "https://github.com/spelaion-dev/spelaionssh/releases/download/v0.3.0-rc.1/latest.json"
            )
        );
    }

    #[test]
    fn a_release_is_newer_than_its_own_pre_releases() {
        let releases = [release("v0.3.0-rc.2", true), release("v0.3.0", true)];
        assert!(
            newest_manifest(&releases, &version("0.2.0"))
                .unwrap()
                .contains("/v0.3.0/")
        );
    }

    #[test]
    fn nothing_is_offered_when_nothing_is_newer() {
        let releases = [release("v0.2.0", true), release("v0.1.0", true)];
        assert_eq!(newest_manifest(&releases, &version("0.2.0")), None);
    }

    #[test]
    fn drafts_releases_without_a_manifest_and_bad_tags_are_skipped() {
        let mut draft = release("v0.9.0", true);
        draft.draft = true;
        let releases = [
            draft,
            release("v0.8.0", false),
            release("nightly", true),
            release("v0.2.0", true),
        ];
        assert!(
            newest_manifest(&releases, &version("0.1.0"))
                .unwrap()
                .contains("/v0.2.0/")
        );
    }

    #[test]
    fn a_manifest_anywhere_but_the_projects_releases_is_not_taken() {
        let mut elsewhere = release("v0.9.0", true);
        elsewhere.assets[0].browser_download_url = "https://example.com/latest.json".into();
        assert_eq!(newest_manifest(&[elsewhere], &version("0.1.0")), None);
    }

    #[test]
    fn a_bad_signature_is_a_refusal_and_a_lost_connection_is_a_failure() {
        let refused = not_installed(
            "0.2.0",
            tauri_plugin_updater::Error::SignedVersionMismatch {
                signed: "0.1.0".into(),
                announced: "0.2.0".into(),
            },
        );
        assert!(
            matches!(refused, CommandError::UpdateRefused { ref version, .. } if version == "0.2.0")
        );
        assert!(matches!(
            not_installed("0.2.0", tauri_plugin_updater::Error::MissingSignedVersion),
            CommandError::UpdateRefused { .. }
        ));
        assert!(matches!(
            not_installed(
                "0.2.0",
                tauri_plugin_updater::Error::Network("reset".into())
            ),
            CommandError::UpdateFailed { .. }
        ));
    }

    #[test]
    fn nothing_is_installed_while_another_copy_is_open() {
        let personal = spelaionssh_testing::folder();
        let context = || tauri::test::mock_context(tauri::test::noop_assets());
        let (here, there) = (context(), context());
        let one = Updates::new::<tauri::test::MockRuntime>(&here, Some(personal.path()));
        assert!(one.alone().unwrap().is_some());
        // A build that cannot update itself counts: the installer closes it as any other.
        let other = Updates::new::<tauri::test::MockRuntime>(&there, Some(personal.path()));
        assert!(!other.configured());
        assert!(matches!(one.alone(), Err(CommandError::UpdateNotAlone)));
        drop(other);
        assert!(one.alone().unwrap().is_some());
    }

    #[test]
    fn a_copy_that_cannot_tell_is_updated() {
        let context = tauri::test::mock_context(tauri::test::noop_assets());
        let updates = Updates::new::<tauri::test::MockRuntime>(&context, None);
        assert!(updates.alone().unwrap().is_none());
    }

    // ── The update's signature (SSH-76, SSH-259) ─────────────────────────────────────────────
    // The check every update goes through before anything is installed: the updater plugin's
    // `Update::verify`, which its `download` and `install` call, with the app's own updater
    // configuration (`tauri.update.conf.json`, as a release build has it) and no app built. In
    // place of the owner's key, the throwaway key whose public half is
    // `scripts/fixtures/update-probe.key.pub`: it signed `update-probe.txt` for version 0.2.0
    // with the Tauri CLI, as a release's update artifacts are signed. A second throwaway key, not
    // the app's, signed the same file for the same version (`update-probe.other-key.sig`). The
    // private halves were thrown away.

    const PROBE: &[u8] = include_bytes!("../../scripts/fixtures/update-probe.txt");
    const PROBE_SIGNATURE: &str = include_str!("../../scripts/fixtures/update-probe.txt.sig");
    const OTHER_KEY_SIGNATURE: &str =
        include_str!("../../scripts/fixtures/update-probe.other-key.sig");
    const PROBE_KEY: &str = include_str!("../../scripts/fixtures/update-probe.key.pub");
    const UPDATE_CONFIG: &str = include_str!("../tauri.update.conf.json");

    const PROBE_URL: &str =
        "https://github.com/spelaion-dev/spelaionssh/releases/download/v0.2.0/update-probe.txt";

    /// The update a manifest offers that announces `version` with `signature`, as the app's
    /// updater reads it: the plugin set up from `tauri.update.conf.json` in an app of 0.1.0,
    /// trusting the probe's key.
    fn offered(version: &str, signature: &str) -> Update {
        offered_at(PROBE_URL, version, signature).1
    }

    /// The same, downloaded from `url`, and the app it is for.
    fn offered_at(
        url: &str,
        version: &str,
        signature: &str,
    ) -> (tauri::App<tauri::test::MockRuntime>, Update) {
        let mut config: serde_json::Value = serde_json::from_str(UPDATE_CONFIG).unwrap();
        let mut updater = config["plugins"]["updater"].take();
        assert!(
            updater["requireSignedVersion"] == true,
            "a release build requires the version to be signed"
        );
        updater["pubkey"] = PROBE_KEY.trim().into();
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context
            .config_mut()
            .plugins
            .0
            .insert("updater".into(), updater);
        let app = tauri::test::mock_builder()
            .plugin(plugin())
            .build(context)
            .unwrap();
        let update = app
            .updater_builder()
            .target("probe")
            .build()
            .unwrap()
            .restore_update(serde_json::json!({
                "version": version,
                "platforms": {
                    "probe": {
                        "url": url,
                        "signature": signature.trim(),
                    }
                }
            }))
            .unwrap()
            .expect("0.2.0 is newer than the app's 0.1.0");
        (app, update)
    }

    /// What the app does with `bytes` for that update: installs it (`Ok`), or the error the
    /// person is shown.
    fn verified(update: &Update, bytes: &[u8]) -> Result<(), CommandError> {
        update
            .verify(bytes)
            .map_err(|error| not_installed(&update.version, error))
    }

    fn refused(result: Result<(), CommandError>) -> bool {
        matches!(result, Err(CommandError::UpdateRefused { ref version, .. }) if version == "0.2.0")
    }

    #[test]
    fn an_update_signed_by_the_apps_key_for_its_version_is_accepted() {
        let update = offered("0.2.0", PROBE_SIGNATURE);
        assert!(verified(&update, PROBE).is_ok());
    }

    #[test]
    fn an_update_with_one_byte_changed_is_refused() {
        let update = offered("0.2.0", PROBE_SIGNATURE);
        for at in [0, PROBE.len() / 2, PROBE.len() - 1] {
            let mut tampered = PROBE.to_vec();
            tampered[at] ^= 0x01;
            assert!(refused(verified(&update, &tampered)), "byte {at} changed");
        }
        // Nothing added or taken away either.
        let mut longer = PROBE.to_vec();
        longer.push(b'\n');
        assert!(refused(verified(&update, &longer)));
        assert!(refused(verified(&update, &PROBE[..PROBE.len() - 1])));
    }

    #[test]
    fn an_update_signed_by_another_key_is_refused() {
        let update = offered("0.2.0", OTHER_KEY_SIGNATURE);
        assert!(refused(verified(&update, PROBE)));
    }

    #[test]
    fn an_update_announced_as_another_version_than_it_was_signed_for_is_refused() {
        // A manifest that pairs a newer version with a package signed for an older one.
        let update = offered("0.3.0", PROBE_SIGNATURE);
        assert!(matches!(
            verified(&update, PROBE),
            Err(CommandError::UpdateRefused { ref version, .. }) if version == "0.3.0"
        ));
    }

    #[test]
    fn an_update_whose_signature_is_not_one_is_refused() {
        let update = offered("0.2.0", "bm90IGEgc2lnbmF0dXJl");
        assert!(refused(verified(&update, PROBE)));
    }

    // ── The sessions opened while it downloads (SSH-421, SSH-423) ────────────────────────────
    // All that comes before anything closes (`fetch`), with a real core and its sessions, and
    // the probe served from this computer. Nothing is installed.

    /// A core with nothing saved, over `folder`.
    fn a_core(folder: &Path) -> Core {
        Core::new(
            crate::sessions::load_config(folder),
            spelaionssh_core::KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: folder.join("known_hosts"),
            },
        )
    }

    /// Opens a session of `core` with a device that never says anything: live from the start.
    fn open_session(core: &Core, device: &std::net::TcpListener) -> spelaionssh_core::SessionId {
        let address = device.local_addr().unwrap();
        // The session's task needs the runtime.
        tauri::async_runtime::block_on(async {
            core.open_quick(
                &spelaionssh_config::QuickTarget::parse(&format!("telnet://{address}")).unwrap(),
                spelaionssh_core::TerminalSize { cols: 80, rows: 24 },
                std::sync::Arc::new(spelaionssh_core::NonInteractive),
            )
        })
    }

    /// Waits until `core` has as many things under way as `count`.
    fn until_live(core: &Core, count: usize) {
        for _ in 0..4000 {
            if core.under_way().len() == count {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("{:?} is under way, not {count}", core.under_way());
    }

    /// The page's side: an update offered to the person, kept in `updates`.
    struct Offer {
        app: tauri::App<tauri::test::MockRuntime>,
        updates: Updates,
        releases: std::net::TcpListener,
    }

    impl Offer {
        fn new(personal: Option<&Path>) -> Self {
            let releases = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            releases.set_nonblocking(true).unwrap();
            let url = format!("http://{}/probe", releases.local_addr().unwrap());
            let (app, update) = offered_at(&url, "0.2.0", PROBE_SIGNATURE);
            let context = tauri::test::mock_context(tauri::test::noop_assets());
            let updates = Updates::new::<tauri::test::MockRuntime>(&context, personal);
            updates.keep(Some(update));
            // The progress is announced, as in the app.
            tauri_specta::Builder::<tauri::test::MockRuntime>::new()
                .events(tauri_specta::collect_events![UpdateProgress])
                .mount_events(&app);
            // There was no check to install it.
            use_tls_provider();
            Self {
                app,
                updates,
                releases,
            }
        }

        /// What was downloaded of the update already.
        fn has(&self, bytes: Vec<u8>) {
            let mut pending = self.updates.pending();
            pending.as_mut().expect("it is offered").bytes = Some(Arc::new(bytes));
        }

        fn fetched(&self, core: &Core, told: &[WorkItem]) -> CmdResult<Ready<'_>> {
            tauri::async_runtime::block_on(fetch(
                self.app.handle(),
                &self.updates,
                Some(core),
                "0.2.0",
                told,
            ))
        }

        /// The person agrees to close `told`. A download would fail: whoever asks for it is hung
        /// up on.
        fn accept(&self, core: &Core, told: &[WorkItem]) -> CmdResult<Ready<'_>> {
            let (releases, over) = (&self.releases, AtomicBool::new(false));
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !over.load(Ordering::SeqCst) {
                        drop(releases.accept());
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                });
                let result = self.fetched(core, told);
                over.store(true, Ordering::SeqCst);
                result
            })
        }

        /// The same, with the update served once; `meanwhile` happens when its download has
        /// started.
        fn download(
            &self,
            core: &Core,
            told: &[WorkItem],
            meanwhile: impl FnOnce() + Send,
        ) -> CmdResult<Ready<'_>> {
            let releases = &self.releases;
            std::thread::scope(|scope| {
                scope.spawn(|| Self::serve(releases, meanwhile, Duration::ZERO));
                self.fetched(core, told)
            })
        }

        /// Serves the update once, in five parts with `between` before each.
        fn serve(releases: &std::net::TcpListener, meanwhile: impl FnOnce(), between: Duration) {
            use std::io::{Read, Write};
            // Not for ever: the download may fail before it asks for anything.
            let mut asked = (0..1000)
                .find_map(|_| match releases.accept() {
                    Ok((asked, _)) => Some(asked),
                    Err(_) => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        None
                    }
                })
                .expect("the update is asked for");
            asked.set_nonblocking(false).unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                asked.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            meanwhile();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                PROBE.len()
            );
            asked.write_all(head.as_bytes()).unwrap();
            for part in PROBE.chunks(PROBE.len().div_ceil(5)) {
                std::thread::sleep(between);
                asked.write_all(part).unwrap();
            }
        }
    }

    /// What is to be installed, or why nothing is.
    fn downloaded<'a>(result: &'a CmdResult<Ready<'_>>) -> Result<&'a [u8], &'a CommandError> {
        result.as_ref().map(|ready| ready.bytes.as_slice())
    }

    /// Why it did not go on.
    fn refusal(result: CmdResult<Ready<'_>>) -> CommandError {
        result.err().expect("it does not go on")
    }

    /// What the page is told now.
    fn told(core: &Core) -> Vec<WorkItem> {
        items(&core.under_way(), false)
    }

    /// A core, a device for its sessions, and the folder of both.
    fn a_computer() -> (spelaionssh_testing::Folder, Core, std::net::TcpListener) {
        let folder = spelaionssh_testing::folder();
        let core = tauri::async_runtime::block_on(async { a_core(folder.path()) });
        let device = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        (folder, core, device)
    }

    #[test]
    fn a_session_opened_during_the_download_is_asked_about_and_stays() {
        let (_folder, core, device) = a_computer();
        let offer = Offer::new(None);
        let error = refusal(offer.download(&core, &[], || {
            open_session(&core, &device);
        }));
        let live = told(&core);
        assert_eq!(live.len(), 1, "it stays");
        assert_eq!(error, CommandError::MoreUnderWay { work: live.clone() });

        // Told of that one, it goes on, with what it downloaded: nothing serves it again.
        assert_eq!(downloaded(&offer.accept(&core, &live)), Ok(PROBE));
    }

    #[test]
    fn a_session_that_took_the_place_of_another_is_asked_about() {
        let (_folder, core, device) = a_computer();
        let first = open_session(&core, &device);
        let agreed = told(&core);
        let replace = |first| {
            core.close(first);
            until_live(&core, 0);
            open_session(&core, &device)
        };
        // Between the question and the answer: nothing is downloaded.
        let offer = Offer::new(None);
        let second = replace(first);
        let live = told(&core);
        assert_eq!(
            refusal(offer.accept(&core, &agreed)),
            CommandError::MoreUnderWay { work: live.clone() }
        );
        // And during the download.
        let error = refusal(offer.download(&core, &live, || {
            replace(second);
        }));
        assert_eq!(error, CommandError::MoreUnderWay { work: told(&core) });
    }

    #[test]
    fn a_session_connected_again_during_the_download_is_asked_about() {
        let (_folder, core, device) = a_computer();
        let session = open_session(&core, &device);
        // The device takes the call and hangs up.
        drop(device.accept().unwrap());
        until_live(&core, 0);
        core.reconnect(
            session,
            std::sync::Arc::new(spelaionssh_core::NonInteractive),
        )
        .unwrap();
        until_live(&core, 1);
        let agreed = told(&core);
        let offer = Offer::new(None);
        let error = refusal(offer.download(&core, &agreed, || {
            drop(device.accept().unwrap());
            until_live(&core, 0);
            core.reconnect(
                session,
                std::sync::Arc::new(spelaionssh_core::NonInteractive),
            )
            .unwrap();
            until_live(&core, 1);
        }));
        assert_eq!(error, CommandError::MoreUnderWay { work: told(&core) });
    }

    #[test]
    fn a_session_that_ends_during_the_download_asks_nothing() {
        let (_folder, core, device) = a_computer();
        let session = open_session(&core, &device);
        let offer = Offer::new(None);
        let agreed = told(&core);
        let result = offer.download(&core, &agreed, || {
            core.close(session);
            until_live(&core, 0);
        });
        assert!(result.is_ok());
    }

    #[test]
    fn no_session_connects_from_the_last_look_until_the_installation_is_over() {
        let (_folder, core, device) = a_computer();
        device.set_nonblocking(true).unwrap();
        let offer = Offer::new(None);
        let ready = offer.download(&core, &[], || {});
        assert_eq!(downloaded(&ready), Ok(PROBE));
        // A second window opens one while the administrator's password is asked for.
        let session = open_session(&core, &device);
        until_live(&core, 0);
        assert!(device.accept().is_err(), "it reached the device");
        // The password was not given: the app goes on, and so does the session.
        drop(ready);
        core.reconnect(
            session,
            std::sync::Arc::new(spelaionssh_core::NonInteractive),
        )
        .unwrap();
        until_live(&core, 1);
    }

    #[test]
    fn what_was_kept_is_verified_again_before_anything_closes() {
        let (_folder, core, _device) = a_computer();
        let offer = Offer::new(None);
        let mut tampered = PROBE.to_vec();
        tampered[0] ^= 0x01;
        offer.has(tampered);
        assert!(matches!(
            refusal(offer.accept(&core, &[])),
            CommandError::UpdateRefused { .. }
        ));
        // It is not offered again: only another check can.
        assert_eq!(refusal(offer.accept(&core, &[])), CommandError::UpdateGone);
    }

    #[test]
    fn a_second_window_is_told_that_the_update_is_under_way() {
        let (folder, core, _device) = a_computer();
        let offer = Offer::new(Some(folder.path()));
        // During the download, and once it is being installed.
        let updates = &offer.updates;
        let ready = offer.download(&core, &[], || {
            assert_eq!(updates.start().err(), Some(CommandError::UpdateUnderWay));
        });
        assert!(ready.is_ok());
        assert_eq!(
            refusal(offer.accept(&core, &[])),
            CommandError::UpdateUnderWay
        );
        // It was not installed: another window can.
        drop(ready);
        assert!(offer.updates.start().is_ok());
    }

    // ── What else is cut, and what is kept when it is not installed (SSH-424) ────────────────

    #[test]
    fn a_forward_started_during_the_download_is_asked_about_and_stays() {
        let folder = spelaionssh_testing::folder();
        let device = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        std::fs::create_dir_all(folder.path().join("servers")).unwrap();
        std::fs::write(
            folder.path().join("servers/web.toml"),
            format!(
                "schema_version = 1\nhost = \"127.0.0.1\"\nport = {}\nuser = \"u\"\n",
                device.local_addr().unwrap().port()
            ),
        )
        .unwrap();
        let core = tauri::async_runtime::block_on(async { a_core(folder.path()) });
        let offer = Offer::new(None);
        let error = refusal(offer.download(&core, &[], || {
            let opening = core.clone();
            tauri::async_runtime::spawn(async move {
                let web = spelaionssh_config::ConnectionKey::personal(
                    spelaionssh_config::ConnectionId::new("web"),
                );
                opening
                    .open_forward(
                        &web,
                        spelaionssh_core::forwards::Forward::Dynamic { port: 0 },
                        Arc::new(spelaionssh_core::NonInteractive),
                    )
                    .await
            });
            until_live(&core, 1);
        }));
        let work = told(&core);
        assert!(matches!(work[..], [WorkItem::Forward(_)]), "{work:?}");
        assert_eq!(error, CommandError::MoreUnderWay { work: work.clone() });
        assert_eq!(downloaded(&offer.accept(&core, &work)), Ok(PROBE));
    }

    #[test]
    fn one_of_each_kind_is_told_apart_from_another_with_its_number() {
        use spelaionssh_core::LifeId;
        use spelaionssh_core::edits::EditId;
        use spelaionssh_core::forwards::ForwardId;
        use spelaionssh_core::runner::RunId;
        use spelaionssh_core::transfers::TransferId;
        use spelaionssh_core::under_way::StartId;
        let work = [
            Work::Session(LifeId(1)),
            Work::Transfer(TransferId(1), StartId(1)),
            Work::Forward(ForwardId(1), None),
            Work::Run(RunId(1), StartId(1)),
            Work::Edit(EditId(1)),
            Work::Change(Change::PublicKey, StartId(1)),
            Work::Change(Change::StartupFile, StartId(1)),
            Work::Change(Change::Container, StartId(1)),
            Work::Change(Change::Deletion, StartId(1)),
            Work::XServer(StartId(1), None),
        ];
        assert_eq!(agreed(&items(&work, false), &work, false), Ok(()));
        for missing in 0..work.len() {
            let mut told = items(&work, false);
            told.remove(missing);
            assert_eq!(
                agreed(&told, &work, false),
                Err(CommandError::MoreUnderWay {
                    work: items(&work, false)
                }),
                "without {:?}",
                work[missing]
            );
        }
    }

    /// Told of it while it was connecting: its forwards and its X server come afterwards.
    #[test]
    fn what_a_session_brings_is_asked_about_only_if_the_session_was_not_told_of() {
        use spelaionssh_core::LifeId;
        use spelaionssh_core::forwards::ForwardId;
        use spelaionssh_core::under_way::StartId;
        let life = LifeId(4);
        let session = Work::Session(life);
        let forward = Work::Forward(ForwardId(4), Some(life));
        let x_server = Work::XServer(StartId(4), Some(life));
        let of_nobody = Work::Forward(ForwardId(5), None);
        let told = [WorkItem::Session(4)];
        assert_eq!(agreed(&told, &[session, forward, x_server], false), Ok(()));
        // The session has ended since, and its tab is open.
        assert_eq!(agreed(&told, &[forward], false), Ok(()));
        for (told, under_way) in [
            (&told[..], vec![session, of_nobody]),
            (&[WorkItem::Session(5)][..], vec![forward]),
            // Nor by a number that is another kind's.
            (&[WorkItem::Forward(5)][..], vec![x_server]),
        ] {
            let work = items(&under_way, false);
            assert_eq!(
                agreed(told, &under_way, false),
                Err(CommandError::MoreUnderWay { work })
            );
        }
    }

    #[test]
    fn a_slow_download_that_goes_on_is_not_given_up() {
        let (_folder, core, _device) = a_computer();
        let mut offer = Offer::new(None);
        offer.updates.stalled = Duration::from_secs(2);
        let start = std::time::Instant::now();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| Offer::serve(&offer.releases, || {}, Duration::from_millis(500)));
            offer.fetched(&core, &[])
        });
        assert_eq!(downloaded(&result), Ok(PROBE));
        assert!(start.elapsed() > offer.updates.stalled, "it was not slow");
    }

    #[test]
    fn a_download_that_was_cut_can_be_asked_for_again() {
        let (_folder, core, _device) = a_computer();
        let offer = Offer::new(None);
        assert!(matches!(
            refusal(offer.accept(&core, &[])),
            CommandError::UpdateFailed { .. }
        ));
        assert_eq!(downloaded(&offer.download(&core, &[], || {})), Ok(PROBE));
    }

    #[test]
    fn a_download_where_nothing_arrives_is_given_up() {
        let (_folder, core, _device) = a_computer();
        let mut offer = Offer::new(None);
        offer.updates.stalled = Duration::from_millis(100);
        // Whoever asks is left waiting: the connection is taken by the system, and nobody answers.
        let error = refusal(offer.fetched(&core, &[]));
        assert!(
            matches!(error, CommandError::UpdateStalled { .. }),
            "{error:?}"
        );
        assert!(offer.updates.start().is_ok(), "another window can");
        // The one given up is still in the queue of the listener: it is taken and hung up on.
        drop(offer.releases.accept());
        offer.updates.stalled = STALLED;
        assert_eq!(downloaded(&offer.download(&core, &[], || {})), Ok(PROBE));
    }

    #[test]
    fn another_check_keeps_what_was_downloaded_of_the_same_package_only() {
        let kept = |signature: &str| {
            let offer = Offer::new(None);
            offer.has(PROBE.to_vec());
            offer.updates.keep(Some(offered("0.2.0", signature)));
            let pending = offer.updates.pending();
            pending.as_ref().unwrap().bytes.is_some()
        };
        assert!(kept(PROBE_SIGNATURE));
        assert!(!kept(OTHER_KEY_SIGNATURE));
    }

    #[test]
    fn one_given_back_never_takes_the_place_of_a_newer_one() {
        let offer = Offer::new(None);
        let taken = offer.updates.take("0.2.0").unwrap();
        offer.updates.keep(Some(offered("0.3.0", PROBE_SIGNATURE)));
        offer.updates.give_back(taken);
        let pending = offer.updates.pending();
        assert_eq!(pending.as_ref().unwrap().update.version, "0.3.0");
    }

    /// The probe is signed and no installer: the updater refuses it before it runs anything, or
    /// touches the program.
    #[test]
    fn what_was_not_installed_cuts_nothing_and_can_be_installed_again() {
        use tauri::Listener;
        let (_folder, core, device) = a_computer();
        open_session(&core, &device);
        until_live(&core, 1);
        let agreed = told(&core);
        let offer = Offer::new(None);
        offer.has(PROBE.to_vec());
        let said = Arc::new(Mutex::new(Vec::<UpdateProgress>::new()));
        offer.app.listen_any(UpdateProgress::NAME, {
            let said = said.clone();
            move |event| {
                let progress = serde_json::from_str(event.payload()).unwrap();
                said.lock().unwrap().push(progress);
            }
        });
        let windows = Windows::default();
        let install = || {
            tauri::async_runtime::block_on(install(
                offer.app.handle(),
                &offer.updates,
                &windows,
                Some(&core),
                "0.2.0",
                &agreed,
            ))
        };
        for _ in 0..2 {
            let error = install().unwrap_err();
            assert!(
                matches!(error, CommandError::UpdateFailed { closed: false, .. }),
                "{error:?}"
            );
            // The same session, never closed; and it all goes on as before.
            assert_eq!(told(&core), agreed);
            assert!(offer.updates.start().is_ok());
            let all = downloading(PROBE.len() as u64, Some(PROBE.len() as u64));
            assert_eq!(
                std::mem::take(&mut *said.lock().unwrap()),
                [all, UpdateProgress::Installing]
            );
        }
        open_session(&core, &device);
        until_live(&core, 2);
    }

    // ── What agents have under way (SSH-428) ─────────────────────────────────────────────────

    /// Its whole name, for the test binary to run it alone.
    const AGENTS_SERVER: &str = "update::tests::stand_in_agents_server";

    /// The agents' server of the tests below, which run it: another process over the folder it is
    /// given, where an agent runs a command on the server `silent` until the process is ended.
    #[test]
    #[ignore = "the stand-in agents' server of the tests of an update, run by them"]
    fn stand_in_agents_server() {
        let args: Vec<String> = std::env::args().collect();
        let Some(at) = args.iter().position(|arg| arg == AGENTS_SERVER) else {
            return;
        };
        let folder = Path::new(&args[at + 1]);
        let _ = run_as_an_agent(folder);
    }

    /// What came of a command that an agent runs on the server `silent` of `folder`.
    fn run_as_an_agent(folder: &Path) -> Result<(), String> {
        tauri::async_runtime::block_on(async {
            let core = a_core(folder);
            core.tell_agents_work(folder);
            let audit = spelaionssh_store::Store::open(folder.join("ssh/state.db"))
                .await
                .unwrap();
            core.agent_run_command(
                &audit,
                "an agent",
                spelaionssh_config::ConnectionKey::personal(spelaionssh_config::ConnectionId::new(
                    "silent",
                )),
                "sleep 600",
                spelaionssh_core::agents::CommandLimits::default(),
                spelaionssh_core::approval::Withdrawal::never(),
            )
            .await
            .map(drop)
            .map_err(|error| error.to_string())
        })
    }

    /// A process that a test started, ended with it.
    struct Process(std::process::Child);

    impl Drop for Process {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The agents of a computer, and the app that looks at what they do as it does on Windows,
    /// on any system.
    struct Agents {
        folder: spelaionssh_testing::Folder,
        core: Core,
        /// It takes a connection and says nothing: a command on it stays under way.
        silent: std::net::TcpListener,
    }

    impl Agents {
        fn new() -> Self {
            let (folder, core, silent) = a_computer();
            let (servers, ssh) = (folder.path().join("servers"), folder.path().join("ssh"));
            std::fs::create_dir_all(&servers).unwrap();
            std::fs::create_dir_all(&ssh).unwrap();
            std::fs::write(
                servers.join("silent.toml"),
                format!(
                    "schema_version = 1\nhost = \"127.0.0.1\"\nport = {}\nuser = \"u\"\n\
                     connect_timeout = 120\n",
                    silent.local_addr().unwrap().port()
                ),
            )
            .unwrap();
            std::fs::write(
                ssh.join("agents.toml"),
                "schema_version = 1\n\n[[access]]\nserver = \"silent\"\nrun_commands = true\n",
            )
            .unwrap();
            Self {
                folder,
                core,
                silent,
            }
        }

        /// An update offered by the app that looks at them.
        fn offer(&self) -> Offer {
            let mut offer = Offer::new(None);
            offer.updates.agents = Some(AgentsWork::new(self.folder.path()));
            offer
        }

        fn under_way(&self) -> bool {
            AgentsWork::new(self.folder.path()).under_way()
        }

        /// An agent's command under way, in a process of its own.
        fn work(&self) -> (Process, std::net::TcpStream) {
            let mut program = std::process::Command::new(std::env::current_exe().unwrap());
            program
                .arg(AGENTS_SERVER)
                .arg(self.folder.path())
                .args(["--exact", "--include-ignored", "--quiet"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null());
            // CREATE_NO_WINDOW: a console of its own would be on the person's screen.
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut program, 0x0800_0000);
            let process = Process(program.spawn().unwrap());
            (process, self.reached())
        }

        /// The connection that an agent's command makes.
        fn reached(&self) -> std::net::TcpStream {
            self.silent.set_nonblocking(true).unwrap();
            for _ in 0..6000 {
                if let Ok((connection, _)) = self.silent.accept() {
                    return connection;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("no agent's command reached the server");
        }

        fn until_nothing_is_under_way(&self) {
            for _ in 0..4000 {
                if !self.under_way() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("the agents' work is still under way");
        }
    }

    #[test]
    fn what_an_agent_runs_is_asked_about_and_never_waited_for() {
        let agents = Agents::new();
        let offer = agents.offer();
        let (process, _connection) = agents.work();
        let asked = [WorkItem::Agents];
        // Not told of it: before the download.
        assert_eq!(
            refusal(offer.accept(&agents.core, &[])),
            CommandError::MoreUnderWay {
                work: asked.to_vec()
            }
        );
        // Told of it, it is cut, however long it would go on.
        let since = std::time::Instant::now();
        let ready = offer.download(&agents.core, &asked, || {});
        assert_eq!(downloaded(&ready), Ok(PROBE));
        assert!(since.elapsed() < Duration::from_secs(20), "it waited");
        // It is still there: only the installer ends it.
        assert!(agents.under_way());
        drop(ready);
        drop(process);
        agents.until_nothing_is_under_way();
        assert!(offer.accept(&agents.core, &[]).is_err_and(|error| {
            // Nothing to ask about any more: what stops it is that the update was taken above.
            !matches!(error, CommandError::MoreUnderWay { .. })
        }));
    }

    #[test]
    fn what_an_agent_starts_during_the_download_is_asked_about_with_the_rest() {
        let agents = Agents::new();
        let offer = agents.offer();
        let device = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        open_session(&agents.core, &device);
        until_live(&agents.core, 1);
        let mut work = told(&agents.core);
        let mut started = None;
        let error = refusal(offer.download(&agents.core, &work, || {
            started = Some(agents.work());
        }));
        work.push(WorkItem::Agents);
        assert_eq!(error, CommandError::MoreUnderWay { work: work.clone() });
        // Told of it, it goes on with what it downloaded.
        assert_eq!(downloaded(&offer.accept(&agents.core, &work)), Ok(PROBE));
    }

    #[test]
    fn no_call_of_an_agent_starts_from_the_last_look_until_the_installation_is_over() {
        let agents = Agents::new();
        let offer = agents.offer();
        let ready = offer.download(&agents.core, &[], || {});
        assert_eq!(downloaded(&ready), Ok(PROBE));
        let refused = run_as_an_agent(agents.folder.path()).unwrap_err();
        assert!(refused.contains("an update of SpelaionSSH"), "{refused}");
        // It was not installed: agents work again.
        drop(ready);
        let (_process, _connection) = agents.work();
        assert!(agents.under_way());
    }

    /// Nor when the person is asked again: what agents do is held only once they agreed to all.
    #[test]
    fn agents_go_on_when_the_person_is_asked_again() {
        let agents = Agents::new();
        let offer = agents.offer();
        let device = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let error = refusal(offer.download(&agents.core, &[], || {
            open_session(&agents.core, &device);
        }));
        assert!(matches!(error, CommandError::MoreUnderWay { .. }));
        let (_process, _connection) = agents.work();
        assert!(agents.under_way());
    }

    #[test]
    fn a_call_that_does_not_end_starting_is_asked_about() {
        let agents = Agents::new();
        let offer = agents.offer();
        // As one that is past the gate and never shares the work.
        let gate =
            std::fs::File::create(agents.folder.path().join("ssh/agents-gate.lock")).unwrap();
        gate.try_lock_shared().unwrap();
        let error = refusal(offer.download(&agents.core, &[], || {}));
        assert_eq!(
            error,
            CommandError::MoreUnderWay {
                work: vec![WorkItem::Agents]
            }
        );
    }

    /// The updater ends the app as it starts the installer, and its locks go with it.
    #[test]
    fn agents_are_kept_out_once_the_app_ends_for_the_installer() {
        let agents = Agents::new();
        let offer = agents.offer();
        let ready = offer.download(&agents.core, &[], || {});
        assert_eq!(downloaded(&ready), Ok(PROBE));
        drop(ready);
        let Offer { app, updates, .. } = offer;
        app.manage(updates);
        app.manage(None::<Sessions>);
        quit_for_the_installer(app.handle());
        let refused = run_as_an_agent(agents.folder.path()).unwrap_err();
        assert!(refused.contains("an update of SpelaionSSH"), "{refused}");

        // The installer did not start: agents work again.
        let updates = app.state::<Updates>();
        updates.keep(Some(offered("0.2.0", PROBE_SIGNATURE)));
        updates.pending().as_mut().unwrap().bytes = Some(Arc::new(PROBE.to_vec()));
        let error = tauri::async_runtime::block_on(install(
            app.handle(),
            &updates,
            &Windows::default(),
            Some(&agents.core),
            "0.2.0",
            &[],
        ))
        .unwrap_err();
        assert!(
            matches!(error, CommandError::UpdateFailed { closed: true, .. }),
            "{error:?}"
        );
        let (_process, _connection) = agents.work();
        assert!(agents.under_way());
    }

    /// Only the Windows installer closes the agents' servers.
    #[test]
    fn agents_are_looked_at_on_windows_alone() {
        let folder = spelaionssh_testing::folder();
        let context = tauri::test::mock_context(tauri::test::noop_assets());
        let updates = Updates::new::<tauri::test::MockRuntime>(&context, Some(folder.path()));
        assert_eq!(updates.agents.is_some(), cfg!(windows));
    }

    // ── The end on Windows (SSH-429) ─────────────────────────────────────────────────────────

    /// Its whole name, for the test binary to run it alone.
    const STAND_IN: &str = "update::tests::stand_in_x_server";

    /// The stand-in X server of the test below, which runs it: it listens at the port it is
    /// given.
    #[test]
    #[ignore = "the stand-in program of the test of the end on Windows, run by it"]
    fn stand_in_x_server() {
        let args: Vec<String> = std::env::args().collect();
        let Some(at) = args.iter().position(|arg| arg == STAND_IN) else {
            return;
        };
        let port: u16 = args[at + 1].parse().unwrap();
        let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        for stream in listener.incoming() {
            drop(stream);
        }
    }

    /// What the updater runs on Windows just before the installer. That the installer starts and
    /// the app ends then is the updater's, and no test reaches it.
    #[test]
    fn before_the_installer_starts_all_that_quitting_closes_is_closed() {
        let (_folder, core, _device) = a_computer();
        // Below the ports that the system gives to the tests running beside this one: none takes
        // it before the stand-in does.
        let number = (400..450)
            .find(|number| std::net::TcpListener::bind(("127.0.0.1", 6000 + number)).is_ok())
            .expect("a free display");
        let port: u16 = 6000 + number;
        let x_server = spelaionssh_config::XServerSettings {
            program: std::env::current_exe().unwrap().display().to_string(),
            args: [STAND_IN, &port.to_string()]
                .into_iter()
                .chain(["--exact", "--include-ignored", "--quiet"])
                .map(String::from)
                .collect(),
            start: spelaionssh_config::XServerStart::Never,
        };
        tauri::async_runtime::block_on(async {
            let display = format!("127.0.0.1:{number}");
            core.x_server().set(x_server, display).await;
            core.x_server().start().await.unwrap();
        });
        assert!(matches!(told(&core)[..], [WorkItem::XServer(_)]));

        let offer = Offer::new(None);
        offer.has(PROBE.to_vec());
        let app = offer.app.handle();
        app.manage(Some(Sessions {
            core: core.clone(),
            prompts: spelaionssh_core::Prompts::with_keychain(Arc::new(
                spelaionssh_core::secrets::SystemKeychain,
            )),
        }));
        let context = tauri::test::mock_context(tauri::test::noop_assets());
        app.manage(Updates::new::<tauri::test::MockRuntime>(&context, None));
        quit_for_the_installer(app);
        assert!(told(&core).is_empty(), "the X server ended");

        // The installer did not start: it is said once that the app had begun to close.
        let updates = app.state::<Updates>();
        updates.keep(offer.updates.take("0.2.0").map(|offered| offered.update));
        let windows = Windows::default();
        for begun in [true, false] {
            updates.pending().as_mut().unwrap().bytes = Some(Arc::new(PROBE.to_vec()));
            let error = tauri::async_runtime::block_on(install(
                app,
                &updates,
                &windows,
                Some(&core),
                "0.2.0",
                &[],
            ))
            .unwrap_err();
            assert!(
                matches!(error, CommandError::UpdateFailed { closed, .. } if closed == begun),
                "{error:?}"
            );
        }
    }
}
