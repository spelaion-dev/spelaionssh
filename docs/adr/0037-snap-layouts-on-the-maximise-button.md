# ADR-037: Windows 11's snap layouts on the title bar's maximise button wait for Tauri or WebView2

- **Status:** Accepted
- **Date:** 2026-12-20
- **Accepted by the owner:** 2026-12-20, in chat, relayed by the coordinator. Asked whether to
  accept this as proposed or take another option, such as pressing Win+Z on hover, the owner
  answered "Lo que recomiendes" ("whatever you recommend"). The recommendation was to accept
  it as proposed.
- **Settles:** SSH-237
- **Builds on:** ADR-001 (`unsafe` is forbidden in the workspace), ADR-002 (Tauri 2 shell),
  ADR-016 (CI as the reviewer), ADR-032 (which dependencies with `unsafe` of their own are
  admissible)
- **Changes:** only `docs/agent-map/desktop-and-terminal.md`, whose "(SSH-237)" after the
  missing flyout becomes "(ADR-037)".

## Context
On Windows 11, hovering a window's maximise button opens the snap layouts flyout. SpelaionSSH
draws its own title bar (SSH-235): the window has no system decorations, and minimise,
maximise and close are buttons of the page. So the flyout does not appear. Win+Z and dragging
the window to a screen edge still snap it.

**What Windows needs.** Windows shows the flyout for a window whose `WM_NCHITTEST` answers
`HTMAXBUTTON` over its maximise button (Microsoft Learn, "Support snap layouts for desktop apps
on Windows 11").

**Why the app cannot answer it today.** The page fills the window. Its WebView2 child window,
not Tauri's window, receives the hit tests over the page, so subclassing the top-level window
does not see them. Every way to answer `HTMAXBUTTON` therefore needs one of these:
- a native window of our own over the button;
- a hook into WebView2's hit testing.

Both are Win32 or COM calls, which are `unsafe` in Rust.

**What Tauri 2.13 offers: nothing for this.** Checked on 2026-12-20 in the sources of the
versions in `Cargo.lock` (Tauri 2.13.0, `tauri-runtime-wry` 2.13.0, `tao` 0.38.0, `wry`
0.58.2; the last two are also the newest), and in the release notes of the newest Tauri
(2.13.1, `tauri-runtime-wry` 2.14.0), which add nothing for it.
- **No snap-layout or `HTMAXBUTTON` option.** Tauri's own subclass for undecorated windows
  (`undecorated_resizing.rs`) answers only the resize borders.
- **`tao`'s `with_msg_hook`** cannot do it:
  - it sees only messages posted to the event loop's queue, and `WM_NCHITTEST` is sent to
    the window procedure, never queued;
  - it hands the message over as a raw pointer, which only `unsafe` code can read;
  - Tauri uses the hook itself, for its menus' accelerators, and does not expose it.
- **`with_webview`** gives the raw WebView2 controller, whose COM methods are `unsafe`.
- **Tauri's issue #4531** ("Snap layouts support on Windows when using frameless windows",
  2022) is open and labelled "status: upstream". Its maintainer wrote in 2024 that it will not
  be built for Tauri 2 while WebView2 blocks it.
