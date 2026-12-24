# SpelaionSSH — rules for agents

An open-source (Apache-2.0) desktop manager of SSH and Telnet connections for teams, with an
MCP server. **All the code is written by an agent and nobody reviews it line by line**: the
compiler, the tests and CI are the only reviewer. Write accordingly.

## Before touching anything
- Read `docs/architecture.md` and `docs/contracts.md`. Use `docs/adr/README.md` to find and
  read the decisions governing the affected behavior. ADRs rule: if a change contradicts them,
  do not make it; propose a new ADR that supersedes the old one, and stop that part until the
  owner has accepted it.
- What the product must do is `docs/product-spec.md`, as numbered requirements (`TERM-3`). A
  work item names the ones it builds.
- Current state: the "Status" of `README.md`, and the Plane modules. This file does not
  repeat it, so it cannot go stale.
- Everything in the repository is in English: code, comments, docs, tests and commit
  messages. The interface's texts are in English and Spanish, both, from the first screen.

## Working in a component
Before editing, read the component's file in `docs/agent-map/`: what it owns, the contracts it
keeps, the tests it needs, and what the experiments found that its code must take into
account. Keep new component-specific guidance in those files, not here.

The SSH transport and the files the Spelaion products share (profiles, types, variables, secret
references, the keychain) are not in this repository: they are `spelaion-common`'s, taken by one
version tag (ADR-043). A change to them is a pull request and a version there, then a pull request
here that takes it. `docs/agent-map/transport.md` says how, and how to try one before it has a
version.

## Branches
Several agents work at the same time: nobody pushes to `dev` or `main`.
- The repository is public: `spelaion-dev/spelaionssh`. `dev` and `main` change only through
  pull requests. Pull requests target `dev`; `main` receives releases from `dev`.
- **One task, one short branch**, named after who works on it and what
  (`claude/ssh-17-session-manager`), from an up-to-date `dev`. Never work on someone else's
  branch.
- **Fetch before starting and before pushing** (`git fetch` and rebase on `origin/dev`):
  someone else may have merged in the meantime. Never force-push a branch someone else uses,
  and never rewrite `dev` or `main`.
- **Sign off every commit** (`git commit -s`): the `Signed-off-by` line certifies the
  Developer Certificate of Origin. Commit with the repository's own identity; do not change it.
- **Commit subjects go into the release notes as they are**: write them to be read there, and
  keep the work item's identifier out of them. It goes in the pull request's description.
