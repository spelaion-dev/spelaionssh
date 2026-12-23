# SpelaionSSH architecture

How the pieces fit together. What the product must do is in `product-spec.md`; the reasons
behind each decision are in `adr/`; what each crate gives the others, type by type, is in
`contracts.md`.

Status (2026-12-01): nothing here is built yet. The decisions are accepted, some conditional
on an experiment: see `adr/README.md`.

```
   ┌───────────────────────────┐          ┌──────────────────────┐
   │ Desktop app               │          │ `spelaionssh` CLI    │
   │ Tauri 2 + React           │          │ `spelaionssh mcp`    │◄── agent (stdio)
   │ windows · tabs · panes    │          └──────────┬───────────┘
   └────────────┬──────────────┘                     │ thin adapter
                │ thin adapter                       │
                ▼                                    ▼
   ┌──────────────────────────────────────────────────────────────┐
   │ spelaionssh-core  (no Tauri)                                 │
   │  sessions · input groups · files and transfers · forwards ·  │
   │  agent access · audit · prompts (`Interaction`)              │
   ├───────────────────────┬──────────────────────────────────────┤
   │ SSH transport (russh) │ spelaionssh-config                   │
   │ hops · proxies · auth │ TOML · layers · inheritance ·        │
   │ known_hosts           │ secret references · imports          │
   ├───────────────────────┴──────────────────────────────────────┤
   │ spelaionssh-store (local SQLite: audit, workspace, recents)  │
   └──────────────────────────────────────────────────────────────┘
```

## Crates

