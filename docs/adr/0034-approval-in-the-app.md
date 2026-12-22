# ADR-034: The app approves an agent's commands only on servers where the person turns it on

- **Status:** Accepted
- **Date:** 2026-12-09
- **Accepted by the owner:** 2026-12-09, in chat
- **Amends:** ADR-011 (the second item of "Not in the first release" is decided here; the
  first, agents' own shells, is ADR-028), ADR-007 (what "the MCP server's implementation
  refuses every question" leaves out) and, through them, MCP-4
- **Amended by:** ADR-039 (the person may ask to approve every agent's write, in containers and
  pods too; the wait is theirs to set; a system notification; access checked again after an
  approval)

## Context
ADR-011 leaves **approval in the app** out of the first release: the person approves each of
an agent's commands in a running SpelaionSSH before it runs. It named the cost: a channel
between `spelaionssh mcp` (a process the agent's client starts, which works with the app
closed) and a running app. No such channel exists. ADR-011's "Revisit if" is that people ask
for approval more than they ask for the server to work without the app.

What stands today, and what this would change:
- **MCP-4** says the server "never prompts"; `docs/mcp-security.md` has "It never asks, and
  never asks through the client"; ADR-007 routes everything that needs a person (a host key,
  a passphrase, a password, a one-time code) through `Interaction`, and the MCP server's
  implementation refuses every question. Approval makes a call wait for a person, so it
  amends all three, and must not become a way round them.
- The boundary is the server account's own permissions (MCP-6, the threat model): approval is
  a second look where the person wants one, not a list of allowed commands.
- Every call is audited before its result (MCP-5).

## Decision

### Off by default, turned on per server
- In the agents page or `ssh/agents.toml` (`approve_in_app = true`): every `run_command` and
  `write_file` on that server waits for the person to approve it in a running SpelaionSSH,
  and so does `send_input` if ADR-028 is accepted. Reading (`list_directory`, `read_file`,
  `read_screen`) is not asked: it does not act on the server. Nor are `open_shell` and
  `close_shell`: opening runs nothing the agent chose, and closing ends only the agent's own
  shell.

### What the channel carries, and what it never carries
- **Only "may this call run", and its answer: approve or refuse.** Never a host key, a
  passphrase, a password, a one-time code or any other question of `Interaction`: the MCP
  server's `Interaction` still refuses every question (ADR-007), and what needs the person
  is still refused with what to do in the app (MCP-4). MCP-4 reads, once this is built: "It
  never prompts for anything but the approval of a call, on a server where the person turned
  approval on, in the app".
- It never asks through the agent's client (no MCP elicitation), as before.

### The local endpoint, and who proves what
- The app opens it while it runs: a named pipe on Windows, a Unix socket in the personal
  folder elsewhere. Never a network listener; the pipe refuses remote clients.
  `spelaionssh mcp` connects to it only for a server that needs approval.
- **The endpoint answering "approved" is the whole barrier, so each side proves it holds a
  key.** When the app starts, it writes a new random key to a file in the personal folder,
  readable only by the person, and removes it when it quits. On connecting, each side sends
  a random challenge and answers the other's with an HMAC of it under the key; the key never
  crosses the endpoint. `spelaionssh mcp` sends nothing of the call before the endpoint has
  proved it holds the key, and every request and answer after that carries the request's id
  and an HMAC under the key, so an answer cannot be replayed for another request or forged by
  whoever reaches the endpoint.
