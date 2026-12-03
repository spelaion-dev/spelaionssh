# Releasing

How a release is built and published, what its installers are, and what people see while they
are not signed by the operating system. The workflow is `.github/workflows/release.yml`; the
process around it (a pull request `dev` → `main`, merged with a merge commit, nothing else into
`dev` until it is tagged) is in `AGENTS.md`, "Branches".

## Making a release

1. Set the version in the three places that say it, in a pull request to `dev`:
   `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/package.json` (and its lock file) and
   `[workspace.package]` in `Cargo.toml`. The workflow refuses a tag that differs from them, or
   versions that differ from each other.
2. Merge `dev` into `main` (a pull request, merged with a merge commit).
3. Tag that commit of `main` and push the tag: `git tag -a v0.2.0 -m "…"` and
   `git push origin v0.2.0`. A tag whose commit is not on `main` is refused.

The workflow then builds the installers on Windows, macOS and Linux, checks that each one
installs and starts on a clean system, and attaches them to the tag's GitHub release:

- If a release for the tag already exists (made by hand, with its notes), the installers are
  added to it, and its notes and its state (draft, pre-release) are kept.
- Otherwise it makes one: titled "SpelaionSSH 0.2.0", its notes being the annotated tag's
  message followed by the subject of every commit since the previous tag (commit subjects go
  into the release notes as they are, `AGENTS.md`). A version with a suffix (`0.2.0-rc.1`) is
  marked as a pre-release; any other is published as the latest release.

A failed build, size check or start check publishes nothing: the release is made, as a draft
first, only after every installer passed.

## The installers

| System | Installer | Notes |
|---|---|---|
| Windows 10 and 11 | `SpelaionSSH_X.Y.Z_x64-setup.exe` (NSIS) | Installs per user, in `%LOCALAPPDATA%\SpelaionSSH`, with no administrator; in English or Spanish, after the system's language. Installs WebView2 if the system lacks it. |
| macOS 12 or later | `SpelaionSSH_X.Y.Z_universal.dmg` | One app for Apple Silicon and Intel; opening the dmg shows the license to agree to, then the app is dragged onto Applications. |
| Linux, x86-64 | `.deb` (Debian, Ubuntu), `.rpm` (Fedora, openSUSE), `.AppImage` (any) | The deb and the rpm take WebKitGTK 4.1 from the system; the AppImage carries it. Built on Ubuntu 22.04, so they run on systems as old as it. |

PERF-2 (an installer under 20 MB) is checked on every build and fails it when an installer is
over. The AppImage is measured and shown, not held to it: it carries WebKitGTK and GTK, which
every other installer takes from the system.

## Rehearsing

A pull request that changes the release workflow, `tauri.conf.json` or the release scripts
runs the whole workflow but its last job; so does running it by hand on any branch (Actions →
Release → Run workflow), once the workflow is on `main`. The installers are built and checked
and kept as the run's artifacts for 14 days; nothing is published, no tag is needed and no
secret is read. The run's summary shows the installers' sizes and the notes a release would get.

## What the checks do

- **Versions**: the tag, `tauri.conf.json`, `package.json` and `Cargo.toml` agree
  (`apps/desktop/scripts/release.mjs version`).
- **Size**: each installer against PERF-2 (`release.mjs sizes`).
- **Install and start**: each installer is installed as a person would and the installed app
  is started with a personal folder of its own; it passes when the app still runs, with its
  window open, 20 seconds later.
  - Windows: a silent install (`/S`) on the runner, the window's title checked, then a silent
    uninstall that must remove the app.
  - macOS: the dmg mounted, the app copied out of it, checked to be universal and to ask for
    macOS 12, its signature verified, and started. A runner gives no access to the window
    list, so only the process is checked.
  - Linux: each installer in a fresh container with nothing installed but a virtual display
    (`apps/desktop/scripts/start-in-container.sh`): the deb in Ubuntu 22.04 and Debian 13
    (installed by `apt`, so its dependencies are checked), the rpm in Fedora (by `dnf`), the
    AppImage in an Ubuntu with only what every desktop has (X11, Wayland, OpenGL, fonts:
    AppImage's exclude list) and no GTK or WebKitGTK. WebKitGTK's sandbox is turned off there only,
    because an unprivileged container cannot make it.

What no runner shows is a person at a real screen: the macOS app is never looked at, and no
check clicks through an installer's pages. Those are tried by hand when a release says so.

## Signing by the operating system

The installers are **not signed** by Windows or Apple yet (decided by the owner on 2026-12-03):
that waits for a Windows code-signing certificate and an Apple Developer account. Meanwhile:

- **Windows**: SmartScreen shows "Windows protected your PC" when the installer is run. Choose
  **More info**, then **Run anyway**. The installer and the app are otherwise the same.
- **macOS**: the app is signed ad hoc (which Apple Silicon needs to run it at all) and not
  notarized, so Gatekeeper refuses its first start ("Apple could not verify…"). On macOS 15
  and later, open **System Settings → Privacy & Security**, find the message about SpelaionSSH
  under Security and choose **Open Anyway**, then confirm. On macOS 12 to 14, right-click (or
  Control-click) the app in Applications, choose **Open**, then **Open** again. Either is
  needed once.
- **Linux**: nothing changes; packages are not signed either.

The workflow is ready for both. It reads these repository secrets, only for a tag, and does
nothing while they do not exist (a warning on the run says the installers are unsigned):

| Secret | What it holds |
|---|---|
| `WINDOWS_CERTIFICATE` | The code-signing certificate and its private key, a `.pfx` file in base64 |
| `WINDOWS_CERTIFICATE_PASSWORD` | The `.pfx` file's password |
| `APPLE_CERTIFICATE` | The "Developer ID Application" certificate, a `.p12` file in base64 |
| `APPLE_CERTIFICATE_PASSWORD` | The `.p12` file's password |
| `APPLE_SIGNING_IDENTITY` | Its name, as `Developer ID Application: Name (TEAMID)` |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | For notarization: the Apple account, an app-specific password and the team's id |

Each is set with `gh secret set NAME -R spelaion-dev/spelaionssh` (it asks for the value; a
file goes in with `base64 -w0 file.pfx | gh secret set WINDOWS_CERTIFICATE -R …`).

On Windows the certificate is imported into the runner's store and Tauri signs the app and
the installer with it by thumbprint, timestamped by DigiCert. A certificate bought since June
2023 lives on a hardware token or in a cloud service and cannot be exported as a `.pfx`: then
that step is replaced by Tauri's `bundle.windows.signCommand` for that service (for example
Azure Artifact Signing), in a pull request that waits for the owner. On macOS Tauri reads the
`APPLE_*` variables itself: it imports the certificate into a temporary keychain, signs with
the identity, and notarizes and staples when the account's variables are there.
