# ADR-033: One macOS dmg per architecture, each held to PERF-2

- **Status:** Accepted
- **Date:** 2026-12-09
- **Decided by the owner:** 2026-12-09, in the coordination session (SSH-229)
- **Settles:** SSH-229, the universal dmg over PERF-2's 20 MB
- **Builds on:** ADR-002 (Tauri 2 desktop shell), PERF-2 and PLAT-1 in
  `docs/product-spec.md`, `docs/releasing.md`

## Context
The release workflow built one macOS installer: a universal dmg, whose app holds the program
twice, once for Apple Silicon (`aarch64`) and once for Intel (`x86_64`), joined with `lipo`.
Every Mac downloads both and runs one.

PERF-2 says an installer is under 20 MB. The universal dmg met it for v0.2.0 (18,268,732
bytes), but the program has grown since: the rehearsal of PR #232 (run 48224516950) made it
20,743,794 bytes (19.78 MiB), over the budget. The NSIS installer was 7.7 MB and the deb 10.2
MB, each carrying the program once. The miss was recorded in
`apps/desktop/scripts/budgets-known-misses.json` so that the release could go on while the
owner decided.

The release profile already does what costs nothing at run time (SSH-185): LTO, one codegen
unit and no symbol table.

## Options
1. **One dmg per architecture.** Two installers, an Apple Silicon one and an Intel one, each
   carrying the program once: about half the universal dmg's program, so well under the
   budget, which stays as written. The person has to pick the right one; the updater, which
   asks for its own architecture (`darwin-aarch64`, `darwin-x86_64`), takes each to its own
   update.
2. **A smaller program** (`opt-level = "s"`, `panic = "abort"`). It keeps one download, but
   trades speed for size, has to be measured against PERF-4 to PERF-6 first, and buys a few
   releases at most before the universal app grows past 20 MB again: it carries every byte
   twice.
3. **PERF-2 per architecture.** The spec says the universal dmg is held to twice the budget.
   Nothing to build, but each Mac keeps downloading a program it never runs, and the budget
   stops meaning what a person downloads.

## Decision
**Option 1.** The release ships two macOS installers instead of the universal dmg:

- **`SpelaionSSH_X.Y.Z_apple-silicon.dmg`**, the app built for `aarch64-apple-darwin`, and
  **`SpelaionSSH_X.Y.Z_intel.dmg`**, the app built for `x86_64-apple-darwin`. The names say
  which Mac each is for in the words a person knows from "About This Mac", not the
  architectures' names.
- **Each dmg is held to PERF-2's 20 MB** on its own, like every other installer. Neither is
  exempt, and the known miss of the universal dmg goes.
- **Each is built and checked on a Mac of its own architecture** (a GitHub runner): it
  mounts, holds an app of that architecture only, asks for macOS 12 (PLAT-1), and starts.
- **Updates follow the architecture.** Each build gets its own update artifact
  (`SpelaionSSH_X.Y.Z_apple-silicon.app.tar.gz`, `SpelaionSSH_X.Y.Z_intel.app.tar.gz`) with
  its signature, and `latest.json` points `darwin-aarch64` at the first and `darwin-x86_64`
  at the second. A copy installed from an earlier universal dmg updates to its own
  architecture's app.
- The release's page and `docs/releasing.md` say which dmg is for which Mac.

## Consequences
- Each Mac downloads only the program it runs, about half the universal dmg's size, and
  PERF-2 keeps meaning what a person downloads.
- A person with an Apple Silicon Mac who takes the Intel dmg gets an app that runs under
  Rosetta 2, slower, and that updates to the Intel app. The names, the release's page and the
  guide are how this is avoided; the app does not detect it.
- Two macOS builds instead of one in each release, on two runners. GitHub's Intel Mac
  runners are fewer, slower and on their way out as Apple leaves Intel.
- The universal build's `lipo` step is gone, and with it the check that the app holds both
  architectures; each build is checked to hold only its own.

## Revisit if
- GitHub stops offering Intel runners, or Apple's macOS stops running on Intel Macs: then
  the Intel dmg is cross-built on an Apple Silicon runner and only started under Rosetta, or
  dropped with its own ADR.
- The installers are signed and notarized (an Apple Developer account) and a single
  download becomes worth more than PERF-2: a universal dmg would need option 2 or 3.
