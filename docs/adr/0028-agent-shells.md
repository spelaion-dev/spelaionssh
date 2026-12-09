# ADR-028: Agents get shells of their own, as a capability off by default

- **Status:** Accepted
- **Date:** 2026-12-09
- **Accepted by the owner:** 2026-12-09, in chat
- **Amends:** ADR-011 (the first item of "Not in the first release" is decided here; the
  second, approval in the app, is ADR-034)

## Context
ADR-011 leaves out of the first release **an interactive session for an agent**: a persistent
shell it types into and whose screen it reads, and asks for a decision of its own.
`run_command` runs one command on a channel with no terminal (MCP-3). Some work needs a
terminal: a program that asks before it acts (`apt` without `-y`, an installer, a `git`
merge), a REPL or a database client kept open between calls, `sudo` with a cached ticket, a
command whose environment comes from an earlier one (`cd`, `source`, `export`), a full-screen
program read as a screen (`top`, `journalctl -f`). ADR-011 named the cost: a terminal parser
in the core. **ADR-020 has since put one there**: every session's actor keeps a copy of its
screen with the `vt100` crate, the normal and the alternate one, the cursor and the input
modes. The copy keeps no history of its own (ADR-020).

What holds whatever is decided (the threat model, `docs/mcp-security.md`):
- **The boundary is the server account's own permissions.** An agent that may run commands
  can already do anything that account can. A shell does not widen that; it changes what an
  agent can drive (a program that asks), not what it can reach.
- An agent never sees the person's sessions, and its input is never repeated to an input
  group (AGENTS.md). Nothing the person typed is ever sent again.
- Agents reach no Telnet device: the core refuses one ("agents run commands over SSH only").
  A server's containers and a cluster's pods are turned on for agents apart from the server
  (CONT-12).
- It never prompts the person through the agent's client (MCP-4), and every call is audited
  before its result (MCP-5).

## Decision

### A fourth capability, `interactive shells`
- Beside run commands, read files and write files: off by default, turned on per server only
  in the person's own `ssh/agents.toml` or the app's agents page, and asked twice on a server
  of a guarded type (MCP-8), as the others. Run commands does not imply it, and it does not
  imply run commands.
- **SSH servers only.** No Telnet device gets it (agents reach none). A server's containers
  and a cluster's pods do not get it either: CONT-12 turns those on apart, and a shell in one
  needs a terminal for `docker` or `kubectl` on the person's machine (ADR-015), a decision of
  its own if people ask for it.

### The shell is the agent's, never the person's
- It is a session of the MCP process, on a channel of the agent's kept connection
  (ADR-011), with a fixed terminal type and size (120 by 40), not the server's `[terminal]`.
  No window shows it and none can attach to it; it is never in an input group; it never
  becomes a session the person sees, and an agent can never attach to, read or type into a
  session of the person's. The app's audit names it as the agent's shell on that server.
