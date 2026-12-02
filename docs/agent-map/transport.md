# Transport

`crates/spelaion-transport`: a route in, an authenticated SSH connection to its last hop out,
or a byte stream to a target (ADR-003, ADR-006, ADR-007). It knows nothing of the
configuration, the core or Tauri, so another product can use it.

## State
The types of `src/lib.rs` and `Secret`, and SpelaionDB's code under them (SSH-107, from its
`crates/spelaion-ssh` at a named commit; the crate's `README.md` says what came, what was left
out and what changed): `Route::connect` opens a chain of hops (or a proxy alone) with every
authentication method and the host-key checks, and `Route::stream` gives a byte stream to a
target behind it. Not there yet: the contract's `connect`, `open_stream` and `Connection`
(SSH-14, built on `Route`). Then SSH-15 and SSH-16 (authentication), SSH-28 (hops), SSH-29
(proxies), SSH-30 (a hop as a command) and SSH-31 (keyboard-interactive, certificates) review
and finish what came.

**Two copies.** Until SpelaionDB depends on this crate (ADR-003), a fix to its code here is a
fix to take to SpelaionDB's `crates/spelaion-ssh`, and the other way round: the README's table
maps their files to ours.

## Contract
`docs/contracts.md`, "Transport → core": `connect` and `open_stream`, and a `Connection` that
opens session channels and `direct-tcpip` channels. The types are SpelaionDB's with three
renames, so what SSH-107 brings fits them; its README must name the commit it came from and
what was changed.

## Rules
- `russh` on the `ring` backend: `aws-lc-rs`, its default, needs CMake and NASM on Windows.
- Only `direct-tcpip` is asked of a hop that is not the last, never a shell.
- Every hop's key is checked, not only the server's. A changed key is
  `TransportError::HostKeyChanged` with the file and line of the old one; there is no path
  that accepts it. Known hosts: the team folders' reviewed files first (a key any of them
  pins differently blocks), then the user's and the app's own.
- Everything that needs a person goes through `Interaction`. `NonInteractive` answers no.
- With an agent and an `identity_file`, only that key is offered: offering them all hits a
  server's `MaxAuthTries`.
- A `ConnectionState` only moves forward. Nothing is reopened or re-run.
- No message of `TransportError` holds a secret. Hops are counted from 1 in messages and from
  0 in fields.

## What phase 0 found (ADR-003's evidence)
- A shell with a PTY, SFTP and a forward share one connection through two hops, all busy at
  once. One more channel on a live connection takes 2 to 6 ms.
- **A dropped `russh` `Channel` is not closed**; only a `ChannelStream` closes on drop. An
  unclosed channel keeps its session on the server. Close explicitly, or wrap it so drop does.
- **OpenSSH's `MaxSessions`** (10 by default, some servers 1) counts shells, SFTP and
  commands of a connection together. One more is refused as
  `ChannelOpenFailure(ConnectFailed)` and the connection stays usable; `direct-tcpip`
  channels are not counted. Report it as its own error. What to do then is SSH-111.
- **A session channel's first output takes about 45 ms** through a hop, and so does the first
  channel right after authenticating; the cause is not known (SSH-110). Do not build on it
  being fast, and do not paper over it.
- A key with a passphrase loaded without one fails as `KeyIsEncrypted`, with a wrong one as
  `SshKey(Crypto)`: that is how to know to ask, and to ask again.
- **Do not rely on `russh`'s `known_hosts` helpers** (read in 0.65.4 for ADR-011's
  experiment, which used them). `check_known_hosts_path` does not count comment lines in the
  line it reports with `KeyChanged`, so "the file and line of the old key" can be wrong; it
  ignores `@revoked` and `@cert-authority` lines (a revoked key looks unknown, not refused);
  it splits fields on single spaces. `learn_known_hosts_path` begins a new file with an empty
  line. The transport needs its own parser (SpelaionDB's, if what SSH-107 brings has one),
  with a test for each of these.

## Tests
Against the containers of `testing/docker` (its README has the servers, ports, users and
keys): a target behind two bastions, the same target directly and without SFTP, a SOCKS5 and
an HTTP proxy, and a Telnet server. Addresses come from environment variables, read through
the `spelaionssh-testing` dev-dependency; without them the tests say they were skipped, and
skipped is not tested. Its `known_hosts` pins every server's host key, for the host-key tests. Every security rule above has a test that tries to
get around it: a changed key, an unknown key refused, a hop that fails in each position.
Agents on Windows (OpenSSH's and Pageant) are tried by hand; say which were.
