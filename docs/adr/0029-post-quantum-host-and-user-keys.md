# ADR-029: Post-quantum hybrid keys (ML-DSA) for hosts and users

- **Status:** Proposed
- **Date:** 2026-12-09
- **Amends:** ADR-007 (which host key types are asked, and how a known host gains a new one)

## Context
SSH-190 made every post-quantum key exchange the default (AUTH-10): a recording of a session
cannot be read later by breaking classical cryptography. The other half of SSH's public-key
cryptography is signatures, the host's key and the person's key. A signature cannot be broken
backwards (a recorded session is not opened by forging a signature later), so it is less
urgent; but classical signatures must be replaced before they can be forged. The app says
today that host keys and the person's keys are not post-quantum yet.

### What was looked up on 2026-12-09
From the projects' own release notes, source and specifications:
- **The specification** is `draft-ietf-sshm-composite-sigs-01` (2026-11-17, a working-group
  Internet-Draft, Standards Track, not an RFC). It defines `ssh-mldsa44-ed25519` and
  `ssh-mldsa87-p384` (and their `-cert` forms): a signature valid only if both the ML-DSA and
  the classical signature verify. `ssh-mldsa44-ed25519` has a 1344-byte public key and a
  2484-byte signature (Ed25519's are 32 and 64). Other drafts define pure ML-DSA
  (`ssh-mldsa-44/65/87`, `draft-sfluhrer-ssh-mldsa-08`, individual) and other composites;
  none is a working-group document.
- **OpenSSH**: 10.4 (2026-07-06) added `ssh-mldsa44-ed25519@openssh.com`, experimental and
  off; **10.6 (2026-10-06) turned `ssh-mldsa44-ed25519` on by default**, renamed without the
  suffix (a 10.4 key must be made again); 10.6p2 allows it for a CA. A new 10.6 install
  generates `ssh_host_mldsa44_ed25519_key`. `ssh-mldsa87-p384` is in OpenSSH's development
  tree (2026-12-05), not on by default, and not in a release. `openssh.org/pq.html` still says
  signatures "will be added in the future": it is behind the releases.
- **Others**: Go's `x/crypto/ssh` v0.60.0 (2026-12-04, with Go 1.27), Bitvise 9.67 and 9.68
  (2026-11-09: a new server install generates such a host key, a new client profile prefers
  it) and wolfSSH 1.6.0 (only under the old suffixed name) accept `ssh-mldsa44-ed25519`.
  Dropbear 2026.94, libssh 0.12.2, AsyncSSH 2.24.2 and PuTTY 0.85 do not.
- **Agents**: Pageant (PuTTY 0.85) and KeePassXC (2.8.0-beta1) cannot hold such a key;
  1Password targets the first quarter of 2027. OpenSSH's `ssh-agent` 10.6 should, from its
  source; not tested.
- **russh**: 0.66.0 (2026-12-04) added the `key-mldsa` feature (`ssh-mldsa44-ed25519` and
  `ssh-mldsa87-p384`, for host keys and public-key authentication), on by default. **The
  transport builds russh with `default-features = false` and does not turn it on: the app
  asks for and accepts no ML-DSA key today.** russh also reads OpenSSH's
  `hostkeys-00@openssh.com` announcement of a server's other host keys and can ask the server
  to prove it holds each (`hostkeys-prove-00@openssh.com`).
- **What it adds**: `ssh-key`'s `mldsa` features pull in `ml-dsa` 0.1.2, `ed25519-dalek` 3 and
  `p384` 0.14, all already in `Cargo.lock` at those versions; the installer's growth is not
  measured (it is the first item below).

Not looked up or not verified: Tectia; the OpenSSH that ships with Windows (Win32-OpenSSH 10.4
Preview has only the experimental name); `ssh-agent` with such a key in practice.

## Decision

### 1. Host keys: asked for and accepted, never as a changed key
- The transport turns on `key-mldsa`. A host the app has never seen is asked for
  `ssh-mldsa44-ed25519` first, then the classical types in today's order; its first-use
  confirmation (ADR-007) shows the key's type as "post-quantum hybrid" beside its
  fingerprint. `ssh-mldsa87-p384` is accepted, after the classical types, until a release of
  OpenSSH turns it on by default.
- **A known host keeps the key it has.** The types `known_hosts` pins for a host stay first,
  as today (SSH-190's `preferred_key_types`): a server that adds a hybrid key never presents
  it to the app in place of the key the person accepted, so it never reads as a changed key,
  and a changed key stays a blocking error with no button (ADR-007).
- **A known host gains a hybrid key only by proving it.** When a server announces its other
  host keys (`hostkeys-00@openssh.com`) over a connection authenticated with the key the
  person accepted, and one is a hybrid key the app does not have, the core asks the server to
  prove it holds it (`hostkeys-prove-00@openssh.com`). Proven, the session offers "this server
  also has a post-quantum host key: add it", and the person adds it in one step: it is
  written to the app's own known-hosts file beside the old line, never over it. Nothing is
  added without the person, and an agent's connection (ADR-011) never adds one.
- A team folder may pin a hybrid key for a host as it pins any (ADR-014).
- Before the app writes a hybrid key's line, SpelaionDB is asked whether it reads a
  `known_hosts` line of a type it does not know (it shares the file): the app writes such a
  line only once SpelaionDB skips or reads it.

### 2. The person's keys: offered, never the default yet
- The key generator (SSH-136) offers `ssh-mldsa44-ed25519` beside Ed25519, which stays the
  default. Its choice says where such a key works (OpenSSH 10.6 or later, Bitvise 9.67 or
  later, Go's SSH) and where it does not (older OpenSSH, Dropbear, libssh, PuTTY's Pageant):
  a key no server accepts is a trap.
- Such a key logs in from a file or from an agent that holds it. SpelaionSSH never loads it
  into Pageant or KeePassXC, which would refuse it; it says so.
- The default becomes the hybrid key only by a later decision, when the servers people use
  accept it.

### 3. What a session says
- Each part is named for what it is: the key exchange (as today), the host key, and the
  person's key, each "post-quantum" or "not post-quantum".
- The session is called post-quantum as a whole only when all three are, and only for those
  three: never "quantum-safe" or "quantum-proof".

## Alternatives considered
- **Wait for an RFC.** The working-group draft is what OpenSSH 10.6 turned on by default;
  waiting leaves the app unable to see the keys servers now generate. Rejected for host keys;
  for the person's keys, the hybrid key is offered, not made the default.
- **Pure ML-DSA (`ssh-mldsa-65`).** Only Go and wolfSSH accept it, and OpenSSH has chosen the
  composite. Rejected while that holds.
- **Replace a known host's classical key by its hybrid one.** That is a changed key, which
  someone would learn to accept with one click. Rejected: the hybrid key is added beside it,
  proven by the server over a connection the old key authenticated.

## Consequences
- AUTH-10's texts change: the padlock names the host key and the person's key too.
- The transport's tests cover a hybrid host key on first use, a known classical host that
  announces a hybrid key, a forged proof, and a hybrid user key, against an OpenSSH 10.6 in
  `testing/docker`.
- The installer grows by what `ml-dsa` and the composite code add.

## Revisit if
OpenSSH turns `ssh-mldsa87-p384` on by default, the draft changes its names or its signature
format, or a pure ML-DSA algorithm becomes what servers default to.

## What the owner decides
1. Whether the app asks for and accepts hybrid host keys now, with a new host asked for one
   first.
2. Whether a known host may gain a hybrid key the server proves over a connection the old
   key authenticated, added by the person beside the old one.
3. Whether the key generator offers the hybrid key now, Ed25519 staying the default.
4. Whether the session may call itself post-quantum when its key exchange, host key and the
   person's key all are.

## Items that follow (in Backlog, each "Needs: SSH-193")
- SSH-218: hybrid host keys: `key-mldsa`, the order, the first-use dialog, the OpenSSH 10.6
  server in `testing/docker`, SpelaionDB's answer on the shared `known_hosts`, and the
  installer's size measured.
- SSH-219: a known host gains a hybrid key it proves: the announcement, the proof, the offer
  and the line added beside the old one, with tests that try to get a key in unproven.
- SSH-220: the key generator offers the hybrid key, with where it works.
- SSH-221: the padlock names the host key and the person's key.
