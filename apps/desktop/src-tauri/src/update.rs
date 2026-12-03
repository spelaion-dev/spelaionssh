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
//! (the app starts with no sessions, as it always does).
//!
//! Releases only, unless the settings opt into pre-releases (`[updates] prereleases`): the
//! stable manifest is the one GitHub serves from the latest release, which skips pre-releases;
//! with pre-releases, the newest release of the project's list that has a manifest, pre-release
//! or not. Either way the plugin installs only a version newer than the running one.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_specta::Event;

use crate::error::{CmdResult, CommandError};
use crate::sessions::{Sessions, core};
use crate::settings;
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
    pending: Mutex<Option<Update>>,
}

impl Updates {
    /// A build made with `tauri.update.conf.json` has the updater's section in its
    /// configuration; any other build has none.
    pub fn new<R: tauri::Runtime>(context: &tauri::Context<R>) -> Self {
        Self {
            configured: context.config().plugins.0.contains_key("updater"),
            pending: Mutex::new(None),
        }
    }

    pub fn configured(&self) -> bool {
        self.configured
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

/// The project's list of releases, for the pre-release channel.
async fn list_releases() -> Result<Vec<ListedRelease>, String> {
    // The same TLS provider the updater installs for its own requests.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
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

/// How many sessions are live now, as the core counts them: connecting or connected.
pub fn live_sessions(sessions: &State<'_, Option<Sessions>>) -> u32 {
    core(sessions)
        .map(|core| {
            core.sessions()
                .iter()
                .filter(|session| session.state.is_live())
                .count()
        })
        .unwrap_or(0)
        .try_into()
        .unwrap_or(u32::MAX)
}

/// Downloads `version`, the update the last check offered, verifies it, closes every session
/// and installs it. `closing_sessions` is how many live sessions the person was told would
/// close: with more live now, nothing happens and the page asks again.
pub async fn install(
    app: &AppHandle,
    updates: &Updates,
    sessions: &State<'_, Option<Sessions>>,
    version: &str,
    closing_sessions: u32,
) -> CmdResult<()> {
    let live = live_sessions(sessions);
    if live > closing_sessions {
        return Err(CommandError::LiveSessions { count: live });
    }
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
    // Verified (by `download`, and again by `install`): only now does anything close. Every
    // session ends, and none is reopened by the new version.
    if let Ok(core) = core(sessions) {
        for session in core.sessions() {
            core.close(session.session);
        }
    }
    update
        .install(&bytes)
        .map_err(|error| not_installed(version, error))?;
    // Windows has ended the app already: its installer starts the new version. Elsewhere the
    // new version is in place, and starts now.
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
    Ok(live_sessions(&sessions))
}

/// Installs the update the last check offered, closing `closing_sessions` live sessions; the
/// app then starts again as the new version.
#[command]
pub async fn install_update(
    version: String,
    closing_sessions: u32,
    app: AppHandle,
    updates: State<'_, Updates>,
    sessions: State<'_, Option<Sessions>>,
) -> CmdResult<()> {
    install(&app, &updates, &sessions, &version, closing_sessions).await
}

/// The end-to-end test's build (`--features update-test`, `scripts/update-e2e.mjs`), never in a
/// release the app ships: at start it checks, and installs what it finds as if the person had
/// confirmed with no session open, writing each step to `spelaionssh-update-test.jsonl` in the
/// system's temporary folder, then ends. The script reads that file: a refused update, a failed
/// one, or the new version saying it is up to date after it restarted.
#[cfg(feature = "update-test")]
pub fn run_test(app: AppHandle) {
    use std::io::Write;
    use tauri::Manager;
    fn write(line: serde_json::Value) {
        let path = std::env::temp_dir().join("spelaionssh-update-test.jsonl");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{line}");
        }
    }
    tauri::async_runtime::spawn(async move {
        let current = app.package_info().version.to_string();
        write(serde_json::json!({ "event": "start", "version": current }));
        let updates = app.state::<Updates>();
        let sessions = app.state::<Option<Sessions>>();
        let outcome = match check(&app, &updates).await {
            Ok(UpdateCheckItem::Available { version, .. }) => {
                write(
                    serde_json::json!({ "event": "available", "version": current, "update": version }),
                );
                // Only an error comes back: on success the app has ended or restarted.
                install(&app, &updates, &sessions, &version, 0).await.err()
            }
            Ok(UpdateCheckItem::UpToDate { .. }) => {
                write(serde_json::json!({ "event": "upToDate", "version": current }));
                None
            }
            Ok(UpdateCheckItem::NotConfigured { .. }) => {
                write(serde_json::json!({ "event": "notConfigured", "version": current }));
                None
            }
            Err(error) => Some(error),
        };
        if let Some(error) = outcome {
            write(serde_json::json!({ "event": "error", "version": current, "error": error }));
        }
        app.exit(0);
    });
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
}
