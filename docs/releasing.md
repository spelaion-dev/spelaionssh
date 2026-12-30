# Releasing

How a release is built and published, what its installers are, how the app updates itself,
and what people see while the installers are not signed by the operating system. The workflow is `.github/workflows/release.yml`; the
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

The tag-push workflow dispatches `release.yml` on `main`, passing the tag as `release_tag` and
the SHA from the push as `release_sha`. The release workflow checks that the current tag
matches that SHA and resolves to a commit on `main`. It builds that commit on Windows,
macOS and Linux, checks that each installer installs and starts on a clean system, and attaches
the artifacts to the tag's GitHub release:

- If a release for the tag already exists (made by hand, with its notes), the installers are
  added to it, and its notes and its state (draft, pre-release) are kept. If that state is a
  draft, the run ends in red saying so: nobody sees it until it is published by hand on GitHub.
  A run that failed after making its draft leaves one, and running it again finds it.
- Otherwise it makes one: titled "SpelaionSSH 0.2.0", its notes being the annotated tag's
  message followed by the subject of every commit since the previous tag (commit subjects go
  into the release notes as they are, `AGENTS.md`). A version with a suffix (`0.2.0-rc.1`) is
  marked as a pre-release; any other is published as the latest release.

A failed build, size check, signature check or start check publishes nothing: the release is made,
as a draft first, only after every installer passed. With the installers it carries the
update artifacts, their signatures and `latest.json` (below).

## Updates

The app updates itself from the project's GitHub releases (SSH-76, PLAT-2):

- **What is offered.** Releases only, by default: the app reads
  `releases/latest/download/latest.json`, which GitHub serves from the latest release and
  never from a pre-release. With **Settings → Updates → Offer pre-releases** it reads the
  project's list of releases instead and takes the newest that has a `latest.json`,
  pre-release or not. Only a version newer than the running one is ever offered.
- **When.** The main window looks once when the app starts (**Look for updates when the app
  starts**, on by default), and **Check now** looks again. A failed check interrupts nothing.
- **Installing** happens only when the person chooses **Install and restart**. The dialog says
  first what is under way: the live sessions, the unfinished transfers, the forwards, the commands
  running on several servers, the files open for editing, the short changes to a server or a
  container that have not ended and the X server the app started. Installing cuts all of it, and
  nothing reconnects, starts or is sent again afterwards (the app always starts with no sessions),
  but an X server that the settings start with the app, and then it says so.
  If something else starts, or a session is connected again, before the update is installed, nothing
  closes and it asks again, saying so. On Windows the installer cuts what agents are doing too: it is
  asked about, without saying which nor how many. Elsewhere it goes on.
- **Verified first.** The update is downloaded and its signature checked against the public
  key built into the app, together with the version it was signed for, before any session
  closes or anything is installed. A tampered update, or one signed by any other key, is
  refused with a message saying so, and the running version stays as it was.
- **Not while another copy of the app is open** with the same personal folder: the installer
  would close it, sessions and all, without asking. The app says so before it downloads anything,
  and looks again before it installs. A copy with another personal folder is not noticed.
