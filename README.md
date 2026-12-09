# SpelaionSSH

A desktop manager of SSH and Telnet connections for Windows, Linux and macOS, made for teams:
the servers, folders and bastions are files a team shares through git, and what differs per
person, a user name or a password, stays with each person. Sessions open in tabs, panes and
several windows, one line can be typed into many of them at once, files move through a
built-in explorer, and an MCP server lets an AI agent use the connections the user allows.

Part of the [Spelaion](https://spelaion.dev) family, with
[SpelaionDB](https://github.com/spelaion-dev/spelaiondb).

## Status

**v0.2, "Routes and teams": an early release, for trying it out.** It has installers for
Windows, macOS and Linux, not yet signed by the operating systems ([`docs/releasing.md`](docs/releasing.md)
says what you will see), and updates itself from signed GitHub releases when you choose to.
What v0.2 adds to v0.1:

- Team folders: a team's connections in a Git repository, used only once trusted and unchanged,
  with every change reviewed after a pull, shared host keys, legacy algorithms marked in the
  review, several folders open at once, each value a connection needs asked once, and
  `spelaionssh check` for the repository's CI. A guide and a template start a team's first
  repository ([`docs/team-repository.md`](docs/team-repository.md)).
- Routes: SOCKS4 proxies in the transport (a network profile cannot name one yet: SpelaionDB's
  format does not have it), keyboard-interactive logins and OpenSSH certificates, a tool of yours
  run before a session connects, legacy algorithms turned on per server or for one quick
  connection, and a connection log of what each hop did.
- The window: a server editor in sections and a network profile editor that tests a route hop
  by hop, quick connect, panes and more windows (move a tab without reconnecting), a command
  palette with shortcuts you can change, the environment type on each tab and pane, a keys page
  (make, convert, install and unlock keys) and a known hosts page, import from an OpenSSH
  config, PuTTY's sessions and WinSSHTerm's connections, personal servers moved to another machine in a passphrase-encrypted file, a server's
  files browsed beside its terminal or in a tab of their own, search in the scrollback, links
  opened with Ctrl+click, and a color scheme of its own for a folder or a server.
- Agents, through the MCP server, only on the servers each person turns on, with every call
  audited before its result.

Not in v0.2: the transfers panel and downloads from the file explorer, editing a server's
file in your own editor, port forwards started from the window, input groups, and containers
and pods as sessions in the window; they come in the next releases. Measured on one Windows
desktop only; macOS is built and tested on CI, but nobody has used it at a screen.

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
