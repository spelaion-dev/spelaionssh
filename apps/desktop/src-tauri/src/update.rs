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
//! (the app starts with no sessions, as it always does). A session opened while it downloads is
//! one the person was not told of: they are asked again (SSH-421). Not while another copy of the
//! app is open, which the installer would close without asking (SSH-416).
//!
//! Releases only, unless the settings opt into pre-releases (`[updates] prereleases`): the
//! stable manifest is the one GitHub serves from the latest release, which skips pre-releases;
//! with pre-releases, the newest release of the project's list that has a manifest, pre-release
//! or not. Either way the plugin installs only a version newer than the running one.

use std::path::Path;
use std::sync::Mutex;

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
use spelaionssh_core::{Core, SessionId};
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
    pending: Mutex<Option<Update>>,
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
        }
    }

    pub fn configured(&self) -> bool {
        self.configured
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

    fn keep(&self, update: Option<Update>) {
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = update;
    }

    /// The update last offered, if it is still `version`; taken, so it is installed once.
    fn take(&self, version: &str) -> Option<Update> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending
            .as_ref()
            .is_some_and(|update| update.version == version)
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
        }
    }
}

/// The sessions live now, as the core counts them: connecting or connected.
fn live(core: Option<&Core>) -> Vec<SessionId> {
    core.map(Core::sessions)
        .unwrap_or_default()
        .into_iter()
        .filter(|session| session.state.is_live())
        .map(|session| session.session)
        .collect()
}

/// How many `sessions` are, as the page is told.
fn count(sessions: &[SessionId]) -> u32 {
    sessions.len().try_into().unwrap_or(u32::MAX)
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
    /// Kept until the update is installed.
    alone: Option<Alone<'a>>,
}

/// Downloads `version`, the update the last check offered, and verifies it. `closing_sessions` is
/// how many live sessions the person was told would close: with more live now, or with a new one
/// once it is here, the page asks again. With another copy of the app open it is refused. Either
/// way nothing closes, and the update can still be installed later.
async fn fetch<'a, R: tauri::Runtime>(
    app: &AppHandle<R>,
    updates: &'a Updates,
    core: Option<&Core>,
    version: &str,
    closing_sessions: u32,
) -> CmdResult<Ready<'a>> {
    let agreed = live(core);
    if count(&agreed) > closing_sessions {
        return Err(CommandError::LiveSessions {
            count: count(&agreed),
        });
    }
    // Asked again once it is here: this is only to say it before the download.
    drop(updates.alone()?);
    let update = updates.take(version).ok_or(CommandError::UpdateGone)?;
    let mut received: u64 = 0;
    let bytes = update
        .download(
            |chunk, total| {
                received += chunk as u64;
                let _ = UpdateProgress {
                    received: u32::try_from(received).unwrap_or(u32::MAX),
                    total: total.map(|total| u32::try_from(total).unwrap_or(u32::MAX)),
                }
                .emit(app);
            },
            || {},
        )
        .await
        .map_err(|error| not_installed(version, error))?;
    let alone = match updates.alone() {
        Ok(alone) => alone,
        Err(error) => {
            // The person closes the other copy and tries again.
            updates.keep(Some(update));
            return Err(error);
        }
    };
    // Which ones, not how many: one opened as another ended is new too.
    let now = live(core);
    if now.iter().any(|session| !agreed.contains(session)) {
        updates.keep(Some(update));
        return Err(CommandError::LiveSessions { count: count(&now) });
    }
    Ok(Ready {
        update,
        bytes,
        alone,
    })
}

