# ADR-032: The pinned and recent servers in the system's own lists wait for a signed identity on Windows and an API on macOS; no `unsafe` in the workspace for them

- **Status:** Accepted
- **Date:** 2026-12-09
- **Accepted by the owner:** 2026-12-09, in chat
- **Settles:** SSH-205, the part of CONN-9 that SSH-137 left out ("in the system's own lists
  where it has them")
- **Builds on:** ADR-001 (`unsafe` is forbidden in the workspace), ADR-002 (Tauri 2 shell),
  ADR-013 (recents in local storage), ADR-014 (a team folder's server is reviewed before use),
  ADR-016 (CI as the reviewer)

## Context
SSH-137 put the pinned and recent servers at the top of the side panel, in the palette and in
a Servers menu. CONN-9 also asks for them "in the system's own lists where it has them": the
Windows taskbar's jump list and the macOS dock's menu. Neither can be built within today's
rules.

**Windows jump list.**
- An unpackaged app, which ours is (MSI and NSIS installers, ADR-002), builds a jump list
  through COM's `ICustomDestinationList`. In the `windows` crate, calls to COM interfaces are
  `unsafe`, and the workspace forbids `unsafe` (ADR-001, `unsafe_code = "forbid"`).
- WinRT's `Windows.UI.StartScreen.JumpList` is safe to call from the `windows` crate, but
  Microsoft supports it only for an app with package identity:
  - either a full MSIX package;
  - or a *package with external location* (a "sparse" package): a small identity package,
    holding only a manifest, registered next to the installed app with
    `PackageManager.AddPackageByUriAsync` (Windows 10 2004 and later).
- Either way the package must be signed with a certificate the machine trusts: "a
  production certificate ... will be required to register the package on end user
  computers" (Microsoft Learn, "Grant package identity by packaging with external
  location"). The project has no code-signing certificate yet: the installers are unsigned,
  by the owner's decision of 2026-12-03 (`docs/releasing.md`).
- Unsigned packages exist only from Windows 11, installed with `-AllowUnsigned`, with a
  special OID in the publisher's name, for all users (so as an administrator) when the
  package has executable content, and Microsoft says not to use them to distribute an app
  widely (Microsoft Learn, "Create an unsigned MSIX package"). Neither page says whether a
  package with external location may be unsigned. This ADR did not try it, and assumes it
  cannot be relied on: Windows 10 has no such option at all.
- The app's own executable changes too, not only the installers: it gets its identity from
  an `msix` element (`urn:schemas-microsoft-com:msix.v1`) in its application manifest, whose
  `publisher`, `packageName` and `applicationId` match the identity package's manifest.
- Tauri's bundler builds MSI and NSIS installers, not MSIX. Moving to MSIX would change
  installation and updates, not only the jump list.
- Neither Tauri nor its official plugins offer a jump list. The one crate found,
  `jumplist_win` 0.0.4 (32 downloads), is little used, has had no review, and exists only to
  wrap the same `unsafe` COM calls.

**macOS dock menu.**
- The dock's menu comes from `applicationDockMenu:` of the app's delegate.
- Neither Tauri nor `tao` exposes it: they offer the dock's visibility and the "reopen" event,
  not a menu. Building it needs `objc2` calls, which are `unsafe`.

**Either one needs a running app that can take an entry.**
- An entry starts the program again with arguments.
- The running app must take them: Tauri's official `tauri-plugin-single-instance` hands a
  second start's arguments to the first instance, which would be a new dependency.
- The entry must then open the server through the page's own path, so that a team folder's
  changed server still shows its review first (ADR-014).

**Linux has no such list to fill.** A `.desktop` file's actions (Desktop Entry
Specification 1.5, "Additional application actions") are what the installed file declares;
the specification gives a running app no way to change them, and a dynamic list that one
dock or another offers is that desktop's own. "Where it has them" in CONN-9 means Windows and
macOS.

Nobody reviews this code line by line (ADR-016). `unsafe` code would be reviewed only by its
tests, which cannot show memory safety.

**Which dependencies with `unsafe` of their own are admissible.** The same rule as ADR-030
(SSH-208): the workspace's own code has no `unsafe` (ADR-001). Tauri and its official plugins
(`tauri-apps`), which the app is built on and `cargo deny` checks, are admitted, though they
use `unsafe` inside; `tauri-plugin-single-instance`, whose Windows part has `unsafe` blocks,
is one of them. A crate added for one feature, whose work is to call the system's `unsafe`
APIs for it, counts as `unsafe` code of the project: it needs an ADR allowing it.
`jumplist_win` is such a crate. The `windows` crate, through which option 3 makes safe WinRT
calls, is not: it is Microsoft's bindings for the whole Windows API, already in the build
through Tauri, and the calls this ADR needs from it are safe.

## Options
1. **A small crate of our own, the one place `unsafe` is allowed**, for COM on Windows and
   `objc2` on macOS. It works on today's unsigned installers. It is also the first `unsafe`
   code in a project with no human reviewer, kept on two systems (and macOS has no machine to
   try it on).
2. **A third-party crate** (`jumplist_win`, or a future one). Its `unsafe` is someone else's,
   unreviewed. It covers Windows only.
3. **Package identity on Windows, through WinRT, with no `unsafe`.**
   - A package with external location, registered by the installer.
   - It is safe Rust and keeps the MSI and NSIS installers and the updater.
   - It needs a code-signing certificate and a registration step in the installer.
   - macOS still has no way to do it.
4. **Not building the system lists**, and dropping that part of CONN-9.

## Decision
- **No `unsafe` for the system lists**, under the rule above: none in the workspace
  (ADR-001 stands), and no crate added to call the system's `unsafe` APIs for them
  (`jumplist_win`, or one wrapping `objc2` for the dock), which would need an ADR allowing
  it. Tauri and its official plugins are admitted.
- **Windows: option 3, once the project has a code-signing certificate.**
  - Then: a package with external location (an identity package with only a manifest), signed
    with the same certificate as the installers and registered by the installer, and the
    `msix` element in the app's own manifest that gives it that identity.
  - The jump list is built through WinRT's `JumpList`, in safe Rust, from the same pinned and
    recent lists the side panel shows (SSH-137).
  - Until the certificate exists, there is no jump list.
- **macOS: when Tauri or `tao` offers a dock menu API.** Until then, there is no dock menu. If
  the owner later wants it sooner, that takes an ADR allowing `unsafe` for it, which this one
  does not.
- **How an entry opens a server, when either is built:**
  - The entry starts the app with a list of arguments: a fixed flag, plus the server's key as
    one argument. It is never a shell line.
  - `tauri-plugin-single-instance` (an official Tauri plugin, checked by `cargo deny` like any
    dependency) hands those arguments to the running app.
  - The app looks the key up among the known servers. An unknown key, or anything else,
    opens nothing.
  - A known server opens through the page's path (`openServer`), so a team folder's changed
    server shows its review first.
  - A key never chooses a program to run.
- **The setting comes with it.** The first item that builds a system list also adds a setting
  of the person's own (in their settings, `ssh/settings.toml`; never a file shared with
  SpelaionDB, never a team folder) that keeps the
  recent servers out of the system's lists. Pinned ones are always in it, since the person
  chose them. A team folder's file can never put a server there.
