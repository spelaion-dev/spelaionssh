# ADR-019: Legacy algorithms: off by default, turned on per server

- **Status:** Accepted, conditional on its own test (a server that offers only legacy
  algorithms, in `testing/docker`; SSH-130)
- **Date:** 2026-12-02
- **Accepted by the owner:** 2026-12-02 (their direction: they must be possible to turn on)
- **Builds on:** ADR-003 (in-process SSH), ADR-007 (host keys), ADR-014 (team folders),
  ADR-017 (the schema)

## Context
Old equipment (switches, appliances, servers nobody updates) speaks only key exchanges and
ciphers that current servers have dropped: Diffie-Hellman with SHA-1, CBC ciphers, 3DES.
PuTTY still speaks them, so people who use WinSSHTerm reach those machines; where one needs
its own settings they give it a PuTTY session of its own.

SpelaionSSH's transport offers a fixed, modern list (the orders in `spelaion-transport`,
brought from SpelaionDB): none of the above, and HMAC-SHA1 as the only old piece. A machine
that offers nothing in that list cannot be reached at all, and there is no other program to
fall back to (ADR-003).

`russh` 0.65.4 implements, and its documentation marks as legacy:
`diffie-hellman-group14-sha1`, `diffie-hellman-group1-sha1`,
`diffie-hellman-group-exchange-sha1`, `aes256-cbc`, `aes192-cbc`, `aes128-cbc` and, with its
`des` feature, `3des-cbc`. Whether each works on the `ring` backend this project uses is what
the test confirms.

## Decision
- **Nothing changes by default.** No legacy algorithm is offered to a server that does not
  ask for it in its file.
- **One switch per server.** `legacy_algorithms = true` in a server's file or in a
  `_folder.toml`, inherited like any single value. It adds the legacy key exchanges and
  ciphers *after* the modern ones, so they are used only when the server offers nothing
  better. It is one switch and not a list: a person should not need to know the names.
- **A team folder can turn it on.** It is a field in the review of the folder's changes
  (ADR-014), marked as one that weakens the connection. `spelaionssh check` warns about it and
  does not fail.
- **Never silent.** When a session ends up using a legacy algorithm, the session says so and
  names it, and the connection log has it (TERM-12). With the switch on and a server that
  offers better, nothing legacy is used and nothing is said.
- **A failure says what would help.** When a server and the app have nothing in common, the
  message names what the server offered, and says so when the switch would let it connect.
  Nothing turns the switch on by itself, and there is no "connect anyway": it is a setting
  written in the server's file. A quick connection can have it for that session.
- **Host keys keep their rules** (ADR-007): an unknown key is confirmed, a changed key
  blocks, whatever the algorithms.
- **Hops.** A network profile is a file shared with SpelaionDB and gets no new field
  (ADR-017): the switch is for the server, not for the hops of its route. A bastion that needs
  it waits for both products to agree on a field.
- **What `russh` does not implement stays unreachable** (SSH protocol 1, RC4, MD5), and the
  failure names what the server offered.

## Consequences
- The old equipment a team has is reachable, and each use of a weak algorithm is visible
  where it happens.
- A connection with the switch on can be read or altered by someone on its path who can
  break those algorithms; the editor says so where it is turned on.
- `3des-cbc` needs one more feature of `russh` compiled in, for every user.

## Evidence
SSH-130, on 2026-12-02: `russh` 0.65.4 with `default-features = false` and the features
`ring`, `flate2`, `rsa` and `des`, against OpenSSH 10.0p2 (Alpine) listeners in
`testing/docker` that offer only legacy algorithms (bastion2's 2210 to 2217, its README),
reached through a modern bastion, on Windows 11 and in CI's Linux job
(`crates/spelaion-transport/tests/legacy.rs`).

- **Every algorithm this ADR names can be offered on the `ring` backend**, each reached on its
  own by a server that offers only it: the key exchanges `diffie-hellman-group14-sha1`,
  `diffie-hellman-group-exchange-sha1` and `diffie-hellman-group1-sha1`, and the ciphers
  `aes256-cbc`, `aes192-cbc`, `aes128-cbc` and, with the `des` feature, `3des-cbc` (each CBC
  cipher with an HMAC). None had to be left out.
- `3des-cbc` brings in the RustCrypto `des` crate (Apache-2.0 or MIT), which `cargo deny`
  accepts.
- Without the switch, a server that offers only these is refused, though it would accept
  them, and the message names what it offered and says the switch would let it connect. With
  the switch, the first legacy key exchange and cipher in the app's order are used
  (`diffie-hellman-group14-sha1`, `aes256-cbc`) and the connection names them. With the switch
  on against a modern server, nothing legacy is used.
- A jump server is never offered them: a legacy-only server as a hop before the last is
  refused, and the message says the switch is only for the route's server.
- A changed host key still blocks with the switch on.

Not done here: the window's notice and the review's mark need the app and the core's events
(the transport and the configuration give them what they need: `Connection::algorithms()`,
`Field::weakens_connection()`), and `spelaionssh check` does not exist yet to warn.

## Revisit if
The test shows the `ring` backend cannot offer some of them: this ADR records which, and the
decision stands for the rest. Or people need to choose single algorithms (a device that
breaks when offered one it lists): then the switch becomes a list.
