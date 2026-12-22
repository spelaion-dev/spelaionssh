# Architecture decision records (ADR)

Each ADR records a decision, why it was made and what would make us revisit it. The format and
the rules are SpelaionDB's.

- **Accepted**: decided by the owner; it overrides any other note or conversation.
- **Conditional**: accepted, and depending on an experiment (the four of phase 0 in
  `../architecture.md`, or the one the ADR names); the ADR records the result as its evidence.
- **Proposed**: written, waiting for the owner's yes. Work that depends on it does not start.

To change a decision the old ADR is not edited: a new one is written that supersedes it, and
the old one is marked **Superseded by ADR-XXX**. An agent may write an ADR; the owner accepts
it by approving its pull request (ADR-016).

ADR-001 to ADR-016 were accepted by the owner on 2026-12-01, ADR-017 to ADR-021 on
2026-12-02, and ADR-022 and ADR-023 on 2026-12-03.

| ADR | Decision | Status |
|---|---|---|
| [001](0001-core-boundary.md) | Core in Rust, independent of the shell; security lives in the core | Accepted |
| [002](0002-desktop-shell.md) | Desktop shell: Tauri 2 + React, with SpelaionDB's interface rules; translated from the first screen | Accepted, conditional (phase 0: 3; 1 confirmed) |
| [003](0003-in-process-ssh.md) | In-process SSH with `russh`, in a transport crate of our own started from SpelaionDB's (one connection per server up to its limit of sessions, amended by ADR-021) | Accepted (phase 0: 2, confirmed) |
| [004](0004-sessions-and-views.md) | Sessions live in the core; windows, tabs and panes are views (what an attaching view receives superseded by ADR-020) | Accepted, conditional (phase 0: 3) |
| [005](0005-terminal.md) | Terminal: xterm.js fed raw bytes with backpressure; replay buffer in the core ("the core never parses escape sequences" superseded by ADR-020) | Accepted (phase 0: 1, confirmed) |
| [006](0006-routes.md) | Routes: ordered hops, one proxy, an external command as escape hatch (how a connection names its route amended by ADR-017) | Accepted |
| [007](0007-host-keys-and-prompts.md) | Host keys and prompts: `known_hosts`, first-use confirmation, a changed key blocks (which types are asked, a known host gaining a new key and a pinned hybrid key not presented amended by ADR-029) | Accepted |
| [008](0008-configuration-and-secrets.md) | Configuration shared through git in SpelaionDB's `.spelaion/` folder: per-person variables, secrets by reference, nothing secret in a repository (its personal directory amended, and its schema given, by ADR-017) | Accepted |
| [009](0009-multi-input.md) | Multi-input: input groups owned by the core (what a group repeats amended by ADR-024) | Accepted |
| [010](0010-file-transfer.md) | Built-in SFTP with an SCP fallback; transfers are jobs in the core (how many at once amended by ADR-021) | Accepted (phase 0: 2, confirmed) |
| [011](0011-mcp.md) | MCP: standalone `spelaionssh mcp` over stdio, access per connection and capability, audit (an agent proposing new connections amended by ADR-035; what a call is amended by ADR-036) | Accepted (phase 0: 4, confirmed) |
| [012](0012-telnet.md) | Telnet as a second session kind over the same routes | Accepted |
| [013](0013-local-storage.md) | Local SQLite for the audit, the workspace and recents | Accepted |
| [014](0014-team-folders.md) | Team folders: trust pinned to content, shared host keys, onboarding, `spelaionssh check` | Accepted |
| [015](0015-containers-and-pods.md) | Containers and pods are sessions, reached with `docker`, `podman` and `kubectl`; a local shell too | Accepted; experiment passed on Windows and Linux (SSH-91) |
| [016](0016-license-repository-and-process.md) | Apache-2.0, public repository, CI as the reviewer, owner's approval for security files and ADRs, Plane | Accepted |
| [017](0017-configuration-schema.md) | The schema of the configuration files, in the folders SpelaionDB already uses: `servers/`, shared network profiles, the brand's personal folder (amends ADR-006 and ADR-008; how a built-in environment type is named amended by ADR-027) | Accepted |
| [018](0018-external-tools.md) | External tools: a server opens in another program (RDP, VNC, a browser, the person's own), through its route; only the person chooses a program | Accepted |
| [019](0019-legacy-algorithms.md) | Legacy algorithms: off by default, turned on per server, never used silently | Accepted, conditional (SSH-130) |
| [020](0020-screen-copy-and-view-input.md) | The core keeps each session's screen and rebuilds a view from it; one view at a time speaks to the program (supersedes parts of ADR-004 and ADR-005) | Accepted |
| [021](0021-session-limit.md) | When a server refuses one more session: ask the person before a second connection of the same route; two transfers at once per connection; agents are refused (amends ADR-003 and ADR-010; a typed password on the second connection amended by ADR-025) | Accepted |
| [022](0022-commands-on-an-ssh-exec-channel.md) | A command for an SSH exec channel: a fixed program, names checked against an allowlist (no leading `-`), paths as single-quoted words after `--` once a fixed probe showed the server's shell reads them as POSIX, nothing else of the person's input, secrets on standard input; hostile-name tests for every item (clarifies AGENTS.md's "never part of a command line" over SSH) | Accepted |
| [023](0023-encrypted-export.md) | Personal servers, their folders, profiles and passwords move between machines in a passphrase-encrypted file (Argon2id, AES-256-GCM), secrets back to the keychain | Accepted |
| [024](0024-terminal-answers-and-input-groups.md) | An input group repeats what the person typed: the core keeps from the group the answers to queries the program is waiting for, noted by its copy's parser (amends ADR-009) | Accepted |
| [025](0025-typed-password-for-a-servers-other-connections.md) | A password typed for a server is kept in memory while a connection it logged in is up, and answers the same hop of the same server's other connections the person opens (the files on another port, a second connection); never another server, never an agent; "Lock keys" forgets it (amends ADR-021) | Accepted |
| [026](0026-no-winrm-sessions.md) | No WinRM session kind: Windows servers are reached by SSH (OpenSSH Server), or through the person's own external tools (ADR-018) for RDP and `Enter-PSSession`; agents get no WinRM | Accepted |
| [027](0027-built-in-environment-type-names.md) | A built-in environment type's name (`dev`, `test`, `prod`) is worded in the interface's language when no file names it otherwise; a name a file writes is shown as written; the shared file does not change (amends ADR-017) | Accepted |
| [028](0028-agent-shells.md) | Agents get shells of their own, as a fourth capability off by default, on SSH servers only: a terminal of the MCP process that no window shows, with none of the server's `[session]` settings (no agent or X11 forwarding, no login commands), an input's text audited only when it came back on the screen (amends ADR-011) | Accepted |
| [029](0029-post-quantum-host-and-user-keys.md) | Post-quantum hybrid keys (`ssh-mldsa44-ed25519`): a new host is asked for one first; a host with a pinned hybrid key is asked for it alone, and its absence blocks like a changed key; a known host gains one only by proving it, added by the person beside the old line; nothing hybrid is written to the shared `known_hosts` until SpelaionDB verifies it; the padlock keeps the key exchange's colour and lists the host key and the person's login; the key generator offers one, Ed25519 staying the default (amends ADR-007 and AUTH-10) | Accepted, conditional (SpelaionDB's change) |
| [030](0030-dragging-files-out-to-the-file-manager.md) | A server's files are dragged out to this machine's folders through the explorer's local pane, never onto the system's file manager: a native drag needs a file on disk before it starts and never says where it went; FILE-3 loses "to the system's file manager" (amends `docs/product-spec.md` FILE-3) | Accepted |
| [031](0031-snippets-in-team-folders.md) | A team folder's snippets live in its `snippets/`, pinned by trust with their names, with no control character, no keys and no buttons; a value the person did not write (a team server's, a container's or a pod's name) goes into any snippet's line only from a fixed set of characters; an agent never gets a snippet (amends ADR-017) | Accepted |
| [032](0032-system-lists-of-servers.md) | The pinned and recent servers reach the Windows jump list through a signed package identity and WinRT once the project has a code-signing certificate, and the macOS dock menu once Tauri offers one; no `unsafe` in the workspace and no crate added to call the system's `unsafe` APIs for either; Linux has no such list; an entry opens a known server by its key through the page's path | Accepted |
| [033](0033-one-dmg-per-mac-architecture.md) | macOS ships one dmg per architecture (Apple Silicon, Intel) instead of the universal dmg, each held to PERF-2's 20 MB; updates follow the architecture | Accepted |
| [034](0034-approval-in-the-app.md) | The app approves an agent's commands only on servers where the person turns it on; the MCP process and the app prove a key to each other over a local endpoint that carries only approve or refuse, never a host key or a secret; with no app, no answer or a withdrawn call, nothing runs (amends ADR-011, ADR-007 and MCP-4) | Accepted |
| [035](0035-agents-propose-connections.md) | Agents propose new connections, never write, edit or remove one: a batch of up to 100 SSH or Telnet servers with an allowlist of fields (no secret, nothing that runs a program, a key and a route by name only, no `${env:…}`), stored in the local store and written to the personal folder only once the person accepts them in a review that flags what each would inherit; off by default, access stays off, host keys stay the person's (amends ADR-011, MCP-3 and MCP-5; adds MCP-9) | Accepted |
| [036](0036-auditing-tool-calls-that-do-not-decode.md) | A `tools/call` whose arguments do not decode is audited as refused with its tool's name and a fixed reason, never the arguments, through an extractor of our own; a call of a tool that does not exist is audited with no name; a message that is not a request the server answers as a call is not audited (amends ADR-011) | Accepted |
| [037](0037-snap-layouts-on-the-maximise-button.md) | Windows 11's snap layouts flyout on the title bar's maximise button waits for Tauri, `tao`, `wry` or WebView2 to offer a way with no `unsafe` code of the project: no crate of our own or third party's that answers `HTMAXBUTTON` through `unsafe` calls (ADR-032's rule), and no synthesised Win+Z; Win+Z and edge snapping still work | Accepted |
| [038](0038-clearing-the-agents-audit.md) | The person may clear the whole agents' audit from the app, asked once with how many calls and from when to when; a record of the clearing is written in the same transaction and never goes, the store refuses a deletion without one, and no MCP tool or CLI command clears it (amends ADR-013) | Proposed |
| [039](0039-read-only-agents-and-approving-every-write.md) | One switch makes every agent read-only (every command, written file and agent shell refused, reading as given) and another asks before every agent's write, in containers and pods too; access is checked again after an approval; the person sets the wait, 10 seconds to 10 minutes; a notification never shows the command and the window is never raised (amends ADR-011 and ADR-034) | Proposed |
