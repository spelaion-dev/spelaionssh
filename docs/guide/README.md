# User guide

How to use SpelaionSSH, one page per part of the app. It describes the app as it is on the
`dev` branch, which may be ahead of the latest release.

| Page | What it covers |
| --- | --- |
| [Connections](connections.md) | The side panel's tree, folders and what they pass down, the server editor and its sections, environment types, the filter and its terms (`tag:`, `env:`), quick connect, importing from OpenSSH, moving your personal servers to another machine |
| [Routes and authentication](routes.md) | Network profiles: hops, proxies, a command that reaches a hop, port knocking; testing a route; passwords and where they are kept, keys, agents and passphrases; host keys and the known hosts page; legacy algorithms; the key exchange padlock; the connection log |
| [Terminal and workspace](workspace.md) | Tabs, panes and windows, the command palette and the shortcut map, search, copy and paste, color schemes, the session log, X11 forwarding, a shell of this computer, what comes back at the next start, running a command on several servers |
| [Files](files.md) | A server's file explorer, beside its terminal or in a tab of its own; downloads and the Transfers view; editing a server's file in your own editor |
| [Containers](containers.md) | A host's containers beside its session, this machine's containers, their shells, logs and files, starting and stopping them, a container saved as a connection, typing at a shell's first prompt |
| [Port forwards](forwards.md) | Local, remote and dynamic forwards, started from the tree with no terminal, and the Forwards view |
| [Tools](tools.md) | Opening a server in Remote Desktop, a VNC viewer, the browser or a tool of yours, and a tool that runs before a session connects |
| [Teams](teams.md) | Team folders: opening, trusting and reviewing them, variables and named secrets, read-only folders, `spelaionssh check` |
| [Agents (MCP)](agents.md) | What AI agents may do through `spelaionssh mcp`, turning it on per server, their activity, adding it to an MCP client |
| [Settings](settings.md) | Every page of Settings, and the app's updates |

The files these pages mention are described field by field in
[`../configuration.md`](../configuration.md).

## Not in the app yet

These requirements of [`../product-spec.md`](../product-spec.md) are not built, or only in
part, so no page describes them:

- **CONN-6**, in part: folders cannot be made, renamed, duplicated, moved or deleted from the
  window, only in their files. Servers can.
- **CONN-7**, in part: importing PuTTY sessions and WinSSHTerm's connections file. Importing
  from an OpenSSH `config` is there.
- **ROUTE-8**: SOCKS4 and SOCKS4a proxies. A network profile's format, shared with
  SpelaionDB, does not have them yet, so a profile that names one is refused.
- **TERM-11**: login commands.
- **WORK-4**, in part: joining and leaving an input group in the window. A Kubernetes workload's
  pods open in one ([Containers](containers.md#a-hosts-kubernetes)).
- **WORK-5**: the command bar.
- **WORK-9**: snippets.
- **WORK-10**: opening several servers with one action.
- **FILE-3**, in part: uploading by menu. Downloading by menu, dragging between this
  computer's pane and the server's, and dropping from the file manager are there; dragging
  out of the app goes through this computer's pane (ADR-030).
- **FILE-4**, in part: "rename" and "newer only" when a file already exists. Transfers queue
  with progress, speed, pause, resume, retry and cancel, and an existing file can be replaced,
  continued or skipped.
- **FILE-8**: browsing as another user through `sudo`.
- **FILE-10**: dropping files on a terminal to upload them.
- **CONT-7** and **CONT-9**: browsing clusters from this computer's kubeconfig, with a filter,
  and port forwards to a pod or a service. A cluster reached through a server's own `kubectl`
  opens pods' shells and logs, and a workload's pods in one input group (CONT-8, CONT-10).
- **CONT-11**, in part: a team folder's cluster files are read, trusted, reviewed and checked
  by `spelaionssh check`, but nothing in the window opens them yet.
- **CONT-12**: agents using containers and pods.
- **TEAM-4**, in part: a password read from a secret manager (`op://`, `cmd:`) works only in
  your personal files; a team folder's file cannot run one. A shared password is a named
  secret each person types once, or `prompt`.
- **MCP-6**, in part: the optional list of allowed commands.
- **PLAT-2**, in part: installers signed by Windows and Apple. The app's own updates are
  signed and checked.

## The screenshots

Every picture in this guide is the real app, in the light and the dark theme, made by
`apps/desktop/smoke/guide-shots.mjs` from a made-up configuration (servers `web-01`,
`db-prod`, a team folder `ops-team`) against `testing/docker`. A page shows the one of the
reader's theme. When the window changes, make them again: build the app as for the smoke test
(`npm run smoke:build` in `apps/desktop`), start `testing/docker`, and run
`node smoke/guide-shots.mjs` in `apps/desktop`. It also makes the website's picture of the
window (`docs/website/`).