- **The one attempt upstream** (`tao` PR #790 and Tauri PR #7683, 2023) closed without
  merging.

**What WebView2 offers: only to a host Tauri does not use.**
- WebView2 has non-client regions:
  - `IsNonClientRegionSupportEnabled`, which `wry` turns on, so `app-region: drag` works;
  - and kinds that include `Maximize`.
- Its hit-testing API, `GetNonClientRegionAtPoint` (`ICoreWebView2CompositionController4`,
  SDK 1.0.2420.47), exists only for composition hosting.
- `wry` hosts WebView2 in windowed mode (`ICoreWebView2Controller`), which has no such API.

**What third-party crates offer.** Three Tauri 2 plugins claim snap layouts on a custom
button:
- **`tauri-plugin-snap-layout` 1.0.9** (2026-06-14, MIT):
  - It has one maintainer and six stars.
  - It uses `windows-sys` 0.61 and about three `unsafe` sites of its own.
  - It lays a transparent native child window over the button, which answers `HTMAXBUTTON`.
  - That window takes the button's mouse input: it maximises and restores natively, so the
    page's button never gets the click, its hover or its tooltip.
  - It injects a script into every page, to measure the button, and needs a capability.
- **`tauri-plugin-frame` 1.1.8** (2026-05-17, MIT):
  - It uses the same overlay, placed from sizes given in Rust instead of the page's layout.
  - It has about thirteen `unsafe` sites.
  - Its repository link answers 404.
- **`tauri-plugin-decorum` 1.1.1** (2024-09-22, MIT):
  - It does not answer `HTMAXBUTTON` at all: after 620 ms of hover it presses Win+Z (and Alt)
    through `enigo`.
  - Its README says it is in maintenance mode, and its last docs.rs build failed.

**The rule that applies (ADR-032, as ADR-030).**
- The workspace's own code has no `unsafe`.
- Tauri and its official plugins are admitted.
- A crate added for one feature, whose work is to call the system's `unsafe` APIs for it,
  counts as `unsafe` code of the project and needs an ADR allowing it.

The two overlay plugins are such crates.

## Options
1. **A small crate of our own, the one place `unsafe` is allowed.** It would hold a child
   window over the button that answers `HTMAXBUTTON`, placed from the page's reported
   rectangle and DPI. It is the first `unsafe` code in a project nobody reviews line by line.
   It also changes what the mouse reaches, which only a person on Windows 11 can check.
2. **`tauri-plugin-snap-layout`.**
   - Its `unsafe` is someone else's and unreviewed, under one maintainer.
   - Its script runs in a page that holds the app's commands.
   - Its overlay takes the button's mouse input away from the page.
   - It needs the ADR option 1 would need, with less control.
3. **Pressing Win+Z on hover**, as `tauri-plugin-decorum` does, with `enigo`.
   - It needs no `unsafe` in our code.
   - The shipped app would synthesise system-wide key presses from a hover. They go to
     whatever has the focus when they land.
   - It also needs a key-press crate in the release build: today `enigo` is only in the
     measurement build.
4. **Wait for Tauri or WebView2.**
   - Tauri may expose a hit-test answer for undecorated windows (issue #4531).
   - `wry` may move to composition hosting.
   - WebView2 may give windowed hosting the non-client region API.
   - Until then there is no flyout, and Win+Z and edge snapping still work.

## Decision
- **Option 4.** SpelaionSSH does not show the snap layouts flyout on its title bar's maximise
  button until Tauri, `tao`, `wry` or WebView2 offers a way that needs no `unsafe` code of the
  project.
- **No `unsafe` for it**, under ADR-032's rule:
  - none in the workspace;
  - no crate added to call the system's `unsafe` APIs for it (`tauri-plugin-snap-layout`,
    `tauri-plugin-frame`).
- **No synthesised key presses** (option 3): the app never presses keys for the person.
- The maximise button stays the page's own button. Its click, keyboard and screen-reader
  behaviour are those of SSH-235, unchanged.

## Consequences
- On Windows 11 the maximise button opens no flyout. The person snaps with Win+Z, by dragging
  the window to a screen edge, or with the title bar's double click to maximise.
- Windows 10, Linux and macOS are not affected: Windows 10 and Linux have no snap layouts
  flyout, and macOS keeps its own traffic lights.
- Nothing is built for SSH-237 now. It stays in the Backlog, needing an upstream API
  (tauri-apps/tauri#4531).
- The project keeps a single rule about `unsafe`, worded alike in ADR-030, ADR-032 and here.

## Revisit if
- Tauri, `tao` or `wry` adds a snap-layout option or a safe hit-test answer for undecorated
  windows (Tauri issue #4531).
- `wry` hosts WebView2 through composition, or WebView2's windowed hosting gains
  `GetNonClientRegionAtPoint` or reports `app-region` maximise regions to the host.
- An official Tauri plugin (`tauri-apps`) offers snap layouts.
- The owner accepts `unsafe` code for native window behaviour, in an ADR that would also cover
  ADR-032's system lists.

## What the owner decided
- **Option 4, as proposed** (2026-12-20): no plugin, no `unsafe` code, no synthesised Win+Z.
