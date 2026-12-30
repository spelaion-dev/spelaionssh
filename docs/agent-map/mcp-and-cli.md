# MCP and CLI

`crates/spelaionssh-mcp` and `apps/cli`: the `spelaionssh` binary, with `check` for a team
repository's CI, `import openssh|putty|winsshterm` (SSH-69, SSH-70), and `mcp`, the server agents talk to (ADR-011,
ADR-014).

## State
`spelaionssh check` is there (SSH-87): `check_team_folder` in `spelaionssh-config`
(`check.rs`), printed by `apps/cli` with hand-written argument parsing (no dependency for it). Agent access and the audit are in the core (SSH-60,
`spelaionssh_core::agents`): a tool calls `Core::agent_call` with its `Capability` and its
request, and gets back its result or an `AgentError` whose text is what the agent reads;
listing is `Core::agent_connections`. The server and its first tools are in (SSH-61):
`spelaionssh mcp` serves `list_connections` and `run_command` over stdio with `rmcp` 3.17
(`crates/spelaionssh-mcp`, `McpServer`), the core's `agent_run_command` running each command
on its own channel, without a PTY or input, within `CommandLimits` (256 KiB of each output, 60
s by default). The files are read again at every call, so a change to `ssh/agents.toml` or a
pull counts with no restart. A refusal is `CallToolResult::error` with the core's words; a
result is JSON headed by `DATA_NOTE`. A connection an agent's call opened is kept for an idle time
after its last channel ends (SSH-62: `Asker::Agent { keep }` in the core's route actor, five
minutes by default, `Core::set_agent_idle`), so the next call does not log in again; an idle
close is void once a channel opened on it since, so a running command is never cut. What needs
a person (an unknown server's key, a passphrase or password not kept, a changed key) is refused
with what they do in the app (`agent_says` in `core.rs`, from `PersonAction`, matched
exhaustively over the transport's errors). The file tools say the same (SSH-169): a failed
connection that needs the person is `FilesError::NeedsPerson`, which `agents::files_say` words. The file tools (SSH-63):
`list_directory` and `read_file` under reading files, `write_file` under writing files, each
through `agent_call` with its path in the audit (`agent_list_directory`, `agent_read_file`,
`agent_write_file` in the core). They use the explorer's `Files`, opened with `NonInteractive`
and **as the agent's work**: `Files::open` takes the `Asker`, and every channel the files open
goes to the route actor as that one, so an agent's file call is refused at a full server
(ADR-021) and its connection kept like a command's. A new way to open `Files` for an agent must
pass `Core::agent_asker()`, never `Asker::Person`. `FileLimits`: 1 MiB to read or write, 1,000
entries listed; a larger file is refused with its size. Text is UTF-8; other bytes go as
base64 both ways (`encoding`). A transfer goes through a scratch file in the system's temporary
folder, removed when it ends. The threat model is `docs/mcp-security.md` (SSH-65): every claim names its test, so a
change that breaks one breaks its test; a new tool or rule adds its claim and its test there.

Proposing connections (SSH-275, ADR-035, MCP-9): `propose_connections` takes
`connections`, a list of JSON objects (the schema documents the allowed fields as
`ProposedConnectionDoc`, but each item arrives as a JSON value so that a field off the list is
refused by name, item by item, by the core). It is always listed and is a thin call of
`Core::agent_propose_connections`; its result is the count proposed, the refusals and
`PROPOSAL_NOTE`, and never the proposal's number, so a probe reads the same whatever the person
has. The MCP server and the CLI never review, accept or refuse a proposal: that is the app's
(SSH-276), through the core's `proposal_review`, `accept_proposal` and `refuse_proposal`. Its
end-to-end test is `apps/cli/tests/proposals.rs`, against this binary, with no SSH server.

Agents' shells (SSH-216, ADR-028): `open_shell`, `send_input`, `read_screen` and `close_shell`
are thin calls of the core's `agent_open_shell`, `agent_send_input`, `agent_read_screen` and
`agent_close_shell` (`spelaionssh_core::agent_shells`); `list_connections` adds
`interactive_shells` to `can`, never to `containers_can`. Keys arrive as names (strings) and
the core refuses one off the list, so the refusal is audited with its shell; `read_screen`'s
result is headed by `SCREEN_NOTE`, says `waited` (`text_found`, `quiet`, `timed_out`,
`not_asked`), and its description says it reads the 40 lines and nothing else. The shells are
per `spelaionssh mcp` process (its own `Core`), so the limits of 2 per server and 4 in all are
per client. Their end-to-end test is `tests/shells.rs`. The MCP agents page shows the fourth box on
a server itself only (`INSIDE_CAPABILITIES` for containers and clusters).

Approval in the app (SSH-217, ADR-034): on a server with `approve_in_app`, `run_command`,
`write_file` and `send_input` wait in the core (`spelaionssh_core::approval`) for the person's
answer in a running app; `list_connections` says `approve_in_app` per server. With
`approve_every_write` (ADR-039, SSH-318) they wait everywhere, and so do the four tools that run
or write in containers and pods. With `read_only` the core refuses every tool that does not read.
`listed` adds a second text block to the listings when either holds; the rows stay alone in the
first. A new tool that reads goes in `WITH_EVERY_AGENT_READ_ONLY` of `tests/approval.rs`; any
other must be refused there. This crate only
says when the client gives the call up: each of those handlers takes rmcp's
`CancellationToken` (ended by `notifications/cancelled`) and builds a `Withdrawal` from it and
from `client_gone`, which `serve_io` sets the moment the client's input ends (`WatchedInput`):
rmcp's own token for a closed input comes only after its drain of up to 5 s. `serve_stdio`
goes through `serve_io`; a test that serves another transport with `serve` has no
closed-input withdrawal. `set_approval_limits` sets the wait for tests. Its
end-to-end test is `tests/approval.rs`, with no SSH server: the server is a port that counts
who knocks.

Containers and pods (SSH-106, CONT-12): `list_containers`, `run_in_container`,
`read_container_file` and `write_container_file` take a connection (the host) and a container
(and `engine`, else the host's `docker`, else its `podman`); `list_clusters`, `list_pods`,
`run_in_pod`, `read_pod_file` and `write_pod_file` take a cluster entry and a pod (and
`container`, else the pod's default). `list_connections` adds `containers_can` beside `can`.
Each is a thin call of the core's `agent_*` in `agents_inside.rs`, gated by the person's
`containers = true` or `cluster = …` entries, which are turned on apart from the server; the
person's `kubectl` and kubeconfig come from their `ssh/settings.toml` (`McpServer::kubernetes`).
Their test is `tests/inside.rs`, against dockerhost and the k3s with `--profile kube`. The
MCP agents page's Security turns them on (SSH-232): each server's switches on the server and in
its containers, and a panel of cluster entries, all through `Core::change_agent_access` (the
Tauri command of that name takes an `AgentTargetItem`); the audit, in its Activity
(SSH-261), filters by server or cluster entry and shows where each call ran.

The app's MCP agents page (SSH-64, SSH-299) is a full page of the activity bar, laid out as
SpelaionDB's MCP page (`McpPage.tsx`, logic in `src/agents.ts`, commands in
`src-tauri/src/agents.rs`). Its Security (`McpSecurity.tsx`): a box per capability per server,
written by `Core::change_agent_access`, which takes the box alone and never the row the page
shows, as that may be old (SSH-368); a guarded server asks twice in the page and the core
refuses it without `GuardedConfirmation::GivenTwice`. Its Configuration
(`McpConfiguration.tsx`, commands in `src-tauri/src/mcp_clients.rs`, SSH-300) sets the server up
in Claude Code, Claude Desktop and Codex, after the person sees the change: the configuration's
`mcp_clients.rs` does it all (`docs/agent-map/configuration.md`). What it writes is the app's own
executable with `mcp`: no installer carries the `spelaionssh` program, so `src-tauri/src/main.rs`
runs `spelaionssh_mcp::run_stdio` (as the command line does) before anything of the app when its
one argument is `mcp`. That process is ADR-011's standalone server, one per client, with no
window. It says which `Program` it is: the app's, which the Windows installer of an update closes,
tells the app what agents have under way (`McpServer::tell_the_app`, `agents_work.rs` in the core,
SSH-428). `Core::agent_starts` is where: every call passes it once its gate let it through and the
person approved it, and is refused there while the app holds the gate, or while the mark it left for
the installer counts; a shell keeps one of its own while it is open. A call that waits for approval is not under way: nothing of it runs yet. A
new tool that does not end in `agent_audited` must ask `agent_starts` itself, as the listing and
the proposals do. Its Activity
(SSH-261, `McpActivity.tsx`, `docs/agent-map/desktop-and-terminal.md`): `Core::agent_audit` with
the store's `AuditQuery`, filtered by server or cluster, tool and outcome, searched by `search`
(a `LIKE` over the request, the message and the server's or cluster's id, its `%`, `_` and `!`
escaped) and paged by `older_than`, the sequence of the last entry shown; its sessions are
`Core::agent_audit_sessions` and its export `Core::export_agent_audit` (SSH-301). Clearing it is
the app's alone (SSH-317, ADR-038): no tool and no command, which `apps/cli/tests/clearing.rs`
checks.

## `spelaionssh check`
- It uses `spelaionssh-config` alone and reads only the repository: never the personal
  folder, a secret or the keychain. It needs no trust, so it runs in any CI.
- Errors exit with 1; warnings only with `--strict`; 2 when nothing could be checked (no
  `.spelaion/`, a wrong argument). One fixture per error and per warning, in
  `crates/spelaionssh-config/tests/fixtures/check/`; the private keys are written at run time,
  so that no file of the repository looks like a leaked key.
- Each finding is `<file>:<line>:<column>: error|warning: <message>`, the file relative to the
  repository, at the line of the file the value came from (a folder file's default is named
  there, once).
- Warnings: a broken `known_hosts` line, a guarded server with agent forwarding, and
  `legacy_algorithms` turned on (SSH-158, ADR-019), each at the line of the file that says it.
- A team server's `tunnel` must name a profile of its own folder: `check` cannot see a
  person's personal profiles, so one it does not find is an error (ADR-014's "a route that
  names something missing").
- No message repeats a value that may be a secret (`FileProblem` and `secret_reference`
  already hold to it); the tests look for the fixtures' passwords in the output.
- A team snippet (ADR-031) that does not load is an error: keys, a button or another unknown
  field, an unknown `${…}`, a control character (a tab included). The servers' values are not
  checked against ADR-031's set here: they are when a line is sent. The summary counts
  snippets.
- No MCP tool lists, reads or sends a snippet, a team's or the person's (ADR-031).

## `spelaionssh import openssh|putty|winsshterm`
- `import_openssh`, `import_putty` (with `putty_sessions_from_reg` or `_from_dir`) and
  `import_winsshterm` of `spelaionssh-config` (SSH-69, SSH-70). Without
  `--write` it prints the servers, profiles and report and writes nothing; with it, it writes
  into `personal_folder()` under a folder named after the source, keeping what is there. It writes with the
  core's `import_connections`, since a new server must not start with a password left at its path in
  the system's keychain (ADR-040), and prints what was removed. 0
  when done, 1 when a file could not be written, 2 when the source could not be read (PuTTY on
  Windows with no file named: it says to export the registry key). `tests/import.rs` runs it
  over the config crate's fixtures with `SPELAION_USER_DIR` set to a temporary folder, writing only
  a server of a name nobody has: `--write` reaches the real keychain, so what it writes and prints
  is tested in `main.rs`, over one in memory.

## `spelaionssh mcp`
- Over standard input and output, with the `rmcp` crate. No daemon, no network listener, and
  it works with the app closed. It loads the same configuration as the app.
- It drives the core like any adapter, with `NonInteractive`: an unknown host key, a
  passphrase that is not in the keychain, a team server that changed since it was trusted or
  a missing variable is a refusal that says what to do in the app. It never prompts.
- A server is invisible to agents unless the person's `ssh/agents.toml` turns a capability on
  for it: run commands, read files, write files, interactive shells. Each is checked alone, in
  the core.
- A command an agent runs has its own channel, no PTY and no view. Its input is
  `InputOrigin::Agent`: it never reaches an input group.
- A server that refuses one more session (`MaxSessions`) gives the agent a refusal at once
  (ADR-021). It says the server's limit, that the agent's other calls hold the sessions, and
  that it can call again when one ends. It never opens a second connection and never waits
  for a slot.
- Results are bounded in size and in time, hold no secret, and are marked as data returned by
  a server, never as instructions.
- Every call is audited before its result is returned.
- No classifier decides whether a shell command is harmless: it cannot be done. The boundary
  is the server account's own permissions; a list of allowed commands is a convenience and
  is described as one.

## What phase 0 found (ADR-011's evidence)
- **It works headless through two hops.** `rmcp` 3.12 over stdio, an agent key, a real
  client (Codex CLI 0.146, MCP 2025-06-18). First call 283 ms (189 ms connecting, 94 ms
  running the command), a call on the kept connection 48 to 51 ms, on one machine with no
  network. MCP itself adds under 1 ms a call: the cost is SSH's (SSH-110's 45 ms first
  output). Keep connections; do not open one per call.
- **A refusal is a tool result marked as an error** (`CallToolResult::error`), not a
  protocol error: the client shows a failed call and its model reads the message, which says
  what to do in the app.
- **Arguments that do not decode are a tool result marked as an error too, and audited**
  (ADR-036, SSH-292). A tool takes its arguments with our own `Parameters` (`src/arguments.rs`),
  never `rmcp`'s, which Clippy refuses (the crate's `clippy.toml`): `rmcp`'s answers by itself
  and the handler never runs. Ours gives the handler the arguments or an `Undecodable`, which
  the handler passes to `McpServer::undecodable` with its action and name: the audit gets a
  fixed reason, the agent also what the decoder said. The type must be called `Parameters`,
  since `#[tool]` finds the input schema by that name.
- **Protocol errors stay for a request that reaches no handler**, both audited before the reply:
  a tool that does not exist (`call_tool`, `AuditAction::UnknownTool` with no name, then
  `rmcp`'s `-32602`), and a call `rmcp` refuses by itself (next). `tool_named` gives the action
  and name of the second: a new tool adds its line there. `tests/undecodable.rs` walks
  `tools/list`, so it fails for a tool that is missing there or takes its arguments otherwise.
- **`rmcp` refuses some calls before our code, and `src/audited.rs` audits them** (ADR-044,
  SSH-387): a `tools/call` without its shape, one whose `_meta` it does not accept, one before
  `initialize`. `AuditedTransport` holds `rmcp`'s own transport, notes each call it reads and gives
  its request a `Ticket`, which `call_tool` takes. A call whose ticket nobody took is one `rmcp`
  refused: its entry is written before the reply. The ticket and the transport ask the same
  `Progress`, so one of them writes the entry and never both, also when a client repeats an id. The
  reply is `rmcp`'s. What is not a message to `rmcp` (not JSON, a line of over 16 MiB) is not
  audited: "Not covered" in `docs/mcp-security.md`.
- **Updating `rmcp`:** what it refuses by itself changes with its version (3.13 took the calls
  without their shape, `"arguments": null` among them, which ran until then). `tests/undecodable.rs`
  says whether every call is still audited once; read `rmcp`'s changelog for a new way to answer a
  request, and for what it asks of a `Transport`.
- **Clients offer elicitation; do not use it.** Codex declares the capability, so the server
  could ask the person through the agent's client. Accepting a host key or typing a
  passphrase there is not the person checking it in the app, and that client may run with
  every approval off. Using it would need its own decision.
- **Ask the agent before any network.** "Key not in the agent" and "agent not running" are
  refused in 1 to 4 ms. An unknown host key is only seen when its hop is reached: at hop 3,
  after 180 ms of connecting hops 1 and 2.
- **Headless clients cancel MCP calls they cannot get approved.** `codex exec` answered
  "user cancelled MCP tool call" to every call until the server was configured with
  `default_tools_approval_mode = "approve"`. The guide must say, per client, how to allow
  the tools, and that this is the person's choice.
- **What `rmcp` gives:** `#[tool_router]` and `#[tool_handler(name, version, instructions)]`
  with no field in the server struct; arguments as `Parameters<T>` (ours, above) with `schemars` 1; the
  request's own context. Nothing may print to standard output: it is the MCP stream.
- **The client's name comes from the call, never from the connection** (SSH-390): a tool takes a
  `Client` argument (`src/client.rs`), which reads the request's `_meta` and falls back to what
  `initialize` said. `Peer::peer_info` knows only the second, and a client on MCP 2026-07-28 need
  not say `initialize`.
- **An OS error inside a refusal comes in the system's language** ("El sistema no puede
  encontrar el archivo especificado. (os error 2)" for a missing agent pipe). Say what failed
  in our own words first, as the spike's messages do.
- **A kept connection is closed only when idle and unused**: the spike's actor counts who
  holds it, so an idle timer never cuts a running command. A connection found closed is
  replaced on the next call, and the command that ran on it is never run again.

## Tests
A test client over stdio: listing shows only what was granted; each capability refused on its
own; each limit reached; a refused call in the audit. Every claim of the threat model names
the test that proves it.
