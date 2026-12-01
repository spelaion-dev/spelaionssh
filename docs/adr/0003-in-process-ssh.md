# ADR-003: In-process SSH with `russh`, in a transport crate of our own

- **Status:** Accepted, conditional on phase 0 (experiment 2)
- **Date:** 2026-12-01
- **Decided by the owner:** 2026-12-01 (in process; the transport as a crate of this
  repository, started from SpelaionDB's)

## Context
WinSSHTerm wraps PuTTY and WinSCP, which exist only on Windows. Wrapping the system's OpenSSH
would work on the three systems, but it gives no control of the lifecycle, no channels shared
between the terminal, the file explorer and the forwards, and prompts that cannot be shown in
our own dialogs.

SpelaionDB already speaks SSH in process (`crates/spelaion-ssh`, its ADR-007): chained hops,
SOCKS5 and HTTP proxies, agents (OpenSSH and Pageant), OpenSSH and `.ppk` keys, certificates,
keyboard-interactive and `known_hosts`, with `russh` 0.65 on the `ring` backend, tested on
Windows against real bastions. Its crate ends in a local port for a database driver and never
asks a server for a shell; SpelaionSSH needs the authenticated connection itself, and SSH is
what this whole product is about: its transport will change far more often here than there.

## Decision
- SSH inside the process with `russh`. No external SSH program is needed or bundled.
- One SSH connection per target carries every use of it: the shell, the SFTP subsystem,
  commands and forwards are channels of the same connection.
- **The transport is a crate of this repository, `spelaion-transport`:** a route in, an
  authenticated connection to the target (or a byte stream to it, for Telnet) out. It has no
  dependency on the rest of SpelaionSSH, so another product can use it.
- **It starts from SpelaionDB's code**, not from nothing: the chain of hops, the proxies, the
  authentication methods and the host keys are copied from `crates/spelaion-ssh` at a named
  commit, without its local-port tunnel and its dependency on the driver API. The crate's
  README records the commit it came from and what was changed. Both are Apache-2.0.
- Its rules are SpelaionDB's: only `direct-tcpip` is asked of a hop, a changed host key
  blocks (ADR-007), nothing is reopened or re-run on its own.
- Whether SpelaionDB later depends on this crate by tag, instead of keeping its own copy, is
  SpelaionDB's decision, tracked there.

## Alternatives
- **Split `spelaion-ssh` inside SpelaionDB's repository and depend on it by tag:** one copy
  from the first day, but every change to the transport would go through another repository
  and its security owners, and the first SSH work here would wait for that change.
- **Write it from nothing:** it redoes what is already proven against real bastions.
- **Depend on `spelaion-ssh` as it is, through its local port:** a listening port per session
  and a second handshake.

## Consequences
- Until SpelaionDB decides, there are two copies of security code. A fix found in one must be
  taken to the other; the provenance note says where to look.

## Revisit if
Experiment 2 finds that a shell, SFTP and a forward cannot share one `russh` connection
through hops.