- **CONN-9's words stay, with a note.** The side panel, the palette and the Servers menu meet
  it now. A note under CONN-9 in `docs/product-spec.md` says that the system's own lists wait
  on this ADR's conditions and that Linux has none, so the requirement reads neither as built
  nor as open work.
- **Linux gets no system list** from this ADR (above).

## Consequences
- No jump list and no dock menu in the next releases, unless a code-signing certificate
  arrives.
- The Windows work, when it comes, is one item:
  - the identity package's manifest, and the `msix` element in the app's own manifest;
  - its registration in both installers (and its removal on uninstall);
  - the WinRT calls;
  - the single-instance plugin;
  - the setting;
  - and a smoke check where a runner allows it.
- The project keeps a single rule about `unsafe`, worded alike here and in ADR-030, with no
  exceptions to review.
- When the owner accepts this ADR, `docs/agent-map/desktop-and-terminal.md`'s "ADR-032
  (proposed)" changes with its status.

## Revisit if
- The owner wants the system lists before a certificate exists, and accepts `unsafe` code for
  them (an ADR allowing option 1 under strict limits).
- Tauri, `tao` or an official Tauri plugin adds a jump list or a dock menu.
- An unsigned package with external location turns out to register on ordinary machines.
- The project moves to MSIX for other reasons.
