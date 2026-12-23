<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128.png" width="96" height="96" alt="">
</p>

<h1 align="center">SpelaionSSH</h1>

<p align="center">
  An open-source desktop manager of SSH and Telnet connections, made for teams, with a built-in<br>
  MCP server for AI agents. Part of the <a href="https://spelaion.dev">Spelaion</a> family, with
  <a href="https://github.com/spelaion-dev/spelaiondb">SpelaionDB</a>.
</p>

<p align="center">
  <a href="https://github.com/spelaion-dev/spelaionssh/releases/latest"><img src="https://img.shields.io/github/v/release/spelaion-dev/spelaionssh" alt="Latest release"></a>
  <a href="https://github.com/spelaion-dev/spelaionssh/actions/workflows/ci.yml"><img src="https://github.com/spelaion-dev/spelaionssh/actions/workflows/ci.yml/badge.svg?branch=dev" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="License: Apache-2.0"></a>
</p>

<p align="center">
  <a href="https://github.com/spelaion-dev/spelaionssh/releases/latest"><b>Download</b></a> ·
  <a href="docs/guide/README.md">User guide</a> ·
  <a href="https://github.com/spelaion-dev/spelaionssh/releases">Release notes</a> ·
  <a href="docs/releasing.md">Installers and updates</a> ·
  <a href="https://ko-fi.com/spelaion">Support the project</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/website/ssh/screenshot-dark.png">
  <img src="docs/website/ssh/screenshot-light.png" alt="SpelaionSSH with the connections tree, a session and the server's files beside it">
</picture>