- **While it installs** no window closes, so the app does not end with half a program written, and
  nothing new connects or starts, as it would end with the app, on Windows an agent's call
  included: each says why, and can be tried again if the update is not installed. What was under way goes on until the new version is in
  place, so a password not given, or an update that cannot be installed, cuts nothing. On Windows,
  if the installer itself does not start, the windows come back, with what quitting ends already
  closed (files open for editing, sessions in containers, the X server the app started and the
  approval of agents' calls), which the message says.
- **If it is not installed**, or its download is cut or stops for a minute, it can be tried again
  from the same notice, without downloading again what had arrived whole.
- On Windows the installer runs on its own, showing only its progress, and starts the new
  version; on macOS and with the AppImage the app is replaced in place and starts again. An
  installation from the deb or the rpm is updated with the same package, which asks for the
  administrator's password (`pkexec`). Where nothing can show a window for it, `sudo` asks for it in
  the terminal the app was started from.
- A copy built from source, or the smoke test's, has no updater and says so in Settings.

The release workflow builds every installer with `apps/desktop/src-tauri/tauri.update.conf.json`,
which gives the updater its public key and where to look, and makes each update artifact's
signature (`.sig`): the NSIS installer, each macOS app as a `.app.tar.gz`, the AppImage (and the
deb and rpm). `latest.json` names each with its signature and its address on the release, an
Apple Silicon Mac (`darwin-aarch64`) taking the Apple Silicon app and an Intel Mac
(`darwin-x86_64`) the Intel one (ADR-033); a copy installed from an earlier universal dmg
updates to its own Mac's app. It is written by `release.mjs manifest`, which refuses a
missing signature, or one made for another version. The whole check is `release.mjs update-config`: no public key, signed versions turned
off, a dangerous option or an address outside the project's releases, and the build stops.

## Signing updates

Updates use the existing Tauri updater key (decided by the owner on 2026-12-03). Keep its
private key and password in the owner's offline backup. Configure the GitHub Actions
environment `release-signing` with one deployment rule, branch `main`, and zero required
reviewers. The tag requests a release automatically. Repository tag rules can separately
restrict who may create or move version tags.

From the owner's machine, open Settings → Environments → release-signing → Environment secrets.
Set `RELEASE_UPDATE_KEY` to the entire private key file and `RELEASE_UPDATE_KEY_PASSWORD` to
its password. Once both updated workflows are on `main`, run **Update key check** on `main`.
It signs a throwaway file and verifies the signature against the public key installed clients trust.
After it passes, remove the old repository secrets `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` and any repository-accessible organization copies.
Until then, branch workflows can still request the old secrets.

The updater public key in `apps/desktop/src-tauri/tauri.update.conf.json` has minisign key id `51BCE9748007D511`. A release without its
matching environment key fails at signing.

## Nothing kept from another run

A release builds everything from nothing. CI keeps in `main` what the dependencies compile to
(`.github/workflows/caches.yml`), and nobody signs a cache: whoever read a bad one would build with
it. So `cache-mode: none` in `release.yml` and `update-key-check.yml` has GitHub give them no way to
read one, whatever a step asks for. `apps/desktop/scripts/signing-workflows.test.mjs` fails when
either loses it.

The first time that `main` gets `caches.yml`, run it by hand right after the merge: Actions, Caches,
"Run workflow", on `main`. From that moment the pushes to `dev` save no cache for Linux or Windows,
and its schedule can take four hours or more to start: until then nobody would save them.

## The installers

| System | Installer | Notes |
|---|---|---|
| Windows 10 and 11 | `SpelaionSSH_X.Y.Z_x64-setup.exe` (NSIS) | Installs per user, in `%LOCALAPPDATA%\SpelaionSSH`, with no administrator; in English or Spanish, after the system's language. Installs WebView2 if the system lacks it. |
| macOS 12 or later, Apple Silicon (M1 and later) | `SpelaionSSH_X.Y.Z_apple-silicon.dmg` | One dmg per architecture (ADR-033): "About This Mac" names an Apple M chip on these. Opening the dmg shows the license to agree to, then the app is dragged onto Applications. |
| macOS 12 or later, Intel | `SpelaionSSH_X.Y.Z_intel.dmg` | "About This Mac" names an Intel processor. The Intel app also runs on an Apple Silicon Mac, under Rosetta 2 and slower, and then updates to the Intel app: take the Apple Silicon dmg there. |
| Linux, x86-64 | `.deb` (Debian, Ubuntu), `.rpm` (Fedora, openSUSE), `.AppImage` (any) | The deb and the rpm take WebKitGTK 4.1 from the system; the AppImage carries it. Built on Ubuntu 22.04, so they run on systems as old as it. |

PERF-2 (an installer under 20 MB) is checked on every build: an installer over it fails the
release in the `budgets` job, unless the owner already knows and is deciding (see "Performance
budgets"). The AppImage is measured and shown, not held to it: it carries WebKitGTK and GTK, which
every other installer takes from the system. What keeps them small is the release profile in
the root `Cargo.toml` (SSH-185): the whole program optimized as one unit (LTO, one codegen
unit) and no symbol table. It took the universal dmg of the time from 19.9 to 15.2 MB, the
NSIS installer from 7.4 to 6.4 MB and the deb and rpm from 12.3 to 9.5 MB, at the cost of
release builds about twice as long (the longest jobs about 23 minutes). The universal dmg,
which carried the app once per architecture, grew past 20 MB again in December 2026
(20,743,794 bytes); since ADR-033 each Mac has a dmg of its own, each held to the budget.

## Performance budgets

Every release's notes end with a table of the budgets PERF-1 to PERF-8
(`docs/product-spec.md`), written by `apps/desktop/scripts/budgets.mjs` from what the
workflow measured on its runners:

| Budget | Where it is measured | Fails the release when missed |
|---|---|---|
| PERF-1, launch to a usable window | The built app, on the Windows and Linux runners: started six times over a personal folder of its own, the first not counted, each timed until its page has drawn and tells the app (`page_ready`, which writes a line on stderr only when `SPELAION_REPORT_STARTUP` is set). Linux draws on a virtual display, in software. | Yes, the median of five on each system. |
| PERF-2, installer size | Each installer; each macOS dmg on its own, the Apple Silicon one and the Intel one (ADR-033). | Yes, but the AppImage, which carries WebKitGTK. |
| PERF-3, memory of one window | The same starts, 3 s after each is usable: the app and its webview's processes, as the private working set on Windows and the proportional set size on Linux. | Yes, but on Linux it is a known miss (below): about 305 MB on a real laptop too, and whether the budget changes there is the owner's to decide (SSH-141). |
| PERF-4, memory per extra idle session | The measurement build (`scripts/measure.mjs`, SSH-181) on the Linux runner, driven through tauri-driver on a virtual display, against testing/docker's target: 40 sessions with a terminal of 120 columns, each given 9,000 lines (its 2,000 of scrollback and the core's 1 MiB of recent output full) and left idle; the memory of the app and its webview after every fifth, read as for PERF-3, and the slope over those readings, in the mean of three starts of the app. | Yes, on Linux, against 18 MB: the owner raised it from 15 MB on 2026-12-09 (SSH-239), since the runner measured 14.3 to 16.5 MB from run to run. That was the memory with ten sessions less the memory with one, up to 0.11.1. The slope (SSH-393) is steadier (ten runs of one commit: 9.1 to 9.7 MB, where the old way gave 13.7 to 17.5) and lower, because what the app takes only once is no longer shared out among the sessions: the two do not compare, and whether the budget follows is the owner's to decide. |
| PERF-5, key press to its byte | The same run: 200 real key presses (XTest on the virtual display) into a connected shell, with nothing else in the window. | No: a shared runner's timing, shown against the budget. |
| PERF-6, while a session shows 100 MB | The same run: three floods of 100 MB on screen, with the gaps between the page's frames, then 200 key presses into another session while one floods behind it. | No: a shared runner's timing, drawn in software, shown against the budget. |
| PERF-7, filtering 2,000 connections | The tree's filter in Node on the Linux runner, as its test runs it. | Yes. |
| PERF-8, input to 50 sessions | The core's input group test (`crates/spelaionssh-core/tests/groups.rs`, SSH-182), in the release profile on the Linux runner, against testing/docker's target: 50 sessions in one input group, one line typed in one member twenty times, each round's spread from the first to the last member whose view the core handed the line's echo. No window draws anything. | Yes, the median of the twenty spreads; the worst is shown beside it. |

Under the table, PERF-5 and PERF-6 again with the highlighting rules off and on (TERM-14): two
more runs of `scripts/measure.mjs`, with `--highlight off` and `--highlight on`, in the same job.
Both flood with a log's lines, so they compare with each other and not with the table's own run,
whose flood is plain lines. They are shown, not held: one that fails is shown as "not measured",
with a warning on the run, and the release goes on.

A missed budget fails the `budgets` job, after the table is in the run's summary, and nothing
is published. The exception is a miss the owner already knows about and is deciding: it is
listed in `apps/desktop/scripts/budgets-known-misses.json` with the budget, where it is missed
(a system, or an installer's kind for PERF-2), the item where the owner decides and why. The
table shows it as missed, naming the item, and the release goes on. A miss anywhere else, or
of any other budget, still fails it. When a known miss is met again the table says its line
can go; take it out then, and when the owner's decision lands. macOS is not measured: a runner has no real GPU or
display, and its figures say nothing a Mac would (PLAT-4). A runner is not the mid-range
laptop the budgets are for, nor a steady machine: the table tells a regression, not what a
person will see.

## Rehearsing

A pull request that changes the release workflow, `tauri.conf.json` or the release scripts
runs the rehearsal path; so does running the release workflow manually without inputs on any
branch (Actions → Release → Run workflow), once the workflow is on `main`. Rehearsals use
throwaway keys. The installers are built and checked as the run's artifacts for 14 days;
nothing is published, no tag is needed, and the release-signing environment secrets are not
read. The run's summary shows the installers' sizes and the notes a release would get.

## What the checks do

- **Versions**: the tag, `tauri.conf.json`, `package.json` and `Cargo.toml` agree
  (`apps/desktop/scripts/release.mjs version`).
- **Size**: each installer against PERF-2 (`release.mjs sizes`).
- **Update signatures** (SSH-175): every update artifact verifies against the public key its
  build gave the app (`release.mjs verify-artifacts`): for a tagged release, the committed
  updater key must match the key supplied by the release-signing environment or the run stops
  before anything is published.
- **Update manifest**: `latest.json` from the signatures (`release.mjs manifest`).
- **Performance budgets** (SSH-77, SSH-181): the start, the memory and the tree's filter
  measured, the memory per session, the key presses and a flood measured in the app on Linux,
  and the table of every budget written for the notes (`budgets.mjs launch`, `tree` and
  `report`, `measure.mjs --out`; see "Performance budgets").
- **Refusing a bad update** is not a job of this workflow: CI tests it on every pull request
  that changes code, in seconds and with no app built (see "What is tested, and what is not").
- **Install and start**: each installer is installed as a person would and the installed app
  is started with a personal folder of its own; it passes when the app still runs, with its
  window open, 20 seconds later.
  - Windows: a silent install (`/S`) on the runner, the window's title checked, then a silent
    uninstall that must remove the app.
  - macOS: each dmg on a runner of its own architecture (an Apple Silicon one and an Intel
    one): mounted, the app copied out of it, checked to hold only that architecture and to
    ask for macOS 12, its signature verified, and started. A runner gives no access to the
    window list, so only the process is checked.
  - Linux: each installer in a fresh container with nothing installed but a virtual display
    (`apps/desktop/scripts/start-in-container.sh`): the deb in Ubuntu 22.04 and Debian 13
    (installed by `apt`, so its dependencies are checked), the rpm in Fedora (by `dnf`), the
    AppImage in an Ubuntu with only what every desktop has (X11, Wayland, OpenGL, fonts:
    AppImage's exclude list) and no GTK or WebKitGTK. WebKitGTK's sandbox is turned off there only,
    because an unprivileged container cannot make it.

What no runner shows is a person at a real screen: the macOS app is never looked at, and no
check clicks through an installer's pages. Those are tried by hand when a release says so.

### What is tested, and what is not

The release used to install an update on each system: the app built twice (0.0.1 and 0.0.2),
the older one updating to the newer. It took over half an hour on the macOS Intel runner and
held every release, and in v0.9.0 and v0.9.1 it hung there and was cancelled; the owner dropped
it on 2026-12-09 (SSH-259). What stands in its place:

- **The app's own check, in CI.** The desktop app's tests (`src-tauri/src/update.rs`, run on
  Linux by CI's Rust job) set up the updater plugin from `tauri.update.conf.json` in a mock
  app, with no build, and give it a file the Tauri CLI signed for version 0.2.0 with a
  throwaway key (`apps/desktop/scripts/fixtures/update-probe.*`). The same check the app runs
  on every download before installing it (`Update::verify`) accepts the file as signed and
  refuses it with one byte changed, added or taken away; signed by another key; announced as
  another version than it was signed for; or with a signature that is not one. Each refusal is
  the app's `UpdateRefused`, which the person sees.
- **The release's own signatures.** Every update artifact a build makes verifies against the
  public key that build gave the app (`release.mjs verify-artifacts`, above), and `latest.json`
  refuses a missing signature or one made for another version (`release.mjs manifest`).

What is no longer tested by any run: that an installed copy finds an update, downloads it,
replaces itself and starts as the new version, on each system's installer (the NSIS installer
run by the updater, the `.app.tar.gz` unpacked over the app, the AppImage replaced). That part
is Tauri's updater plugin, not the app's code. When a release changes how the app updates (the
plugin's major version, `tauri.update.conf.json`, the installers' kinds), try one update by hand
on each system before it is published: install the previous release, then let it update.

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

The workflow is ready for both. It reads these release-signing environment secrets, only for a tag, and does
nothing while they do not exist (a warning on the run says the installers are unsigned):

| Secret | What it holds |
|---|---|
| `WINDOWS_CERTIFICATE` | The code-signing certificate and its private key, a `.pfx` file in base64 |
| `WINDOWS_CERTIFICATE_PASSWORD` | The `.pfx` file's password |
| `APPLE_CERTIFICATE` | The "Developer ID Application" certificate, a `.p12` file in base64 |
| `APPLE_CERTIFICATE_PASSWORD` | The `.p12` file's password |
| `APPLE_SIGNING_IDENTITY` | Its name, as `Developer ID Application: Name (TEAMID)` |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | For notarization: the Apple account, an app-specific password and the team's id |

Each is set with `gh secret set NAME --env release-signing -R spelaion-dev/spelaionssh` (it asks for the value; a
file goes in with `base64 -w0 file.pfx | gh secret set WINDOWS_CERTIFICATE --env release-signing -R …`).

On Windows the certificate is imported into the runner's store and Tauri signs the app and
the installer with it by thumbprint, timestamped by DigiCert. A certificate bought since June
2023 lives on a hardware token or in a cloud service and cannot be exported as a `.pfx`: then
that step is replaced by Tauri's `bundle.windows.signCommand` for that service (for example
Azure Artifact Signing), in a pull request that waits for the other owner (ADR-045). On macOS
Tauri reads the `APPLE_*` variables itself: it imports the certificate into a temporary keychain,
signs with the identity, and notarizes and staples when the account's variables are there.