- **Why a key, not the pipe's permissions.** A named pipe's default security grants read
  access to the Everyone group and the anonymous account (Microsoft Learn, "Named Pipe
  Security and Access Rights"), and another user of the machine could create the pipe's name
  first. Narrowing a pipe's security takes a security descriptor, which `tokio` offers only
  as an `unsafe fn` (`ServerOptions::create_with_security_attributes_raw`), and the workspace
  forbids `unsafe` (ADR-001). The key stays in safe Rust and holds on every system. The app
  also creates the pipe as its first instance (`first_pipe_instance`): if the name is taken,
  someone else holds it, and the app says so on its agents page instead of answering there.
- Another program running as the person can read the key: that is out of scope, as the
  threat model already says of the machine the server runs on.

### What the person sees
- The server, the agent's client as it named itself, and exactly what would run or be sent
  (the command, the file's path and size, the text and keys), with Approve and Refuse. One
  request at a time per server; nothing is approved for a while or for a pattern ("approve
  all like this" is a list of allowed commands, which ADR-011 says is not a barrier).
- **For `send_input`, the shell's screen.** No window shows an agent's shell (ADR-028), so
  `y` and Enter mean nothing without the question they answer. The request carries that
  shell's screen copy as text, as `read_screen` returns it, shown read-only and marked as
  coming from the server. The approval holds for that screen: if the shell's screen changed
  before the person answered, the input is not sent and the agent is told the screen
  changed; it may ask again. A screen that never holds still (`top`) cannot take approved
  input, and `close_shell` ends it.
- **The dialog cannot be answered by a key the person was already typing.** It has no default
  button and takes no focus from the terminal; Enter, Space or Escape typed into the terminal
  never answer it; Approve and Refuse take a click, or the focus moved to them on purpose.
  When the window is not in front, the app draws the person's attention to it as the system
  allows, without taking the keyboard.

### No app, no approval; a call withdrawn runs nothing
- When no app answers, or the person does not answer within two minutes, the call is refused
  with what to do ("open SpelaionSSH to approve agents' commands on this server"). It never
  falls back to running.
- **When the agent's client gives up first**, the request is withdrawn: the client cancels
  the call (MCP's `notifications/cancelled`, whose receiver should stop the request and send
  no response), or closes the server's input. The dialog closes, the audit records the
  request as withdrawn, and an approval that arrives afterwards runs nothing:
  `spelaionssh mcp` checks that the request is still open when the approval arrives, and
  runs the call only then. A client that stops waiting without saying so cannot be told
  apart from one still waiting; what the person approved then runs, and its result goes to
  the client as any other.
- **The core decides and records**: the request, the answer (approved, refused, timed out,
  withdrawn) and who answered are audited before the result, in the core of
  `spelaionssh mcp`; the app only shows the question and carries the answer back. A refusal
  is a result like any other.

## Alternatives considered
- **Approval for every server, or as the default.** Rejected: ADR-011 chose a server that
  works without the app, and asking for everything trains the person to approve without
  reading. Per server, where the person wants a second look (a production server), it is a
  real check.
- **Approval through the agent's client (MCP elicitation).** Rejected, as in ADR-011: a
  client may run with every approval turned off, and its question is not the person checking
  it in the app.
- **Trust the pipe's permissions instead of a key.** Rejected: the default lets other users
  read it, and narrowing it needs `unsafe` (above).
- **Carry `Interaction`'s questions through the same channel** (a host key or a passphrase
  answered in the running app). Rejected here: it would make the MCP server ask for secrets,
  which MCP-4 and ADR-007 keep out. A decision of its own if people ask for it.
- **No shells under approval** (a server with `approve_in_app` gets no interactive shells).
  Simpler, but it takes shells away exactly where the person looks hardest; showing the
  screen answers the problem instead.

## Consequences
- MCP-4 changes as above; `ssh/agents.toml` gains `approve_in_app` (the person's own file,
  not shared with SpelaionDB). The agents page shows it.
- `docs/mcp-security.md`'s "It never asks" gains the exception and a claim, with its test,
  for each rule above; the tests try to get an unapproved call through: no app, a closed app
  mid-request, a timeout, a cancelled call approved afterwards, a second request racing the
  first, an endpoint without the key, a forged or replayed answer, a changed screen.
- The app gains a local endpoint and a dialog that can appear while it runs; its absence
  never makes an agent's call run.

## Revisit if
People turn approval on for every server (a sign it should be a default, or that it is being
used as a list of allowed commands), or ask to answer host keys and passphrases for agents in
the running app.

## What the owner decides
1. Whether approval in the app is built now as a per-server opt-in, or kept out until people
   ask for it (ADR-011's "Revisit if").
2. The number: 2 minutes to approve.

## Items that follow (in Backlog, "Needs: SSH-66")
- SSH-217: approval in the app, the local endpoint and its key, the dialog, the per-server
  switch and the refusal when no app answers, with tests that try to get an unapproved call
  through.
