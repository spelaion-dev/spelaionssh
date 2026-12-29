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
//! An update is installed only when the person asks, after being told how many sessions are
//! live: installing closes every session, and nothing reconnects or is replayed afterwards
//! (the app starts with no sessions, as it always does). A session opened, or connected again,
//! after they were told is one they were not told of: they are asked again (SSH-421). From the
//! last look at them to the end no session connects: on Linux a package waits for the
//! administrator's password meanwhile, for as long as it takes (SSH-423). Not while another copy
//! of the app is open, which the installer would close without asking (SSH-416).
//!
//! Releases only, unless the settings opt into pre-releases (`[updates] prereleases`): the
//! stable manifest is the one GitHub serves from the latest release, which skips pre-releases;
//! with pre-releases, the newest release of the project's list that has a manifest, pre-release
//! or not. Either way the plugin installs only a version newer than the running one.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_specta::Event;

use crate::error::{CmdResult, CommandError};
use crate::sessions::{Sessions, core};
use crate::settings;
use crate::windows::Windows;
use spelaionssh_core::running::{Alone, Running};
use spelaionssh_core::{Core, HeldLives, LifeId};
use spelaionssh_desktop_macros::command;

/// The project's releases, newest first, pre-releases included (GitHub's REST API).
const RELEASES_API: &str =
    "https://api.github.com/repos/spelaion-dev/spelaionssh/releases?per_page=30";

/// The update manifest each release carries, written by the release workflow.
pub const MANIFEST: &str = "latest.json";

/// Whether this build can update itself, and the update found by the last check, kept for the
/// person's answer.
pub struct Updates {
    configured: bool,
    /// This copy among those that are open. `None` without a personal folder to say it in.
    running: Option<Running>,
    pending: Mutex<Option<Offered>>,
    /// A window is downloading or installing it ([`UnderWay`]).
    under_way: AtomicBool,
}

/// An update kept for the person's answer.
struct Offered {
    update: Update,
    /// Downloaded already, for an answer that had to be asked again: never installed without
    /// being verified once more.
    bytes: Option<Vec<u8>>,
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
        Self {
            configured: context.config().plugins.0.contains_key("updater"),
            running: personal.and_then(|personal| Running::new(personal).ok()),
            pending: Mutex::new(None),
            under_way: AtomicBool::new(false),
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

    fn keep(&self, offered: Option<Offered>) {
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = offered;
    }

    /// The update last offered, if it is still `version`; taken, so it is installed once.
    fn take(&self, version: &str) -> Option<Offered> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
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

/// How much of the update has arrived, for its progress bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    /// Bytes received so far.
    pub received: u32,
    /// The update's size, when the server says it.
    pub total: Option<u32>,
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
    let mut builder = app.updater_builder();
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
    updates.keep(found.map(|update| Offered {
        update,
        bytes: None,
    }));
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
        }
    }
}

/// A live session as the person was told of it: the same one, connected again, is another. Exact
/// on the page up to 2^53, far past any run of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct LifeItem(#[specta(type = u32)] u64);

/// `lives`, as the page is told of them.
fn items(lives: &[LifeId]) -> Vec<LifeItem> {
    lives.iter().map(|life| LifeItem(life.0)).collect()
}

/// Refused when one of `live` is not among those the person was told would close: which one, not
/// how many, as one may have ended and another opened.
fn agreed(told: &[LifeItem], live: &[LifeId]) -> CmdResult<()> {
    let live = items(live);
    if live.iter().any(|life| !told.contains(life)) {
        return Err(CommandError::LiveSessions { live });
    }
    Ok(())
}

/// The windows in sight, which the updater hides on Windows before it starts the installer.
fn in_sight(app: &AppHandle) -> Vec<WebviewWindow> {
    app.webview_windows()
        .into_values()
        .filter(|window| window.is_visible().unwrap_or(true))
        .collect()
}

/// An update that is here, verified, with nothing left to ask before it is installed.
struct Ready<'a> {
    update: Update,
    bytes: Vec<u8>,
    /// The three are kept to the end, whether it is installed or not: no other copy of the app
    /// counts, no session connects and no other window installs an update. That one is the last
    /// let go: a window that asked before the others were would be told of another copy.
    alone: Option<Alone<'a>>,
    _lives: Option<HeldLives>,
    _under_way: UnderWay<'a>,
}

/// Downloads `version`, the update the last check offered, and verifies it. `told` is every live
/// session the person was told would close: with another one live now, or once the update is here,
/// the page asks again. With another copy of the app open it is refused. Either way nothing
/// closes, and the update can still be installed later, with no second download.
async fn fetch<'a, R: tauri::Runtime>(
    app: &AppHandle<R>,
    updates: &'a Updates,
    core: Option<&Core>,
    version: &str,
    told: &[LifeItem],
) -> CmdResult<Ready<'a>> {
    let under_way = updates.start()?;
    // Asked again once it is here: these two are only to say it before the download.
    agreed(told, &core.map(Core::live).unwrap_or_default())?;
    drop(updates.alone()?);
    let Offered { update, bytes } = updates.take(version).ok_or(CommandError::UpdateGone)?;
    let progress = |received: u64, total: Option<u64>| {
        let small = |bytes| u32::try_from(bytes).unwrap_or(u32::MAX);
        let _ = UpdateProgress {
            received: small(received),
            total: total.map(small),
        }
        .emit(app);
    };
    let bytes = match bytes {
        Some(bytes) => {
            update
                .verify(&bytes)
                .map_err(|error| not_installed(version, error))?;
            progress(bytes.len() as u64, Some(bytes.len() as u64));
            bytes
        }
        None => {
            let mut received = 0;
            update
                .download(
                    |chunk, total| {
                        received += chunk as u64;
                        progress(received, total);
                    },
                    || {},
                )
                .await
                .map_err(|error| not_installed(version, error))?
        }
    };
    match hold(updates, core, told) {
        Ok((alone, lives)) => Ok(Ready {
            update,
            bytes,
            alone,
            _lives: lives,
            _under_way: under_way,
        }),
        Err(error) => {
            // The person closes the other copy, or answers again, and it is here.
            updates.keep(Some(Offered {
                update,
                bytes: Some(bytes),
            }));
            Err(error)
        }
    }
}

