# SpelaionSSH product specification

What SpelaionSSH is, who it is for and what it must do. Each requirement has an identifier
(`TERM-3`) that work items cite. How the pieces fit is in `architecture.md`; why each decision
was made is in `adr/`.

What is built is in `README.md`'s "Status" and in the user guide, whose index lists the
requirements not in the app yet (`guide/README.md`). The decisions behind it are in
`adr/README.md`. Numbers under "Performance
budgets" are targets that phase 0 confirms or corrects.

## What it is

A desktop manager of SSH and Telnet connections for Windows, Linux and macOS, in the Spelaion
family: SpelaionDB's look, conventions and security rules, applied to terminals. It covers what
WinSSHTerm does on Windows, without wrapping PuTTY, WinSCP or any other external program, and
adds three things of its own: connections a team shares through git, shells in the containers
and Kubernetes pods behind those servers, and an MCP server so an AI agent can use the
connections the user configured.

It is for teams that keep tens or hundreds of servers behind bastions and proxies: they share
the list of servers in a git repository, open many sessions at once, type the same command
into several of them, and move files between their machines and the servers.

## Principles

1. **Made for teams.** The servers, folders and bastions are files in a git repository the
   team reviews and changes together. What differs per person, a user name or a password, is
   named there and kept by each person, never in the repository.
2. **Fast.** A window is usable right after launch, typing never lags, and a flood of output
   never freezes the app.
3. **Light.** A small installer, the system's webview, memory that grows with open sessions and
   not with configured connections.
4. **Self-contained.** SSH, Telnet, file transfer and port forwarding are in the app. Nothing
   to install beside it.
5. **Safe by default.** Secrets never reach files, logs or agents. A changed host key blocks.
   A change pulled from the team's repository is shown before it is used. Agents get nothing
   until the user grants it per connection.
6. **Same on the three systems.** One code base, one feature set; a difference between systems
   is written down, never silent.

## Non-goals

- RDP, VNC and serial consoles as protocols the app speaks. RDP and VNC open in the person's
  own client (CONN-8).
- A cloud account or a synchronisation service: sharing goes through files and git.
- Secrets inside a repository, in clear or encrypted (ADR-008): no team vault in git.
- Mobile apps.
- Managing a cluster: editing manifests, deploying, Helm, metrics (ADR-015). The app opens
  sessions in containers and pods and moves files; it is not a cluster manager.
- WinRM (PowerShell Remoting) as a kind of session (ADR-026): Windows servers are SSH servers
  here, through OpenSSH Server. Where it cannot be turned on, RDP and `Enter-PSSession` open
  in the person's own tools (CONN-8, ADR-018).
- Classifying shell commands as "read-only" for agents: it cannot be done reliably (MCP-6).

## Requirements

### Connections (CONN)
- **CONN-1** A connection has a name, a protocol (SSH or Telnet), a host, a port, a user, an
  authentication method, a route (ROUTE) and terminal options.
- **CONN-2** Connections live in a tree of folders. A folder sets defaults (user, key, route,
  terminal options, tone) that its connections and subfolders inherit and can override.
