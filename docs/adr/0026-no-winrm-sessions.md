# ADR-026: No WinRM sessions; Windows servers are reached by SSH, or in the person's own tools

- **Status:** Accepted
- **Date:** 2026-12-03
- **Accepted by the owner:** 2026-12-08, in chat
- **Settles:** the non-goal in `docs/product-spec.md` that left WinRM to SSH-90
- **Builds on:** ADR-003 (in-process SSH), ADR-012 (Telnet as a second kind of session),
  ADR-015 (the external programs allowed: `docker`, `podman`, `kubectl`), ADR-018 (external
  tools)

## Context
WinRM (PowerShell Remoting over WS-Management, ports 5985 and 5986) is how many Windows
servers are managed where OpenSSH Server is not turned on. SpelaionSSH reaches Windows through
SSH: a real terminal, SFTP, hops, keys, agents. The question is whether a third kind of session
is worth it.

What a WinRM session would be:

- **Not a terminal.** PSRP carries PowerShell's commands and their objects or text. There is
  no PTY, so full-screen and interactive programs do not run, and the screen copy (ADR-020),
  input groups (ADR-009, ADR-024) and the session log assume a byte stream it does not give.
- **Its own authentication:** NTLM or Negotiate, Kerberos, CredSSP, certificates. None of it
  is SSH's: no keys, no agent, no `known_hosts`; HTTPS certificates instead of host keys.
  ADR-007's rule that a changed host key blocks would need an equivalent for TLS.
- **No hops.** It would go through an SSH tunnel (a forward on the route) or a proxy.
- **Files through PowerShell**, not SFTP, so the explorer and the transfers queue (ADR-010)
  would need a second backend.
- **No usable client to build on:**
  - In process, it means writing WS-Management, PSRP and its authentication in Rust: a
    protocol stack the size of the SSH transport, with no mature crate.
  - Running `pwsh` instead breaks AGENTS.md's rule against external programs for sessions,
    beyond ADR-015's exceptions.
  - And it does not work everywhere: Microsoft says WSMan remoting from Linux and macOS no
    longer works with any supported distribution (it relied on OMI). The PSWSMan module that
    may make it work is not supported by Microsoft. On Unix it allows only NTLM/Negotiate or
    Basic over HTTPS, with no Kerberos.

What is on the servers:

- OpenSSH Server ships with Windows Server since 2019, as an optional feature.
- Windows Server 2025 installs it by default and leaves it turned off: Server Manager's
  "Remote SSH Access" turns it on.
- PowerShell 7's own remoting runs over SSH on every system.

The item asks how many of the users' Windows servers cannot run SSH. No one has counted: the
project has no users to ask yet. The owner may know their own estate's number, and this ADR
should be read against it.

## Options
1. **A WinRM session kind, in process.** Weeks of protocol and authentication code, a session
   kind that is not a terminal, and a second explorer backend. Every security rule would need
   a WinRM version: host trust, secrets, agents.
2. **A WinRM session kind through `pwsh`.** A new external program next to ADR-015's. It
   works only from Windows, and needs a local pseudo-terminal around a PowerShell prompt that
   is still not a remote terminal.
3. **No WinRM session kind.** Windows servers are reached by SSH where it can be turned on.
   Where it cannot:
   - RDP opens in the person's own client;
   - `Enter-PSSession` opens in the person's own PowerShell.

   Both are external tools (ADR-018): only the person chooses the program, and it goes
   through the server's route.
4. **Decide later.** Leave the non-goal open. The cost of keeping it open is small, but
   people keep asking the same question.

## Decision
**Option 3.** SpelaionSSH has no WinRM session kind.

- **The product spec's non-goal changes** from "in the first releases" to "WinRM is not a kind
  of session". Windows servers are SSH servers here.
- **For a Windows server without OpenSSH,** the way in is an external tool of the person's own
  (ADR-018). For example, PowerShell running `Enter-PSSession -ComputerName {host}`, or RDP,
  through the server's route like any external tool. The app documents such a tool as an
  example. It does not ship one that turns WinRM on, and it does not run `pwsh` for sessions.
- **Agents (ADR-011) get no WinRM access.** An external tool is the person's program, and
  agents never start one.
- **The help for Windows servers says how to turn on OpenSSH Server,** Server Manager's "Remote
  SSH Access" on 2025 and the optional feature on 2019 and 2022.

## Consequences
- No second authentication stack, no second explorer backend, and no session kind that
  breaks the terminal's guarantees (ADR-005, ADR-020) and input groups.
- Teams whose Windows servers cannot run SSH use the app for their tree, their routes and
  their RDP, and their own PowerShell for WinRM. That is worse than a built-in session, and it
  is accepted.
- Follow-up items:
  - the help text;
  - the example external tool for `Enter-PSSession` in ADR-018's documentation;
  - the spec's non-goal reworded.

## Revisit if
- Users' estates show many Windows servers where OpenSSH Server cannot be turned on, enough
  that an external tool is not enough.
- A maintained Rust WS-Management and PSRP client appears that works on all three systems.

If either happens, a new ADR would set:

- an in-process client;
- a session kind with a line console, apart from terminals;
- the route through an SSH forward;
- a TLS-certificate rule equal to ADR-007's;
- the explorer's second backend;
- agents off by default.
