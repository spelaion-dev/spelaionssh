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

The workflow then builds the installers on Windows, macOS and Linux, checks that each one
installs and starts on a clean system, and attaches them to the tag's GitHub release:

- If a release for the tag already exists (made by hand, with its notes), the installers are
  added to it, and its notes and its state (draft, pre-release) are kept.
- Otherwise it makes one: titled "SpelaionSSH 0.2.0", its notes being the annotated tag's
  message followed by the subject of every commit since the previous tag (commit subjects go
  into the release notes as they are, `AGENTS.md`). A version with a suffix (`0.2.0-rc.1`) is
  marked as a pre-release; any other is published as the latest release.

A failed build, size check, start check or update test publishes nothing: the release is made,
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
  first how many sessions are live: installing closes every session, and nothing reconnects
  or is sent again afterwards (the app always starts with no sessions).
- **Verified first.** The update is downloaded and its signature checked against the public
  key built into the app, together with the version it was signed for, before any session
  closes or anything is installed. A tampered update, or one signed by any other key, is
  refused with a message saying so, and the running version stays as it was.
- On Windows the installer runs on its own, showing only its progress, and starts the new
  version; on macOS and with the AppImage the app is replaced in place and starts again. An
  installation from the deb or the rpm is updated with the same package, which asks for the
  administrator's password (`pkexec`).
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

Updates are signed with Tauri's own update key (decided by the owner on 2026-12-03). The owner
makes it and keeps it; no agent ever sees the private key or its password. Once, from
`apps/desktop` on the owner's machine:

1. Make the key pair, with a password:
   `npm run tauri signer generate -- -w ~/.tauri/spelaionssh-update.key`
   It writes `spelaionssh-update.key` (private) and `spelaionssh-update.key.pub` (public).
2. Configure the GitHub Actions environment `release-signing` before adding secrets. Under
   **Selected branches and tags**, allow the branch `main` and tags matching `v*`. Restrict
   creation and updates of those tags to release maintainers through a repository ruleset.
   Require owner review of deployments, verify the release commit is on main before approval,
   and disable administrator bypass. Keep the rehearsal environment empty.
   From the owner's offline copy, set `RELEASE_UPDATE_KEY` and `RELEASE_UPDATE_KEY_PASSWORD`
   using `gh secret set NAME --env release-signing -R spelaion-dev/spelaionssh`. Supply the
   private key on standard input and enter the password at the prompt. Remove the old
   repository secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
   and any repository-accessible organization copies. Existing repository secrets remain
   accessible to branch workflows until the owner removes them.
3. Put the public key, the contents of `spelaionssh-update.key.pub` as one line, in
   `apps/desktop/src-tauri/tauri.update.conf.json`, as `plugins.updater.pubkey`, through a pull
   request (it waits for the owner: `.github/CODEOWNERS`). Or give it to an agent to do so.
4. On `main`, dispatch **Update key check** and approve its deployment after verifying the
   ref. It signs a throwaway file and checks the signature against the committed public key.
5. Keep a copy of the private key and its password offline. Without them no further update
   can be signed, and every installed copy has to be reinstalled by hand to take a new key.

The committed updater public key has minisign key id `51BCE9748007D511`. A release
without its matching environment key fails at signing. Rehearsals use a throwaway key.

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
| PERF-4, memory per extra idle session | The measurement build (`scripts/measure.mjs`, SSH-181) on the Linux runner, driven through tauri-driver on a virtual display, against testing/docker's target: ten sessions with a terminal of 120 columns, each given 9,000 lines (its 2,000 of scrollback and the core's 1 MiB of recent output full) and left idle; the memory of the app and its webview with one and with all, as for PERF-3. | Yes, on Linux. |
| PERF-5, key press to its byte | The same run: 200 real key presses (XTest on the virtual display) into a connected shell, with nothing else in the window. | No: a shared runner's timing, shown against the budget. |
| PERF-6, while a session shows 100 MB | The same run: three floods of 100 MB on screen, with the gaps between the page's frames, then 200 key presses into another session while one floods behind it. | No: a shared runner's timing, drawn in software, shown against the budget. |
| PERF-7, filtering 2,000 connections | The tree's filter in Node on the Linux runner, as its test runs it. | Yes. |
| PERF-8, input to 50 sessions | The core's input group test (`crates/spelaionssh-core/tests/groups.rs`, SSH-182), in the release profile on the Linux runner, against testing/docker's target: 50 sessions in one input group, one line typed in one member twenty times, each round's spread from the first to the last member whose view the core handed the line's echo. No window draws anything. | Yes, the median of the twenty spreads; the worst is shown beside it. |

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
runs the whole workflow but its last job; so does running it by hand on any branch (Actions →
Release → Run workflow), once the workflow is on `main`. The installers are built and checked
and kept as the run's artifacts for 14 days; nothing is published, no tag is needed and no
secret is read. The run's summary shows the installers' sizes and the notes a release would get.

## What the checks do

- **Versions**: the tag, `tauri.conf.json`, `package.json` and `Cargo.toml` agree
  (`apps/desktop/scripts/release.mjs version`).
- **Size**: each installer against PERF-2 (`release.mjs sizes`).
- **Update signatures** (SSH-175): every update artifact verifies against the public key its
  build gave the app (`release.mjs verify-artifacts`): for a tag the committed one, so a secret
  that is not the key the app trusts stops the run before anything is published.
- **Update manifest**: `latest.json` from the signatures (`release.mjs manifest`).
- **Performance budgets** (SSH-77, SSH-181): the start, the memory and the tree's filter
  measured, the memory per session, the key presses and a flood measured in the app on Linux,
  and the table of every budget written for the notes (`budgets.mjs launch`, `tree` and
  `report`, `measure.mjs --out`; see "Performance budgets").
- **Update test** (`apps/desktop/scripts/update-e2e.mjs`), on each system: two throwaway keys
  made by the test, the app built as 0.0.1 and 0.0.2 with `--features update-test` (a build that
  checks and installs at start, never released), and a manifest served from 127.0.0.1. With
  0.0.1 installed, an update with one byte changed is refused, the same update signed by the
  other key is refused, and the update as built installs 0.0.2, which starts by itself. macOS
  runs it twice, on an Apple Silicon and an Intel runner, each with its own architecture's app.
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
Azure Artifact Signing), in a pull request that waits for the owner. On macOS Tauri reads the
`APPLE_*` variables itself: it imports the certificate into a temporary keychain, signs with
the identity, and notarizes and staples when the account's variables are there.