> **Status:** v0.11, a release candidate for 1.0, for using every day. Installers for Windows,
> macOS and Linux, not signed by the operating systems yet. Not in v0.11: Windows 11's snap
> layouts on the title bar's maximise button, which wait for Tauri
> ([ADR-037](docs/adr/0037-snap-layouts-on-the-maximise-button.md)), and the few parts of the
> [spec](docs/product-spec.md) that the guide lists as [not in the app
> yet](docs/guide/README.md#not-in-the-app-yet). Measured on one Windows
> desktop only; macOS is built and tested on CI, but nobody has used it at a screen.

## What it does

- **Connections your team shares through git:** the servers, folders and bastions are plain
  files in a team folder, and what differs per person, a user name or a password, stays with
  each person. Nothing of a team folder is used until you trust it, and a folder someone else
  changed waits until you have reviewed what changed. A trusted folder's snippets are sent like
  your own.
- **Any server, any route:** SSH through any number of jump hosts, a SOCKS or HTTP CONNECT
  proxy, a command that reaches a hop, and port knocking; keys, SSH agents, passwords kept in
  the system's keychain and wiped from memory once used; Telnet for the devices that need it. A
  changed host key is always a blocking error.
- **Post-quantum:** every post-quantum key exchange OpenSSH offers, a padlock that names each
  hop's key exchange, host key and login as post-quantum or not, a hybrid key in the key
  generator, a new host pinned by its post-quantum hybrid host key when it has one, a known
  host offered the one its server proves, and a host pinned by one asked for that key alone.
- **Many servers at once:** tabs, panes and several windows; input groups, where what is typed
  in one session is repeated to every member, never a terminal's answers; a folder opened as
  tabs or as a grid; a command bar that sends a line to the sessions you tick; snippets, login
  commands, and a command run on several servers with each one's result; a Linux server's CPU,
  memory and disk under its terminal, when you turn it on.
- **Files:** a built-in explorer beside the terminal, a transfers queue, this computer's files
  beside a server's with drag and drop between them, files dropped on a terminal uploaded to
  its shell's directory, the explorer following the terminal's directory, and a server's file
  edited in a program you choose, uploaded on each save.
- **Containers and Kubernetes:** a server's containers and this machine's own, with their
  shells, logs and files; your clusters' pods, their shells, logs, files and port forwards, and
  a whole workload in one input group. `docker`, `podman` and `kubectl` run from a list of
  arguments, and a name from a team folder never becomes part of a command.
- **An MCP server for AI agents:** agents get nothing by default, and every call is audited
  before its result is returned. You turn on, server by server, what they may do; they can
  propose new connections that only you add, get shells of their own (off by default), and
  have their commands approved in the app, on the servers you choose or on all. One switch makes
  every agent read-only.
- **A window for long days:** its own title bar with the Servers menu and the search, pinned
  and recent servers, port forwards, a shell of this computer in a tab or a pane, Remote
  Desktop, VNC or a browser opened from a server, the keyboard alone to move between regions,
  and every text in English and Spanish.
- **Bring your connections:** import from an OpenSSH `config`, PuTTY's saved sessions and
  WinSSHTerm's connections, with what was left out in a report.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/guide/images/workspace-panes-dark.png">
  <img src="docs/guide/images/workspace-panes-light.png" alt="A split tab with a server and a local shell">
</picture>

## Install

Download the installer for your system from the
[releases](https://github.com/spelaion-dev/spelaionssh/releases):

- **Windows 10 and 11:** the `-setup.exe`, installed for the current user, no administrator
  needed. Not signed yet: SmartScreen asks to confirm, **More info** → **Run anyway**.
- **macOS 12 or later:** the `.dmg` for Apple Silicon (`aarch64`) or Intel (`x64`). Not
  notarized yet: macOS asks once to allow the app in **System Settings → Privacy & Security**
  (**Open Anyway**), or with right-click → **Open** before macOS 15.
- **Linux:** `.AppImage`, `.deb` or `.rpm`.

Once installed, the app updates itself from the releases when you choose to, after checking
each update's signature; pre-releases only if you ask for them in **Settings → Updates**. What
you will see while the installers are not signed, and how a release is made, are in
[`docs/releasing.md`](docs/releasing.md).

## For AI agents (MCP)

`spelaionssh mcp` gives an agent the servers you turned on for agents, and only what you
allowed on each. **MCP agents → Configuration**, in the activity bar, sets it up in Claude Code,
Claude Desktop or Codex: it shows the change to the client's file and writes it when you say so.
The installed app is the server clients start (its own program, with `mcp`), so there is nothing
else to install.

From a terminal, `spelaionssh mcp` is the same server. The `spelaionssh` program is built from
`apps/cli` ([Build from source](#build-from-source)); for Claude Code:

```bash
claude mcp add --scope user spelaionssh -- spelaionssh mcp
```

What agents may and may not do is in the [guide](docs/guide/agents.md), and its threat model,
each claim with the test that proves it, in [`docs/mcp-security.md`](docs/mcp-security.md).

## Documentation

- **[User guide](docs/guide/README.md):** [connections](docs/guide/connections.md),
  [routes and authentication](docs/guide/routes.md),
  [terminal and workspace](docs/guide/workspace.md) (with the shortcut map),
  [files](docs/guide/files.md), [containers](docs/guide/containers.md),
  [port forwards](docs/guide/forwards.md), [tools](docs/guide/tools.md),
  [teams](docs/guide/teams.md), [AI agents](docs/guide/agents.md) and
  [settings](docs/guide/settings.md).
- **[Product spec](docs/product-spec.md):** what it must do, as numbered requirements.
- **[Architecture](docs/architecture.md)** and the **[decisions](docs/adr/README.md)** behind
  it, each with why it was made and whether it is accepted.
- **[Configuration](docs/configuration.md):** the configuration files, with a complete example
  of a team folder and of the personal folder.
- **[Contracts](docs/contracts.md):** what each crate gives the others, type by type.
- **[Team repository](docs/team-repository.md):** a team's first repository of connections,
  from an empty repository to a second person connecting, with the template in
  [`templates/team-repository/`](templates/team-repository/).
- **[Releasing](docs/releasing.md):** the installers, the updates and how a release is made.

## Build from source

With a stable [Rust](https://www.rust-lang.org/tools/install) toolchain (edition 2024, so 1.85
or later), from the repository's root:

```bash
cargo build --workspace
```

```bash
cargo test --workspace
```

The desktop app, `apps/desktop`, is a Tauri 2 app with a React page. Besides Rust it needs
[Node.js](https://nodejs.org/) 22.18 or later and
[Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/) for your system (on Debian
and Ubuntu: `build-essential`, `libwebkit2gtk-4.1-dev`, `libxdo-dev`, `libssl-dev`,
`libayatana-appindicator3-dev`, `librsvg2-dev`). Because the app is a member of the Cargo
workspace, `cargo build --workspace` needs those system packages too. From `apps/desktop`:

```bash
npm ci
```

```bash
npm run tauri dev
```

`testing/docker` holds the servers the tests run against, in containers, with its README. The
checks a pull request must pass (`cargo fmt`, `cargo clippy`, `cargo deny`, the app's build and
smoke test) are in [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Contributing

Bug reports, ideas and pull requests are welcome: see [`CONTRIBUTING.md`](CONTRIBUTING.md) for
how to build, test and send changes (against `dev`, with every commit signed off). Report
security problems privately, as [`SECURITY.md`](SECURITY.md) explains, never in an issue. Work
is tracked in the team's Plane project; GitHub issues are for reports from people outside the
team.

Most of the code is written by AI coding agents following [`AGENTS.md`](AGENTS.md); the
compiler, the tests and CI are its reviewers.

## Support the project

SpelaionSSH is free and open source. If it is useful to you, a donation on Ko-fi helps keep its
development going:

<a href="https://ko-fi.com/spelaion"><img src="https://ko-fi.com/img/githubbutton_sm.svg" height="36" alt="Support SpelaionSSH on Ko-fi"></a>

Starring the repository, reporting a bug or telling a colleague about it helps just as much.

## License

[Apache License 2.0](LICENSE).