/// Downloads and verifies `version` ([`fetch`]), closes every session and installs it.
pub async fn install(
    app: &AppHandle,
    updates: &Updates,
    windows: &Windows,
    sessions: &State<'_, Option<Sessions>>,
    version: &str,
    closing_sessions: u32,
) -> CmdResult<()> {
    let core = core(sessions).ok();
    let Ready {
        update,
        bytes,
        alone,
    } = fetch(app, updates, core.as_ref(), version, closing_sessions).await?;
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
    if let Err(error) = update.install(&bytes) {
        for window in in_sight {
            let _ = window.show();
        }
        return Err(not_installed(version, error));
    }
    // Windows has ended the app already: its installer starts the new version. Elsewhere the
    // new version is in place, and starts now, finding the lock shared again. The windows are
    // still held: closing the last would end the app without starting it.
    drop(alone);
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

/// How many sessions installing an update would close.
#[command]
pub async fn live_session_count(sessions: State<'_, Option<Sessions>>) -> CmdResult<u32> {
    Ok(count(&live(core(&sessions).ok().as_ref())))
}

/// Installs the update the last check offered, closing `closing_sessions` live sessions; the
/// app then starts again as the new version.
#[command]
pub async fn install_update(
    version: String,
    closing_sessions: u32,
    app: AppHandle,
    updates: State<'_, Updates>,
    windows: State<'_, Windows>,
    sessions: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    install(
        &app,
        &updates,
        &windows,
        &sessions,
        &version,
        closing_sessions,
    )
    .await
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

    // ── The sessions opened while it downloads (SSH-421) ─────────────────────────────────────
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
    fn open_session(core: &Core, device: &std::net::TcpListener) -> SessionId {
        let address = device.local_addr().unwrap();
        core.open_quick(
            &spelaionssh_config::QuickTarget::parse(&format!("telnet://{address}")).unwrap(),
            spelaionssh_core::TerminalSize { cols: 80, rows: 24 },
            std::sync::Arc::new(spelaionssh_core::NonInteractive),
        )
    }

    /// Fetches the probe having told the person that `told` sessions would close; `meanwhile`
    /// happens once its download has started. What came of it, and whether the update is still
    /// there to be installed.
    fn fetched(core: &Core, told: u32, meanwhile: impl FnOnce() + Send) -> (CmdResult<()>, bool) {
        use std::io::{Read, Write};
        let releases = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/probe", releases.local_addr().unwrap());
        let (app, update) = offered_at(&url, "0.2.0", PROBE_SIGNATURE);
        let context = tauri::test::mock_context(tauri::test::noop_assets());
        let updates = Updates::new::<tauri::test::MockRuntime>(&context, None);
        updates.keep(Some(update));
        // The progress is announced, as in the app.
        tauri_specta::Builder::<tauri::test::MockRuntime>::new()
            .events(tauri_specta::collect_events![UpdateProgress])
            .mount_events(&app);
        // There was no check to install it.
        use_tls_provider();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                // Not for ever: the download may fail before it asks for anything.
                releases.set_nonblocking(true).unwrap();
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
            });
            tauri::async_runtime::block_on(fetch(app.handle(), &updates, Some(core), "0.2.0", told))
                .map(|ready| assert_eq!(ready.bytes, PROBE))
        });
        (result, updates.take("0.2.0").is_some())
    }

    #[test]
    fn a_session_opened_during_the_download_is_asked_about_and_stays() {
        let folder = spelaionssh_testing::folder();
        let device = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let core = tauri::async_runtime::block_on(async { a_core(folder.path()) });
        let open = || tauri::async_runtime::block_on(async { open_session(&core, &device) });
        let (result, kept) = fetched(&core, 0, || {
            open();
        });
        assert_eq!(result, Err(CommandError::LiveSessions { count: 1 }));
        assert!(kept, "it can be installed once the person has answered");
        assert_eq!(live(Some(&core)).len(), 1);

        // Told of that one, the update goes on; and it asks again when another takes its place.
        let first = live(Some(&core))[0];
        assert_eq!(fetched(&core, 1, || {}).0, Ok(()));
        let (result, _) = fetched(&core, 1, || {
            core.close(first);
            open();
            while live(Some(&core)).contains(&first) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        assert_eq!(result, Err(CommandError::LiveSessions { count: 1 }));
    }

    #[test]
    fn a_session_that_ends_during_the_download_asks_nothing() {
        let folder = spelaionssh_testing::folder();
        let device = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let core = tauri::async_runtime::block_on(async { a_core(folder.path()) });
        let session = tauri::async_runtime::block_on(async { open_session(&core, &device) });
        let (result, _) = fetched(&core, 1, || {
            core.close(session);
            while !live(Some(&core)).is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        assert_eq!(result, Ok(()));
    }
}
