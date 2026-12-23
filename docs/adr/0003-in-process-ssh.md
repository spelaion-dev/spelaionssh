# ADR-003: In-process SSH with `russh`, in a transport crate of our own

- **Status:** Accepted (phase 0's experiment 2 met its condition: see "Phase 0 evidence")
- **Confirmed by the owner:** 2026-12-02
- **Date:** 2026-12-01
- **Decided by the owner:** 2026-12-01 (in process; the transport as a crate of this
  repository, started from SpelaionDB's)
- **Amended by:** ADR-021 (one connection carries every use up to the server's limit of
  sessions; past it, a second connection of the same route, only after asking the person)
- **Superseded in part by ADR-043** (2026-12-23): the transport stops being a crate of this
  repository and comes from `spelaion-dev/spelaion-common`, by version tag. The crate stays here
  until SSH-310, after 0.11.0. The text below is as it was accepted.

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

## Phase 0 evidence
Experiment 2 (SSH-2), run on 2026-12-01 and 2026-12-02. The "Revisit if" above did not
happen: **a shell with a PTY, the SFTP subsystem and a `direct-tcpip` forward share one
`russh` connection through two hops, all busy at once.** The code and how to run it are in
`spikes/ssh-hops/`; it is throwaway.

**How it was measured.** `russh` 0.65.4 on the `ring` backend and `russh-sftp` 4.0.0, built
in release mode. Three OpenSSH 9.7p1 servers (Alpine 3.20) in Docker: a target reachable only
from `bastion2`, reachable only from `bastion1`, the only one published. Each hop is an SSH
connection of its own over a `direct-tcpip` channel of the hop before it. The client ran on
Windows 11 (Ryzen 9 5900X, Docker Desktop on WSL2), and again on Linux in a container on the
bastions' network. Everything is on one machine: **there is no network latency or loss in
any figure.** Times are medians of 20 runs unless they say otherwise; negotiated on every hop:
`curve25519-sha256`, `chacha20-poly1305@openssh.com`.

**The three uses at once.** For 5 seconds, on the target's connection through both bastions:
SFTP read at 106 MiB/s; 183 round trips of 1 KiB through the forward to an echo service on
the target's loopback, each compared byte for byte (median 7.2 ms, worst 32 ms); and 90 keys
typed into the shell, each waiting for its echo (median 7.9 ms, worst 27 ms). A command on a
fourth channel showed the target serving it all from one connection and one session process.
The same passed with the key held by the Windows OpenSSH agent, by Pageant and by a Linux
`ssh-agent`.

**Authentication.** Every method authenticated at the three hops.

| Method | Whole route | Notes |
|---|---|---|
| Ed25519 key | 173 ms | |
| RSA 3072 key | 189 ms | `rsa-sha2-512`, the hash the servers announce |
| Ed25519 key with a passphrase | 316 ms | 145 ms of it is deriving the key, once per route |
| Windows OpenSSH agent (9.5p2) | 230 ms | named pipe; about 17 ms more per signature |
| Pageant (PuTTY 0.83) | 181 ms | |
| `ssh-agent` on Linux (`$SSH_AUTH_SOCK`) | 173 ms | Linux client; a key from disk there: 171 ms |

A key with a passphrase loaded without one fails as `KeyIsEncrypted`, and with a wrong one as
`SshKey(Crypto)`: enough to ask, and to ask again. The agents held only the test key, put in
and taken out through the agent protocol.

**Time to connect, per hop** (Ed25519 key from disk, Windows):

| Hop | Transport | Handshake | Authentication | Total |
|---|---|---|---|---|
| 1, `bastion1` (TCP) | 0.8 ms | 13.7 ms | 15.4 ms | 30 ms |
| 2, `bastion2` (channel of hop 1) | 45.6 ms | 7.0 ms | 17.7 ms | 71 ms |
| 3, target (channel of hop 2) | 45.7 ms | 7.8 ms | 19.5 ms | 74 ms |
| Whole route | | | | 173 ms (95th percentile 184 ms) |

The target published directly, with no hop, takes 37 ms. OpenSSH's own client needs 460 to
480 ms for the same two-hop route on Linux (`ssh` with `ProxyJump`, running `true`), one
process per hop.

**One more use of a connection that is already up** (through two hops; in brackets, no hops):
a `direct-tcpip` channel 1.8 ms (1.3); SFTP ready to use 5.5 ms (4.8); a command to its exit
status 46 ms (3.2); a shell with a PTY to its prompt 48 ms (4.0). A new connection for the
same costs 173 ms (37) and another authentication.

**What the transport crate has to take into account:**
- **A session channel's first output arrives about 45 ms late when there is a hop.** A
  command's first byte takes 45 ms through one hop or two and 3.4 ms with none, and the
  first channel opened right after authenticating takes 45 ms even with no hop. It is paid
  once per command or shell, not per hop and not per key: echo of a key through two hops is
  1.9 ms. The cause was not found. Ruled out: name resolution on the bastions, asking for
  the request's reply, and closing the command's input. OpenSSH's client runs a command on
  a live two-hop connection in 10 to 13 ms, so it is not the servers alone.
  **Found and fixed (SSH-110, 2026-12-03)**: Nagle's algorithm on a server's socket waiting
  for a delayed ACK. Captured with `tcpdump` in the containers' network namespaces: through
  two hops the target's output reached bastion2 a few ms after the command's reply, and
  bastion2 held it towards bastion1 for 42.6 ms, until bastion1's delayed ACK of the reply's
  segment (OpenSSH turns `TCP_NODELAY` on only for a connection with a terminal, and one that
  carries only `direct-tcpip` channels has none). Straight, after authenticating, the target
  announces its host keys (`hostkeys-00@openssh.com`) as it receives the first channel open,
  and the open's confirmation waited 45 ms for our ACK of that announcement. Nothing of ours
  crossed meanwhile to carry the ACK. The transport now sends a message that asks for no
  reply right after a shell's or command's reply through a jump server (the terminal's size
  again, `window-change`: the same size changes nothing), and a keepalive when the host keys
  are announced. The first byte through two hops went from a median of 51.8 ms to about 5 ms,
  and the first channel after connecting straight from about 48 ms to 6 to 10 ms
  (`crates/spelaion-transport/tests/first_output.rs`, testing/docker on Windows). Through jump
  servers the first channel after connecting still takes about 45 ms, once per connection:
  the server's reply to that keepalive is what bastion2 then holds, and `russh` offers no
  message without a reply at the connection's level. A keepalive that asks for none would do,
  but `russh` 0.65.4 (and its main branch) queues it as awaiting a reply, so a server's reply
  to a later request (a remote forward's, 4 bytes of port) is taken for its, and the
  connection ends ("unexpected trailing data"): an upstream defect, not reported yet. The
  stall itself is between the servers' TCP stacks, not a `russh` defect.
- **OpenSSH counts shells, SFTP and commands of one connection against `MaxSessions`** (10 by
  default; some servers set 1). The eleventh was refused as
  `ChannelOpenFailure(ConnectFailed)`, the connection stayed usable, and `direct-tcpip`
  channels are not counted. "One connection carries every use" therefore has a ceiling that
  the server sets, and the refusal must lead to a second connection, not to an error.
- **A dropped `russh` `Channel` is not closed**; only a `ChannelStream` closes on drop. A
  channel that is not closed keeps its session, and so does a command that ignores the
  close, until it ends.
- **A hop costs little throughput.** Reading 1 GiB from a command's output: 115 MiB/s
  through two hops against 154 MiB/s with none. SFTP figures are in ADR-010.

**Not tested:** macOS; Linux outside a container; a real network; certificates, passwords
and keyboard-interactive (SpelaionDB's crate covers them and they were not part of this
experiment); host-key checking (the spike accepts any key); proxies; rekeying in the middle
of a long transfer; servers other than OpenSSH; and Windows' own `sftp.exe` as a comparison,
which refused the key file's permissions.