| Crate | What it owns |
|---|---|
| `spelaionssh-config` | The connections' files: model, folders and inheritance, team folders and the personal layer, trust and its snapshots, per-person variables, secret references, validation and `check`, imports and exports. No network. |
| `spelaion-transport`, in [`spelaion-common`](https://github.com/spelaion-dev/spelaion-common), by version tag (ADR-043) | A chain of hops to a target: proxies, per-hop authentication, `known_hosts`. It yields an authenticated SSH connection to the target, or a byte stream to it (for Telnet). It knows no product: SpelaionSSH, SpelaionAPI and, later, SpelaionDB use the same code. |
| `spelaion-files`, beside it there (ADR-043) | The files the products share: network profiles, environment types, per-person variables, secret references and the names of keychain entries, snapshots, atomic writes. With its feature `secrets`, which only the core turns on, the system keychain and the programs that give a password. |
| `spelaionssh-core` | Everything that happens with a connection: terminal sessions, input groups, the file client and the transfer queue, port forwards, agent access and the audit. It does not depend on Tauri. |
| `spelaionssh-store` | The local SQLite file: audit entries, the workspace to restore, recent and pinned connections. |
| `spelaionssh-mcp` | The MCP server: tools over the core, with a non-interactive `Interaction`. |
| `apps/cli` | The `spelaionssh` binary: `check` for a team repository's CI, and `mcp`. |
| `apps/desktop` | The Tauri app and the React page: views over the core. |

Rules carried over from SpelaionDB (its `AGENTS.md`):

- The core does not depend on Tauri. The app, the CLI and the MCP server are thin adapters.
- All security lives in the core: host keys, secrets, agent access and the audit. Never in
  React or in a Tauri command.
- Concurrency with actors: tokio tasks that own their data and talk through channels.
- A lifecycle is one enum owned by the core, with its transitions in one place.
- Types that cross from Rust to TypeScript are generated, never written by hand.

## Key flows

**A team's folder (ADR-008, ADR-014)**
A team keeps its connections in a folder of a git repository: one TOML file per connection
and per network profile, directories as folders, a reviewed `known_hosts`. Those files hold no
secret. What differs per person is named: `${user.name}` is replaced from that person's own
`user.toml`, and a password is a reference (`keychain:<name>`, `prompt`, the team's secret
manager) whose value is read only when connecting. `spelaionssh-config` loads each team folder
with the personal layer on top; no folder sees another's.

Nothing from a team folder is used until the user trusts it, and trust is pinned to content:
the user's directory keeps a snapshot of every item, and an item that changed or is new after
a pull is shown field by field and must be accepted before a variable is replaced, a secret
read or a command run. The first time, every value this person has not given is asked for
together. `spelaionssh check` runs the same loading in the repository's CI, with no trust and
no keychain, and refuses passwords, private keys and agent access.

**Opening a session**
1. `spelaionssh-config` resolves the connection: its trust (above), inheritance from its
   folders, its variables, its route (hops and proxy) and its secret references.
2. The core asks the transport for the route. Each hop authenticates in order; a prompt
   (unknown host key, passphrase, password, one-time code) goes through the `Interaction`
   trait, which the desktop answers with a dialog and the MCP server refuses.
3. On the target's connection the core opens a session channel with a PTY and a shell (SSH),
   or runs Telnet's negotiation on the stream.
4. The session is an actor in the core with one lifecycle enum: connecting (with the hop),
   connected, disconnected (with the reason), failed. It owns the channel, a bounded buffer of
   recent output, a copy of the screen kept by a terminal parser (ADR-020) and the list of
   views attached to it.

**Bytes between a session and the screen (ADR-005)**
Output goes from the session's actor to each attached view as raw bytes over a Tauri channel,
in batches, never as JSON text. The view (xterm.js) acknowledges what it has drawn; a view that
falls behind makes the actor stop reading from the network, so the server slows down instead of
the app growing. Input goes the other way as bytes through a command. Nothing about a session
lives only in the page: the page can be reloaded, closed or moved and the session goes on.

**Windows, tabs and panes (ADR-004)**
A window is a view. Its layout (tabs, their panes, which session each pane shows) belongs to
the page and is saved through the core. Moving a pane to another window detaches one view and
attaches another to the same session: the new view first receives the session's buffered
output and, on top, the core's copy of the screen, then the live stream (ADR-020). The session
never notices. Of the views of a session only one, the one the person is in, speaks to the
program: the others' terminals answer its queries too, and those answers are dropped. Closing
the last view of a session asks before ending it.

**Multi-input (ADR-009)**
An input group is a set of sessions held by the core. Input written to one member is written
to every member by the core, so it works across windows and is one place to test. The page
only shows membership and sends the join and leave commands. Input from an agent is never
broadcast.

**Files (ADR-010)**
The file client opens the SFTP subsystem on another channel of the session's SSH connection:
no second login. Listing and metadata are requests to the core; file contents never pass
through the page. Transfers are jobs in a queue owned by the core, each with its own lifecycle
enum, progress events, cancel and resume. Where the server has no SFTP subsystem the client
falls back to SCP with listings through the shell.

**Containers and pods (ADR-015)**
A container or a pod's container is one more kind of session. For Docker and Podman the core
runs the host's own command on exec channels of the SSH connection to that host: a listing is
a command whose output the core reads, a shell is `exec` with a PTY, logs are a followed
command. For Kubernetes the core runs `kubectl` with the user's kubeconfig, on the user's
machine through a local pseudo-terminal, or on an SSH connection that has it. Names are
checked and passed as arguments, never pasted into a shell line. From there on it is a
session: views, panes, input groups (every pod of a workload at once), the file explorer,
team folders and agents work as for a server.

**Port forwards**
A forward is a job owned by the core on a connection: local and dynamic ones listen on
`127.0.0.1` and open `direct-tcpip` channels; remote ones ask the server to listen. A forward
can hold a connection open without a terminal.

**An agent runs a command (ADR-011)**
1. The MCP client starts `spelaionssh mcp`. It loads the same configuration as the app.
2. `list_connections` returns only connections with agent access turned on.
3. `run_command` checks the capability in the core, opens (or reuses) the route with a
   non-interactive `Interaction`, and runs the command on its own channel, without a PTY: the
   result is the output, the error output and the exit status, bounded in size and time.
4. The core writes the audit entry before returning. The app's audit view reads the same
   store.

## Where state lives

| State | Owner |
|---|---|
| A team's connections, folders, routes, host keys | TOML files and `known_hosts` in the team's git repository |
| Personal servers, per-person variables (`user.toml`), personal network profiles | The brand's personal folder, shared with SpelaionDB (ADR-017) |
| Trust and the snapshots of each team folder, agent access | `ssh/` in the personal folder; a repository cannot write them |
| Secrets | The system's keychain or the team's secret manager, by reference; never a repository |
| Accepted host keys | The app's own `known_hosts`, beside the user's and the team folder's |
| Live sessions, transfers, forwards, input groups | Actors in `spelaionssh-core` |
| Screen contents and scrollback | The view (xterm.js); a view that attaches is rebuilt from the core's buffer (history) and its copy of the screen (ADR-020) |
| Window layout, recents and pins, audit | `spelaionssh-store` (SQLite) |
| Preferences | A TOML file in the personal directory |

## What phase 0 must prove

Four experiments, each recorded in the conditional ADRs it decides. They run at the same time
as the repository's start (workspace, CI, test environment, rules for agents), which does not
depend on them; the rest of v0.1 waits for the experiment it depends on (ADR-016).

1. **Terminal in the three webviews.** xterm.js with its WebGL renderer, fed raw bytes over a
   Tauri channel, on WebView2, WKWebView and WebKitGTK: throughput, typing latency and memory
   with many sessions. This is the largest risk to "fast" (ADR-002, ADR-005).
2. **One connection, three uses.** Through two hops with `russh`: a shell with a PTY, the SFTP
   subsystem and a `direct-tcpip` forward at once on the same connection (ADR-003, ADR-010).
3. **Sessions that survive their window.** A view moves between two windows without the
   session reconnecting; memory per extra window; launch time (ADR-004).
4. **Headless agent.** `spelaionssh mcp` runs a command through two hops with an agent key and
   refuses an unknown host key without prompting (ADR-011).

Where it stands (2026-12-03, SSH-8): experiments 1, 2 and 4 met their conditions, and ADR-003,
ADR-005, ADR-010 and ADR-011 are confirmed. Experiment 3 ran on Windows, in WSL and on a macOS
runner; its real Linux machine is still owed (SSH-141), so ADR-002 and ADR-004 stay
conditional, and with it whether PERF-3 changes for Linux. `spikes/` stays until then: that run
uses `spikes/windows`, and SSH-112's run on the same machine uses `spikes/terminal`.