- **Merging.** Once the checks below pass and the pull request agrees with these rules, its
  author merges it into `dev` with a rebase (through `dev`'s merge queue), and GitHub deletes
  the branch. CI (`.github/workflows/ci.yml`) runs the checks on Windows and Linux for every
  pull request, and on macOS too for each push to `dev` and `main` and for a release; its last
  job, "CI passed", is the one branch protection requires. The pull request says which
  checks ran and where, and what CI cannot run.
- **Never merge with `--admin`** or otherwise bypass branch protection: today the agents use
  the owner's account, so GitHub would let them (`.github/branch-protection/README.md`).
- **What waits for the other owner (ADR-045).** A pull request waits for the approval of an
  owner who is not its author when it touches `docs/adr/` or a security file: host keys,
  secrets and their redaction, the trust of team folders, agent access and the MCP server,
  updates, CI. `.github/CODEOWNERS` is the list, and GitHub asks its owners for the review.
  When in doubt, ask for it by hand and wait.
- To release, a pull request `dev` → `main`, merged with a merge commit; nothing else goes
  into `dev` until it is tagged.

## Work tracking
The tracker is **Plane**: workspace `spelaion`, project `spelaionssh`, identifier `SSH`
(agents reach it through the `plane` MCP server). GitHub issues are for reports from people
outside the team.
- Each release is a Plane module. Labels give the type, the area and the size (S / M / L);
  `adr-needed` marks a decision.
- States: Backlog; **Todo** (ready: everything it needs is done); In Progress; In Review (its
  pull request is open); Done; Cancelled (with a comment saying why).
- **Before starting:** take an item from Todo, assign it to yourself and move it to In
  Progress, so two agents do not change the same thing. Read its description: its
  "Constraints" and "Done when" are part of the task.
- **"Needs: SSH-n"**, the last line of a description, lists the items that must be done
  first. This Plane has no relations between items through its API: that line is the
  dependency. When an item is done, move to Todo the ones that needed only it.
- **Opening the pull request:** move the item to In Review, and write its identifier and a
  link to the pull request in each other.
- **Merged:** move the item to Done. Dropped: Cancelled, with why.
- Work found along the way becomes a new item in Backlog, not part of the current pull
  request.
- "Decide: …" items end in an ADR. ADRs live in `docs/adr/`, never only in Plane.
- If the `plane` server is not connected, say so, do the work, and leave the items' states
  for whoever can reach it. Never guess what an item says.

## Non-negotiable rules
- **The core does not depend on Tauri.** The app, the CLI and the MCP server are thin
  adapters. Crates depend on each other only as `docs/contracts.md` says.
- **All security lives in the core or below it**: host keys, secrets, the trust of team
  folders, agent access and the audit. Never in React or in a Tauri command.
- **Secrets are never written** to logs, config files, the session log, audit entries,
  events, error messages or MCP results. A secret is a `Secret`: it prints as `***` and
  cannot be serialized.
- **A changed SSH host key is a blocking error**, never a warning accepted with one click.
- **Nothing reconnects on its own, and nothing the person typed or ran is ever sent again.**
- **Nothing of a team folder is used until it is trusted and unchanged.** A file of a
  repository can never choose a program to run, nor turn agent access on.
- **Files shared with SpelaionDB keep its format** (network profiles, `user.toml`,
  `known_hosts`, the environment types): never add a field to one, and keep what you do not
  read when you edit one. SpelaionDB refuses a field it does not know.
- **Agents get nothing by default.** Every call of an agent is audited before its result is
  returned, and an agent's input is never repeated to an input group.
- **No external SSH or file-transfer program.** `docker`, `podman` and `kubectl` are the
  exceptions of ADR-015, run from a list of arguments, never a shell line. A name (a
  container, a pod, a host) never becomes part of a command line. A command sent to a server
  over SSH has no list of arguments: it is built only as ADR-022 says.

## Rust style
- Concurrency with actors: tokio tasks that communicate through channels with owned data.
  Do not hold `Mutex` guards across `.await`.
- No lifetimes in public APIs; use owned types (`String`, `Arc<…>`).
- No `unsafe`: the workspace forbids it.
- Errors with `thiserror` in libraries and `anyhow` only in binaries. A message names what
  failed in the person's terms (the hop counted from 1, the file and its line).
- Exhaustive `match` over our own enums: no `_ =>` that hides new variants.
- A lifecycle is one enum owned by the core, with its transitions in one place: no flags or
  `Option`s that together mean a state, no status as text.

## Frontend style
- React + strict TypeScript. Types that cross from Rust are generated, not handwritten.
- A session's output never goes into React state: it goes from the core to the terminal.
- A state the core has is read as its generated type, never rebuilt from events or flags; one
  that exists only in the page is a discriminated union whose `switch` ends in a `never`
  check.
- Read `docs/ui-guidelines.md` before any UI change (it arrives with the app's shell): its
  tokens, never literal colors, sizes, radii or shadows; its components; its shortcut map.
- No text written in a component: every text has a key in English and Spanish, and the build
  fails when one is missing.

## Before calling something done
- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`.
- `cargo test --workspace`. Tests against real servers run in Docker (`testing/docker`, with
  its README). Without their variables they are skipped, and that does **not** count as
  tested.
- `cargo deny check` if dependencies change (`deny.toml`), and `npm audit --omit=dev` in
  `apps/desktop` if its packages change.
- If the desktop app changes: its build with no type errors and, if the UI changes, the
  smoke test (`npm run smoke:build` and `npm run smoke` in `apps/desktop`; CI runs it on Windows
  and Linux).
- A change to a security barrier (host keys, trust, agent access, redaction) has tests that
  try to get around it.
- If something could not be tested, say so explicitly in the pull request. Checks that do not
  exist yet are named as missing, not skipped in silence.

## What can be tested, and where
- **Tests never take the focus or show a window on the computer they run on**: its owner uses it
  meanwhile. Whatever starts the app for a test takes its environment from
  `apps/desktop/smoke/offscreen.mjs`, no step depends on the window being on the screen or in
  front, and a program a test starts opens no window or console. `SMOKE_SHOW_WINDOW=1` shows the
  windows, to watch a run. Never run `scripts/measure.mjs --take-focus` or `scripts/budgets.mjs
  launch --show-window` on the owner's computer unless they ask.
- Windows 11 is the main machine, with Docker and WSL (Ubuntu).
- Linux: a first look in WSL; definitive measurements and passes by hand are the owner's, on
  a real Linux machine. Leave the script and its steps ready for them.
- macOS: there is no Mac. It is built and tested only on GitHub's runners, and what a runner
  cannot show (a real GPU and display, key presses, trustworthy timing) is not tested: say so.

## Development environment
- Several sessions build at once: give each worktree its own target
  (`CARGO_TARGET_DIR=<worktree>/target`) and delete it when the item is done.
- Test servers: use the shared environment `testing` as it is, or bring up one of your own
  with `scripts/testenv.ps1` and bring it down with `-Purge` when the item is done
  (`testing/docker/README.md`, "Several environments at once"). Never `docker compose up` a
  project another session uses: it recreates its servers, with other keys, under its tests.
- Experiments live under `spikes/`, each with its own Cargo workspace, outside the root's.
  They are throwaway code: nothing in the product depends on one.