- **None of the server's `[session]` settings apply to it.** Those are what the person asked
  for in their own sessions, and some of them reach further than the server:
  - it never forwards the person's SSH agent (`agent_forwarding`): with it, an agent would
    hold the person's keys on that server and reach servers it was never given;
  - it never forwards X11 (`x11`);
  - it never sends the login commands (`login_commands`, TERM-11: sent after "each login the
    person asked for", and an agent's shell is not one);
  - it never starts the forwards that start with a session (`with_session`);
  - it runs no `command` and sets no `env`, and does not go to `start_directory`: it is the
    account's login shell, where the server starts one, and the agent types what it means.

  Each is a test that turns the setting on for the server and checks the agent's shell does
  not get it (the agent socket absent, no `DISPLAY`, no login command on the screen, no
  forward listening, no variable set, the login directory).

### Tools, all four audited before their result
- `open_shell(connection)`: opens one and returns its id. At most two open per server and
  four in all; one more is refused with the limit.
- `send_input(shell, text, keys)`: text as typed, and named keys from a fixed list (Enter,
  Tab, Escape, Ctrl+C, Ctrl+D, Ctrl+Z, the arrows, Page Up and Down, Home, End, Backspace,
  F1 to F12). Bracketed paste around text when the program asked for it. No raw escape
  sequences: a key that is not in the list is refused, and so is `text` holding a control
  character other than a newline (sent as Enter) or a tab.
- `read_screen(shell, wait_for, timeout)`: the screen copy as text (ADR-020), with the
  cursor's place and whether the alternate screen is up, marked as data from a remote server
  (MCP-7). It may wait until the screen holds a given text, or until it has not changed for a
  moment, up to a time limit, and says which happened. **It reads the 40 lines on the screen
  and nothing else**: the copy keeps no history, so output that scrolled off is gone from
  it. The tool's description says so, and that `run_command` is the tool for a command's
  output.
- `close_shell(shell)`.

### What the audit records of an input
- Each input: its size and what kind of keys, before `send_input` returns.
- **Its text only when the text came back on the screen.** Whether a program turned off echo (a
  password prompt) cannot be observed over SSH: the terminal's modes live on the server, the
  client sends them once when it asks for the terminal (RFC 4254, sections 6.2 and 8), and the
  server never tells the client of a change. So the core looks at what it can see: after
  sending, it waits, up to the time `read_screen` waits for quiet, for the text to appear in
  the screen copy at the place of the cursor where it was typed. If it did, the text is
  recorded. If it did not, or in doubt (a full-screen program, a prompt that echoes `*`, a
  screen that also changed elsewhere), only the size is recorded, as "input not shown on the
  screen". In doubt the text is never kept. Then the entry is written and the result returned.

### Bounded, and no secret of ours
- A shell idle for 10 minutes (no input and no read) is closed, and so is every shell of a
  connection that closes. **An open shell holds its connection**: the kept connection's own
  idle time (`Core::set_agent_idle`, five minutes by default) starts only once its last shell
  has closed.
- SpelaionSSH never types a secret into an agent's shell: no keychain password, no
  passphrase, no variable marked secret. A program that asks for a password in the shell
  (`sudo`) gets what the agent types, which is the agent's to know; the guidance says to give
  the agent's account what it needs without a password, or not at all.
- No recording or session log of an agent's shell beyond the audit (the person reads the
  audit, ADR-013). No reconnection: a shell whose connection drops is gone, and the agent is
  told; nothing it typed is sent again.

## Alternatives considered
- **No shells for agents** (keep `run_command` only). Simplest, but the work it cannot do
  pushes people to give agents their own SSH tools, outside the audit and the per-server
  access. Rejected, with the shell kept as narrow as above.
- **Let an agent attach to a session of the person's.** Rejected: it breaks "agents get
  nothing by default" for whatever the person has open, mixes the agent's input with the
  person's, and would put an agent's keys into input groups.
- **Open the agent's shell as the person's sessions are opened** (with the server's
  `[session]`). Rejected: agent forwarding alone would hand an agent the person's keys.
- **Record every input's text, or none.** Every text would put a password typed at a prompt
  into the audit (SEC-2); no text would leave the person unable to read what an agent did.
  The screen decides, and in doubt the text is left out.
- **Keep a history for agents' shells.** The screen copy has none by design (ADR-020), and a
  command's output already has `run_command`, bounded and whole. Not now.

## Consequences
- MCP-2, MCP-3 and MCP-8 gain the fourth capability and its tools; `ssh/agents.toml` gains
  `interactive_shells` (the person's own file, not shared with SpelaionDB). The agents page
  shows it.
- `docs/mcp-security.md` gains a claim, with its test, for each rule above, and the tests try
  to get around each: another server, a container, a raw escape or a control character in
  `text`, a fifth shell, reading a person's session, each `[session]` setting turned on, a
  password typed at a prompt that does not echo.
- If ADR-034 is accepted, a server that asks for approval asks it for `send_input` too, with
  the shell's screen shown (ADR-034 says how).

## Revisit if
Agents' shells are used mostly to work around a refusal of `run_command` (a sign the narrow
tools are wrong), or people ask for agents' shells in containers and pods.

## What the owner decides
1. Whether agents get shells of their own at all, and if so as the fourth capability above.
2. The numbers: 2 shells per server and 4 in all, 10 minutes idle, 120 by 40.

## Items that follow (in Backlog, "Needs: SSH-66")
- SSH-216: agents' shells, the capability on the agents page, the four tools, their limits
  and audit, with tests that try to get around each rule and their claims in
  `docs/mcp-security.md`.
