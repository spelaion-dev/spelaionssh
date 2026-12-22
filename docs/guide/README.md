# User guide

How to use SpelaionSSH, one page per part of the app. It describes the app as it is on the
`dev` branch, which may be ahead of the latest release.

| Page | What it covers |
| --- | --- |
| [Connections](connections.md) | The side panel's tree, folders and what they pass down, the server editor and its tabs, environment types, the filter and its terms (`tag:`, `env:`), opening several servers at once, login commands, quick connect, importing from OpenSSH, PuTTY and WinSSHTerm, moving your personal servers to another machine |
| [Routes and authentication](routes.md) | Network profiles: hops, proxies, a command that reaches a hop, port knocking; testing a route; passwords and where they are kept, keys, agents and passphrases; host keys and the known hosts page; legacy algorithms; the key exchange padlock; the connection log |
| [Terminal and workspace](workspace.md) | Tabs, panes and windows, typing in several sessions at once, being told when a session finishes, a server's CPU, memory and disk, the command bar, snippets, the command palette and the shortcut map, search, copy and paste, color schemes, highlighting, the session log, X11 forwarding, a shell of this computer, what comes back at the next start, running a command on several servers |
| [Files](files.md) | A server's file explorer, beside its terminal or in a tab of its own; this computer's files beside it; comparing and synchronising two folders; dropping files on a terminal; downloads and the Transfers view; editing a server's file in your own editor |
| [Containers](containers.md) | A host's containers beside its session, this machine's containers, their shells, logs and files, starting and stopping them; Kubernetes, a server's and your own clusters', and cluster entries; a container saved as a connection; typing at a shell's first prompt |
| [Port forwards](forwards.md) | Local, remote and dynamic forwards, started from the tree with no terminal, and the Forwards view |
| [Tools](tools.md) | Opening a server in Remote Desktop, a VNC viewer, the browser or a tool of yours, and a tool that runs before a session connects |
| [Teams](teams.md) | Team folders: opening, trusting and reviewing them, variables and named secrets, read-only folders, `spelaionssh check` |
| [Agents (MCP)](agents.md) | What AI agents may do through `spelaionssh mcp`, turning it on per server, their own shells, making every agent read-only, approving what they do, the connections they propose, their activity, adding it to an MCP client |
| [Settings](settings.md) | Every page of Settings, and the app's updates |

The files these pages mention are described field by field in
[`../configuration.md`](../configuration.md).

## Not in the app yet

These requirements of [`../product-spec.md`](../product-spec.md) are not built, or only in
part. What each one says is missing is not in the app:

- **CONN-9**, in part: the system's own lists, the Windows taskbar's and the macOS dock's, do not
  show pinned and recent servers. The app's do.
- **ROUTE-4**, in part: a hop is written in a network profile; a server of the tree cannot be chosen
  as one.
- **TERM-4**, in part: a folder or a server can have its own color scheme; the font, its size and the
  cursor are the same for all.
- **WORK-7**, in part: the keys of the panes and of the terminal's search cannot be changed.
- **FILE-3**, in part: uploading by menu. Downloading by menu, dragging between this computer's pane
  and the server's, and dropping from the file manager are there; dragging out of the app goes
  through this computer's pane.
- **FILE-8**: browsing as another user through `sudo`.
- **FWD-3**, in part: a forward listens on 127.0.0.1 only; there is no field for another address.
- **CONT-5**, in part: the files of this machine's containers cannot be browsed; a server's can.
- **CONT-6**, in part: a server's container is written in its file by hand; the editor has no field
  for it.
- **CONT-9**, in part: a port of a pod of your own clusters can be forwarded; a service's port, and a
  pod's reached through a server's `kubectl`, cannot.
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
`node smoke/guide-shots.mjs` in `apps/desktop`, on Windows. The app's window stays off the screen
meanwhile. It also makes the website's picture of the window (`docs/website/`).
