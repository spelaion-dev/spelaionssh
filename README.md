# SpelaionSSH

A desktop manager of SSH and Telnet connections for Windows, Linux and macOS, made for teams:
the servers, folders and bastions are files a team shares through git, and what differs per
person, a user name or a password, stays with each person. Sessions open in tabs, panes and
several windows, one line can be typed into many of them at once, files move through a
built-in explorer, and an MCP server lets an AI agent use the connections the user allows.

Part of the [Spelaion](https://spelaion.dev) family, with
[SpelaionDB](https://github.com/spelaion-dev/spelaiondb).

## Status

**v0.10: a release candidate for 1.0, for using every day.** It has installers for Windows,
macOS (one dmg for Apple Silicon, one for Intel) and Linux, not yet signed by the operating
systems ([`docs/releasing.md`](docs/releasing.md) says what you will see), and updates itself
from signed GitHub releases when you choose to. What v0.9 adds to v0.2:

- Files: a transfers panel with a queue, downloads of a file or a folder from the explorer,
  this computer's files beside a server's with drag and drop between them, files dropped on a
  terminal uploaded to its shell's directory, the explorer following the terminal's directory,
  and a server's file edited in a program you choose, uploaded on each save.
- Many servers at once: input groups (what is typed in one session is repeated to every
  member, never a terminal's answers), a folder opened as tabs or as a grid in one group,
  several servers chosen in the tree, a command bar that sends a line to the sessions you tick,
  snippets, login commands, and a command run on several servers with each one's result.
- Containers and Kubernetes: a server's containers and this machine's own beside the session,
  their shells, logs and files; a container saved as a connection; your clusters' pods, their
  shells, logs, files and port forwards, a whole workload in one input group, and clusters
  shared in team folders, each person with their own context. `docker`, `podman` and `kubectl`
  run from a list of arguments, and a name from a team folder never becomes part of a command.
- The window: its own title bar with the Servers menu, the search and New connection; pinned
  and recent servers; port forwards started from the window and started with a server's
  sessions; a shell of this computer in a tab or a pane; Remote Desktop, VNC or a browser
  opened from a server; import from PuTTY's saved sessions and WinSSHTerm's connections, with
  what was left out in a report; every message in English and Spanish; and the keyboard alone
  moves between the window's regions.
- Security: every post-quantum key exchange OpenSSH offers, a padlock that says what a
  session's key exchange is, a host whose `known_hosts` pins its post-quantum hybrid host key
  asked for that key alone and blocked without it (ADR-029; a new host is still pinned by its
  classical key until SpelaionDB reads hybrid lines), passwords wiped from memory once used, agents allowed on a server's containers and
  a cluster's pods only when each is turned on, and the fixes of an outside security review.

What v0.10 adds to v0.9:

- Agents: they propose new connections, and only the person adds them, after reviewing them in
  the app (ADR-035); they get shells of their own on a server, off by default (ADR-028); and
  their commands are approved in the app, on the servers you turn that on for (ADR-034).
- Team folders: a trusted folder's snippets are sent like your own.
- Post-quantum: a hybrid key in the key generator, and the padlock names each hop's host key
  and login as post-quantum or not.
- Files: Add to my startup file puts the follow-the-terminal snippet in the server's startup
  file with one click, and a server's files panel closes from the × at the end of its bar.
- The import report is written in the interface's language.

Not in v0.10: pinning a new host by its post-quantum hybrid key, which waits for SpelaionDB to
read hybrid `known_hosts` lines (ADR-029), and Windows 11's snap layouts on the title bar's
maximise button, which wait for Tauri (ADR-037). Measured on one Windows desktop only; macOS is
built and tested on CI, but nobody has used it at a screen.

How to use it, one page per part of the app: the [user guide](docs/guide/README.md).

The design behind it:

- [`docs/product-spec.md`](docs/product-spec.md): what it must do, as numbered requirements.
- [`docs/architecture.md`](docs/architecture.md): how the pieces fit together.
- [`docs/adr/`](docs/adr/README.md): each decision, why it was made and whether it is accepted.
- [`docs/configuration.md`](docs/configuration.md): the configuration files, with a complete
  example of a team folder and of the personal folder.
- [`docs/contracts.md`](docs/contracts.md): what each crate gives the others, type by type.
- [`docs/team-repository.md`](docs/team-repository.md): a team's first repository of
  connections, from an empty repository to a second person connecting, with the template in
  [`templates/team-repository/`](templates/team-repository/).
- `testing/docker`: the servers the tests run against, in containers, with its README.
- `crates/` and `apps/`: the crates the architecture names and the desktop app.

Work is tracked in the team's Plane project (`SSH`); GitHub issues are for reports from people
outside the team. The rules for whoever writes code here, agents and people, are in
[`AGENTS.md`](AGENTS.md); how to contribute is in [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Install

From v0.2 on, each [release](https://github.com/spelaion-dev/spelaionssh/releases) carries
installers: for Windows 10 and 11 (`-setup.exe`, installed per user, no administrator needed),
macOS 12 or later (a `.dmg` for Apple Silicon Macs and one for Intel Macs) and Linux (`.AppImage`, `.deb`, `.rpm`). They are not
signed by Windows or Apple yet: Windows' SmartScreen asks to confirm (**More info** → **Run
anyway**), and macOS asks once to allow the app in **System Settings → Privacy & Security**
(**Open Anyway**), or with right-click → **Open** before macOS 15. Once installed, the app
updates itself from the releases when you choose to, after checking each update's signature;
pre-releases only if you ask for them in **Settings → Updates**.
[`docs/releasing.md`](docs/releasing.md) says more, and how a release is made.

## Build and test

With a stable [Rust](https://www.rust-lang.org/tools/install) toolchain (edition 2024, so 1.85
or later), from the repository's root:

```bash
cargo build --workspace
```

```bash
cargo test --workspace
```

The checks a pull request must pass besides the tests:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo deny check
```

CI runs them on Windows, Linux and macOS for every pull request
(`.github/workflows/ci.yml`).

The `spelaionssh` binary is built from `apps/cli`.

### The desktop app

`apps/desktop` is a Tauri 2 app with a React page. Besides Rust it needs
[Node.js](https://nodejs.org/) 22.18 or later and
[Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/) for your system: on Windows,
the Microsoft C++ Build Tools and WebView2 (included in Windows 11); on Linux, WebKitGTK 4.1 and
its development packages (on Debian and Ubuntu: `build-essential`, `libwebkit2gtk-4.1-dev`,
`libxdo-dev`, `libssl-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`); on macOS, Xcode's
command line tools. Because the app is a member of the Cargo workspace, `cargo build --workspace`
needs those system packages too.

From `apps/desktop`:

```bash
npm ci
```

```bash
npm run tauri dev
```

```bash
npm run tauri build
```

CI builds it too. `npm run build` builds the page alone, after its checks: every text in English and Spanish, no
text written in a component, and no color or size outside the theme's tokens
([`docs/ui-guidelines.md`](docs/ui-guidelines.md)). `npm run typecheck` and `npm test` run parts of
it on their own, and `npm run bindings` writes the TypeScript types of the app's commands.

## License

Apache-2.0. See [`LICENSE`](LICENSE).