- **CONN-3** A connection or folder has an environment type (development, test, production
  or the team's own), shared with SpelaionDB, shown as a badge with its name and a tone from a
  fixed palette. A type that asks before running things, as production does, is guarded: the
  app asks first where the requirements below say so. A session always shows its type's name;
  the tone can also border its pane or tint its terminal.
- **CONN-4** Find a connection by typing part of its name, host, folder, tags or description,
  or a term for one field (`tag:web`, `env:prod`); open it with Enter.
- **CONN-5** Quick connect: `user@host:port`, `ssh://…` or `telnet://…` opens a session
  without saving a connection; it can be saved afterwards.
- **CONN-6** Duplicate, move, rename and delete connections and folders; deleting one that
  others use as a hop is refused, naming them. A server that is new at a path starts without a
  saved password, whatever was there before; when one was removed, or may remain, it is said.
- **CONN-7** Import from OpenSSH `config`, PuTTY sessions and WinSSHTerm's connections file.
  Anything not imported is reported, never dropped silently.
- **CONN-8** A server can open in another program, instead of a terminal or beside it: the
  system's RDP client, a VNC viewer, a browser or a tool of the person's own, reached through
  the server's route (ADR-018).
- **CONN-9** Pinned and recent servers are at hand: at the top of the sidebar, in the palette,
  in a menu, and in the system's own lists where it has them. They are the person's, never
  written to a team folder.

  *Note:* the system's own lists are not built. The Windows taskbar's jump list waits for a
  code-signing certificate, and the macOS dock's menu for an API of Tauri's or `tao`'s
  (ADR-032). Linux has no such list: a `.desktop` file's actions are fixed when it is
  installed.

### Routes (ROUTE)
- **ROUTE-1** A route is an ordered list of SSH hops, any number of them, then the target.
  Each hop is reached through the previous one.
- **ROUTE-2** A route may start with one proxy, SOCKS5 or HTTP CONNECT, with optional
  credentials; with no hops the proxy reaches the target directly.
- **ROUTE-3** A hop can be an external command whose standard input and output are the
  transport (OpenSSH's `ProxyCommand`), for bastions the app does not speak to natively.
- **ROUTE-4** Hops are connections or named network profiles, defined once and reused.
- **ROUTE-5** A failure names the hop that failed and why. "Test connection" shows each hop's
  result in order.
- **ROUTE-6** Telnet targets can be reached through SSH hops and proxies too.
- **ROUTE-7** Port knocking: before the first address of a route is connected to, a sequence
  of ports can be knocked, for hosts that open their SSH port only after it.
- **ROUTE-8** SOCKS4 and SOCKS4a proxies, in the network profile's format shared with
  SpelaionDB: a user id and no password, and a host name resolved by the proxy.

### Authentication (AUTH)
- **AUTH-1** Password; private key (OpenSSH and PuTTY `.ppk` formats, with passphrase); SSH
  agent (OpenSSH's socket or named pipe, and Pageant on Windows); certificates;
  keyboard-interactive, including one-time codes.
- **AUTH-2** With an agent, the key to offer can be pinned per hop, so a server's attempt limit
  is not spent on other keys.
- **AUTH-3** Every hop has its own user and authentication.
- **AUTH-4** A host key seen for the first time is shown with its fingerprint and must be
  accepted. A host key that changed is a blocking error with the file and line that hold the
  old one; it cannot be accepted with one click. So is a server that does not present the
  post-quantum hybrid key pinned for it. A new host that has such a key is confirmed with it
  and pinned by it. A known host whose server proves one has it offered in its session: the
  person adds it beside the old one, or pins its line in the team's file (ADR-029).
- **AUTH-5** The user's `known_hosts` is read; keys accepted in the app go to the app's own
  file.
- **AUTH-6** A server that offers only legacy algorithms is reachable when its file says so,
  and a session that uses one says which (ADR-019).
- **AUTH-7** A page shows the host keys accepted in the app and the certificate authorities
  trusted for host certificates. Removing a key there, deliberately, is the only way past a
  key that changed.
- **AUTH-8** A key's passphrase is asked once: the answer lasts for that connection, until the
  app closes, or is kept in the keychain, as the person chooses. Unlocked keys can be locked
  at any time.
- **AUTH-9** A page lists the person's keys and what the running agent holds. From it a key is
  made (Ed25519, ECDSA or RSA, saved as OpenSSH or PuTTY), inspected (type, size,
  fingerprint), loaded into the agent, given a new passphrase or comment, converted, and its
  public half installed on a server.
- **AUTH-10** A session says, for each hop of its route, which key exchange it agreed, which
  host key the server proved itself with and how the person logged in, each post-quantum or
  not. A padlock beside its status takes its colour from the key exchanges alone: closed and
  green when every hop's exchange is post-quantum, closed and amber with an exclamation mark
  when one is not, open and red when the session uses a legacy algorithm (AUTH-6). Pointed
  at, it lists each hop's three parts:
  - a host key or the person's key is post-quantum when it is a hybrid key (ADR-029);
  - a certificate is post-quantum only when the key of the authority that signed it is one
    too, and a host key is not post-quantum while a classical authority is trusted for the
    host;
  - a login by password or keyboard-interactive has no key of the person's, and says so.

  Only when every part of every hop is post-quantum does it add that the session is
  post-quantum throughout; a password counts neither for nor against. It never blocks and
  takes no room from the terminal. The app offers every post-quantum key exchange it can speak
  before the classical ones. It never calls a connection safe against quantum computers.

### Terminal (TERM)
- **TERM-1** A full terminal: 256 and true colour, mouse reporting, alternate screen, Unicode
  and wide characters, bracketed paste, resizing.
- **TERM-2** Scrollback with a configurable limit, 2,000 lines by default, and search in it.
- **TERM-3** Copy and paste with the system's shortcuts, select-to-copy as an option, and a
  choice of what the right and middle mouse buttons do (paste, a context menu). Pasting
  several lines asks first.
- **TERM-4** Font, size, colour scheme and cursor are set globally and overridden per folder or
  connection. A person can make their own colour schemes. A changed setting applies to the
  sessions that are open, with no restart.
- **TERM-5** A session shows its state as text: connecting (with the hop it is on), connected,
  disconnected (with the reason), failed.
- **TERM-6** Keepalive, detection of a dead connection, and reconnect on request. Nothing the
  user typed or ran is ever sent again automatically.
- **TERM-7** Optional per-connection: environment variables, a command to start instead of the
  shell, agent forwarding (off by default), X11 forwarding (off by default, to the person's
  own X server, which the app can start for them), terminal type.
- **TERM-8** Optional session log to a file, off by default, turned on for everything, for a
  folder or for one server, in a file named after the server, its host, the date and the
  time. It never holds what was typed at a password prompt.
- **TERM-9** Telnet: option negotiation (echo, suppress go-ahead, window size, terminal type)
  and a configurable character encoding. Telnet's lack of encryption is stated in the editor.
- **TERM-10** A server can name the directory its shell starts in; its file explorer opens
  there too.
- **TERM-11** Login commands: lines a server's file holds, sent once after each login the
  person asked for and never again on their own. They hold no secret.
- **TERM-12** A connection log, on request: what each hop negotiated, which authentication
  methods were tried and why a connection failed, with no secret in it. It can be saved to a
  file.
- **TERM-13** When the person turns it on for a server or a folder, off by default, the status
  line of a Linux server's session shows its CPU, memory and disk in use. They are read over
  SFTP with no command run, only while the pane is visible, and never stored or given to agents.
- **TERM-14** Words and patterns the person chooses stand out in a session's output, each in a
  tone of the palette, by rules of their own. Every rule is off until turned on; a server or a
  folder of the personal folder can use other ones. Only how the text looks changes: never what
  is copied, logged, searched or given to an agent. A program's own colors are kept,
  full-screen programs are left alone, and no pattern can hold up the window.
- **TERM-15** Asked of a session, the app tells the person once when what runs in it finishes,
  if they are not looking at it; as a setting, off by default, it tells them too when a session
  they are not looking at loses its connection. The end of a command is known from the marks a
  shell gives (OSC 133) or, without them, from output that goes quiet, which is said as quiet and
  never as finished; nothing is typed into the shell. It is told as a mark on the session's tab
  and, as another setting off by default, as a system notification. What is told names the
  session and what happened, never its output, a command line or a secret. A server cannot raise
  a notice nobody asked for.

### Workspace (WORK)
- **WORK-1** Sessions open in tabs; tabs are reordered, renamed, duplicated and closed.
  Closing a tab or window with live sessions asks first. As options, a tab closes by itself
  when its session ends cleanly, and takes the title the remote side sets.
- **WORK-2** A tab splits into panes, horizontally and vertically, each with its own session.
  A pane can fill the tab and go back, and a tab's panes can be laid out as an even grid.
- **WORK-3** Several windows. A tab or pane moves to another window, or to a new one, and its
  session keeps running without reconnecting.
- **WORK-4** Multi-input: sessions join an input group; what is typed or pasted in one member
  goes to all of them, in any window. Every member shows that it is in a group, as text and
  with a marker. Leaving the group is one action.
- **WORK-5** A command bar sends one line to the chosen sessions without joining them.
- **WORK-6** Windows, tabs and panes come back at the next start. Sessions reconnect only if
  the user asked for that; never on their own after a crash.
- **WORK-7** Everything is reachable from the keyboard: a command palette and a documented
  shortcut map that the user can change.
- **WORK-8** A shell of the user's own machine (PowerShell, bash, the user's choice) opens as
  a session like any other.
- **WORK-9** Snippets: saved lines, the person's own or a team folder's, sent to a session, an
  input group or chosen sessions. A snippet can use the server's name, host, port, user and
  tags, never a secret. It can have a shortcut and a button above the terminal.
- **WORK-10** Several servers open with one action (a selection, a folder, what the filter
  shows), as tabs or as a grid of panes, optionally in one input group. An input group is
  never on by itself when the app starts.
- **WORK-11** A command runs on several servers without a terminal for each, and its results
  are collected: per server, its state, exit status, output and error output. The person
  confirms the command and the servers first, and nothing is run twice on its own.

### Files (FILE)
- **FILE-1** A file explorer for any SSH connection, built in: SFTP over a channel of the
  session's own connection, so opening it asks for nothing again. It also opens on its own,
  without a terminal.
- **FILE-2** Browse, sort, create folders, rename, delete, change permissions, and show hidden
  files. Typing a name's first letters in a file list goes to the first entry that starts
  with them.
- **FILE-3** Upload and download files and folders, by drag and drop (from the system's file
  manager too), by menu and between a local pane and a remote pane.
- **FILE-4** Transfers run in a queue with progress, speed, cancel, retry and resume, and a
  choice when a file already exists (overwrite, skip, rename, newer only).
- **FILE-5** Edit a remote file in the user's local editor: it is downloaded, watched and
  uploaded on each save, with a notice of every upload.
- **FILE-6** Where a server has no SFTP subsystem, fall back to SCP with listings through the
  shell, saying what is not available in that mode.
- **FILE-7** Optionally follow the terminal's directory, where the shell reports it. A path
  selected in the terminal opens in the explorer, and a file selected there downloads.
- **FILE-8** Optionally browse as another user through `sudo`, where the server allows it.
- **FILE-9** Per server: SFTP or SCP can be forced instead of chosen by the app, files can go
  through another port than the shell's, and the encoding of file names can be set for
  servers whose names are not UTF-8.
- **FILE-10** Files and folders dropped on a terminal are uploaded to the directory its shell
  is in, through the queue, with nothing to open first. The terminal shows where they will go
  before they are dropped; where the shell does not report its directory, the drop asks where.
  Nothing is typed into the shell.
- **FILE-11** Compare the two folders shown side by side, this computer's and the server's,
  subfolders included, and synchronise them one way, to the server or to this computer. The
  list of what would be copied, replaced and deleted is shown first, and each entry can be
  left out; nothing is deleted unless it is asked for, and a guarded server asks again. What
  runs is what was shown: an entry that changed since is skipped and said. Nothing starts by
  itself: no watching, and no two-way synchronisation.

### Containers and Kubernetes (CONT)
- **CONT-1** For any SSH connection, a panel lists the host's containers (name, image,
  state), using the host's own `docker` or `podman` through the same connection. Nothing is
  installed on the server.
- **CONT-2** A shell in a container opens as a session: a tab or pane like any other, with
  the same input groups, log and windows.
- **CONT-3** A container's logs open as a view that follows them, with search.
- **CONT-4** Start, stop and restart a container, asked first; twice on production.
- **CONT-5** The file explorer browses a container's files and copies to and from it.
- **CONT-6** A container can be saved as a connection, by name or label on a host, and shared
  in a team folder.
- **CONT-7** Kubernetes clusters come from the user's kubeconfig. A browser shows contexts,
  namespaces, workloads, pods and their containers, with a filter.
- **CONT-8** A shell in a pod's container, and its logs, open as sessions. Every pod of a
  workload opens at once, each in a pane, in one input group.
- **CONT-9** Port-forward to a pod or a service, as a forward with its state (FWD-2).
- **CONT-10** A cluster with no address reachable from the user's machine is used through an
  SSH connection that has `kubectl`.
- **CONT-11** A team folder defines clusters and saved pods without credentials: the context
  is a per-person variable and the kubeconfig stays with each person.
- **CONT-12** Agents use containers and pods under the same capabilities and audit as
  servers, off by default (MCP-2).
- **CONT-13** Docker on the user's own machine is listed like a host's.

### Port forwarding (FWD)
- **FWD-1** Local, remote and dynamic (SOCKS) forwards, per connection.
- **FWD-2** A forward starts with its session or on its own, without a terminal, and shows its
  state and its errors.
- **FWD-3** A local forward listens on `127.0.0.1` unless the user says otherwise.

### Agents: the MCP server (MCP)
- **MCP-1** `spelaionssh mcp` serves the Model Context Protocol over standard input and
  output, so any MCP client can start it. It uses the connections configured in the app.
- **MCP-2** A connection is invisible to agents until the user turns agent access on for it.
  Access is granted per capability: run commands, read files, write files, and interactive
  shells (ADR-028), each turned on alone. A server or cluster that is new at a path starts
  without access, whatever was there before. The access given where there is no server is listed,
  and only the person removes it.
- **MCP-3** Tools: list the connections it may use; run a command and get its output, error
  output and exit status; list a directory; read a file; write a file; open a shell of the
  agent's own on an SSH server, type into it, read its screen and close it (ADR-028); propose
  new connections (MCP-9).
- **MCP-4** It never prompts for anything but the approval of a call in the app, on a server where the
  person turned approval on, or on every write when they ask for it (ADR-034, ADR-039). A host key it does not know, or an
  authentication that needs the user, is a refusal that says what to do in the app.
- **MCP-5** Secrets never appear in a tool's result, and every call is recorded in an audit
  log the app shows: time, how long it took, connection, tool, command or path, exit status,
  bytes, or the connections proposed and the person's answer. The app also shows it by run of
  the MCP server, and exports what its filters keep as CSV or JSON. The person may clear it from
  the app; a record of the clearing stays.
- **MCP-6** The server's own permissions are the boundary: the guidance and the editor
  recommend a dedicated, restricted account for agent access. An optional list of allowed
  commands is a convenience and is described as one, not as a security barrier.
- **MCP-7** Output is bounded (size and time) and returned as data from the server, marked as
  such, never as instructions.
- **MCP-8** A connection of a guarded environment type (production) needs a second, explicit
  confirmation to enable agent access, each capability interactive shells included. Two
  switches hold for every agent (ADR-039): every agent read-only, and asking the person before
  every write. Turning one off is confirmed again when a guarded connection is affected.
- **MCP-9** When the person turns it on, off by default, an agent may propose new SSH and
  Telnet servers for the personal folder: name, host, port, user, authentication methods,
  folder, tags, description, environment type, and a network profile and a key by name only.
  Nothing is written until the person accepts them in the app, where each is shown with what
  it would inherit that sends or runs something. A proposal never holds a secret or anything
  that runs a program, and never turns agent access on: an accepted connection is invisible to
  agents like any other (MCP-2). Agents never edit or remove a connection.

### Teams (TEAM)
- **TEAM-1** A team keeps its connections, folders, network profiles and host keys in a
  folder of a git repository. The app opens that folder; several can be open at once, each a
  group in the tree, beside the personal connections. A folder outside git, on a network
  share, opens the same way, and a folder can be opened read-only.
- **TEAM-2** Variables: a shared file names what differs per person (`${user.name}`, the path
  of a key) and each person gives their value once; it is kept in their own directory.
- **TEAM-3** Named secrets: a shared file names a secret (the directory password, the
  password of the network equipment) that any number of connections use. Each person types
  theirs once, it is kept in their system's keychain, and changing it once changes it for
  every connection that names it.
- **TEAM-4** Passwords the whole team shares are read from the team's secret manager by
  reference (1Password, a command), or typed at a prompt.
- **TEAM-5** Nothing secret is ever written to the repository, in clear or encrypted: no
  passwords, no private keys.
- **TEAM-6** Nothing from a team folder is used until the user trusts it. After that, an item
  that changed or is new (after a pull) is shown field by field, before and after, and must
  be accepted before any of the user's secrets is read or any command run. The app notices
  the change while it is open, without a restart.
- **TEAM-7** A reviewed list of host keys in the team folder verifies a newcomer's first
  connection; a different key still blocks.
- **TEAM-8** A newcomer clones the repository, opens the folder, trusts it and is asked for
  every value they have not given, together, once.
- **TEAM-9** `spelaionssh check` validates a team folder in the repository's CI and before a
  commit, and refuses passwords, private keys and agent access in it.
- **TEAM-10** Saving a connection asks where it goes: the personal directory or one of the
  open team folders. A change made in the editor is a small, readable diff.

### Configuration and secrets (CFG, SEC)
- **CFG-1** Connections are TOML files a person can read, diff and share through git: one
  file per connection and per network profile, folders as directories.
- **CFG-2** Layers: any number of team folders that must be trusted before use, then the
  personal directory, then environment variables.
- **CFG-3** Files are written atomically; a file from a newer version is refused, not
  rewritten.
- **SEC-1** Passwords and passphrases are references in the configuration (the system's
  keychain, a prompt, an environment variable, a secret manager), never values written to it.
- **SEC-2** Secrets never reach logs, the session log, audit entries, error messages or MCP
  results.
- **SEC-3** Personal connections can be exported to an encrypted file with their secrets, and
  imported from it. Team folders move with their repository.

### Platforms (PLAT)
- **PLAT-1** Windows 10 and 11 (WebView2), macOS 12 or later, and Linux with WebKitGTK 4.1.
- **PLAT-2** Signed installers and signed automatic updates.
- **PLAT-3** English and Spanish, from the first screen: every text has both, and the build
  fails when one is missing.
- **PLAT-4** macOS is built and tested on CI runners only; what no one could try there by
  hand is said in each release (ADR-016).

## Performance budgets (PERF)

Proposed targets on the reference machine (a mid-range laptop, release build). Phase 0
measures them and the ADRs record what was found; a budget that cannot be met is changed
there, in writing.

| | Budget |
|---|---|
| **PERF-1** Launch to a usable window | under 1.5 s |
| **PERF-2** Installer size | under 20 MB |
| **PERF-3** Memory, one window and no sessions | under 150 MB, webview included |
| **PERF-4** Memory per extra idle session | under 18 MB at the default scrollback (2,000 lines) and 120 columns, the core's 1 MiB of recent output included |
| **PERF-5** Added latency from a key press to its byte handed to the session | median and 95th percentile under 5 ms, 99th under 20 ms, with nothing else running in the window |
| **PERF-6** While a session shows 100 MB of output | the window never goes 100 ms without drawing, and a key typed in another session of the same window keeps its 95th percentile under 20 ms |
| **PERF-7** A tree of 2,000 connections | filtering answers within one frame |
| **PERF-8** Multi-input to 50 sessions | each receives the input within 10 ms of the first |

PERF-4, PERF-5 and PERF-6 were set by the owner on 2026-12-02, reading the figures of phase 0's
first experiment (ADR-005's evidence). The owner raised PERF-4 from 15 MB to 18 MB on 2026-12-09 (SSH-239):
GitHub's Linux runner measured 14.3 to 16.5 MB from run to run, so 15 MB failed releases at
random. What stands behind them, and what does not:

- The Windows and WSL figures come from one desktop machine (Ryzen 9 5900X, RTX 3080 Ti),
  faster than the mid-range laptop these budgets are for. The real Linux figures come from
  such a laptop (Ryzen 7 4800H, integrated GPU, Wayland; SSH-113).
- Measured on Windows (WebView2), in WSL and on a real Linux laptop (WebKitGTK). In WSL,
  where graphics are drawn in software, colored output through WebGL left the page up to
  0.45 s without drawing, so PERF-6 holds there only with the other renderer; on the laptop
  it holds with WebGL (longest gap 82 ms). macOS ran only on a GitHub runner (2026-12-03):
  WKWebView works as decided, but a runner has no real GPU, display or keyboard and no
  timing one can trust, so its figures neither confirm nor correct these three (PLAT-4).
- PERF-4's 2,000 lines were measured on the Linux laptop only: 4.1 MB per extra session,
  about 5 MB with the core's 1 MiB, which no run had. On Windows about 10 MB is read off the
  runs at 1,000, 5,000 and 10,000 lines (5.3, 18.7 and 31.1 MB); it was not run there.
- PERF-5 was measured up to the command that hands the byte to the session, with one run of
  200 key presses: on Windows 3.2, 4.7 and 14.8 ms at the median, the 95th and the 99th; on
  the Linux laptop 1.5, 1.9 and 3.1 ms, the key going through XWayland.
- PERF-1 and PERF-3 belong to phase 0's third experiment (ADR-004's evidence, SSH-3): on
  Windows a window was usable 767 ms after the process started and used 85 MB with no session
  (each extra window 27 MB), so both are met on that fast desktop. In WSL, drawing in
  software, the first window took 406 MB; on the real Linux laptop an empty window used about
  305 MB (SSH-113): **PERF-3 is missed on Linux**. The macOS runner took 2.0 s and 234 MB of
  resident memory (an upper bound), which says nothing a Mac would. Whether PERF-3 changes for
  Linux is the owner's to decide, with the windows measured on a real Linux machine
  (SSH-141); until then it stands as written.
- PERF-2 was measured on the installers of the release workflow (SSH-75): 5.1 MB (NSIS),
  14.6 MB (universal dmg), 8.4 MB (deb and rpm): met. The AppImage, 86 MB, carries WebKitGTK
  and GTK and is not held to it (`docs/releasing.md`).
- PERF-6's second part was measured at 10.8 ms (Windows), 13.6 ms (WSL) and 5.9 ms (the
  Linux laptop) at the 95th percentile. The delay comes from what every session of a window shares with the page;
  bringing it down is an improvement still to find (SSH-112), not a requirement.