/// The last look before anything closes: no other copy of the app is open, nor a session the
/// person was not told of, and none of either from here on.
fn hold<'a>(
    updates: &'a Updates,
    core: Option<&Core>,
    told: &[LifeItem],
) -> CmdResult<(Option<Alone<'a>>, Option<HeldLives>)> {
    let alone = updates.alone()?;
    let lives = core.map(Core::hold_new_lives);
    if let Some(lives) = &lives {
        agreed(told, lives.live())?;
    }
    Ok((alone, lives))
}

/// Downloads and verifies `version` ([`fetch`]), closes every session and installs it.
pub async fn install(
    app: &AppHandle,
    updates: &Updates,
    windows: &Windows,
    sessions: &State<'_, Option<Sessions>>,
    version: &str,
    told: &[LifeItem],
) -> CmdResult<()> {
    let core = core(sessions).ok();
    // Kept whole: what it holds is let go in its order, whatever happens below.
    let ready = fetch(app, updates, core.as_ref(), version, told).await?;
    // From here on, a window that closed could end the app with half a program written.
    let _held = windows.hold();
    // Verified (by `download`, and again by `install`): only now does anything close. Every
    // session ends, and none is reopened by the new version.
    if let Some(core) = &core {
        for session in core.sessions() {
            core.close(session.session);
        }
        // On Windows the installer ends the app without its exit: waited for here, as quitting
        // does. A server that does not answer never stops the update.
        core.end_container_shells(crate::sessions::END_SHELLS_WITHIN)
            .await;
    }
    let in_sight = in_sight(app);
    // A deb or an rpm waits here for the administrator's password, with every window in use.
    if let Err(error) = ready.update.install(&ready.bytes) {
        for window in in_sight {
            let _ = window.show();
        }
        return Err(not_installed(version, error));
    }
    // Windows has ended the app already: its installer starts the new version. Elsewhere the
    // new version is in place, and starts now, finding the lock shared again. The windows are
    // still held: closing the last would end the app without starting it. So are the sessions:
    // one that connected now would end with it.
    drop(ready.alone);
    app.restart();
}

/// Looks for a newer version of the app.
#[command]
pub async fn check_for_update(
    app: AppHandle,
    updates: State<'_, Updates>,
) -> CmdResult<UpdateCheckItem> {
    check(&app, &updates).await
}

/// The sessions installing an update would close.
#[command]
pub async fn live_sessions(sessions: State<'_, Option<Sessions>>) -> CmdResult<Vec<LifeItem>> {
    Ok(core(&sessions).map_or_else(|_| Vec::new(), |core| items(&core.live())))
}

/// Installs the update the last check offered, closing the live sessions the person was `told`
/// of; the app then starts again as the new version.
#[command]
pub async fn install_update(
    version: String,
    told: Vec<LifeItem>,
    app: AppHandle,
    updates: State<'_, Updates>,
    windows: State<'_, Windows>,
    sessions: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    install(&app, &updates, &windows, &sessions, &version, &told).await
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

    /// Waits until `core` has as many live sessions as `count`.
    fn until_live(core: &Core, count: usize) {
        for _ in 0..4000 {
            if core.live().len() == count {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("{} sessions are live, not {count}", core.live().len());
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
            updates.keep(Some(Offered {
                update,
                bytes: None,
            }));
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

        fn fetched(&self, core: &Core, told: &[LifeItem]) -> CmdResult<Ready<'_>> {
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
        fn accept(&self, core: &Core, told: &[LifeItem]) -> CmdResult<Ready<'_>> {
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
            told: &[LifeItem],
            meanwhile: impl FnOnce() + Send,
        ) -> CmdResult<Ready<'_>> {
            let releases = &self.releases;
            std::thread::scope(|scope| {
                scope.spawn(|| Self::serve(releases, meanwhile));
                self.fetched(core, told)
            })
        }

        fn serve(releases: &std::net::TcpListener, meanwhile: impl FnOnce()) {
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
            asked.write_all(PROBE).unwrap();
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
    fn told(core: &Core) -> Vec<LifeItem> {
        items(&core.live())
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
        assert_eq!(error, CommandError::LiveSessions { live: live.clone() });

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
            CommandError::LiveSessions { live: live.clone() }
        );
        // And during the download.
        let error = refusal(offer.download(&core, &live, || {
            replace(second);
        }));
        assert_eq!(error, CommandError::LiveSessions { live: told(&core) });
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
        assert_eq!(error, CommandError::LiveSessions { live: told(&core) });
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
        let Some(Offered { update, .. }) = offer.updates.take("0.2.0") else {
            panic!("it is offered");
        };
        let mut tampered = PROBE.to_vec();
        tampered[0] ^= 0x01;
        offer.updates.keep(Some(Offered {
            update,
            bytes: Some(tampered),
        }));
        assert!(matches!(
            refusal(offer.accept(&core, &[])),
            CommandError::UpdateRefused { .. }
        ));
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
}
