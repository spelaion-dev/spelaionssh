# ADR-029: Post-quantum hybrid keys (ML-DSA) for hosts and users

- **Status:** Accepted (point 2's condition was met by SpelaionDB 0.21.0, released on
  2026-12-10: see "Evidence")
- **Date:** 2026-12-09
- **Accepted by the owner:** 2026-12-09, in chat
- **Amends:** ADR-007 (which host key types are asked, how a known host gains a new one, and
  what a pinned hybrid key that is not presented means) and AUTH-10 (what the padlock says)

## Context
SSH-190 made every post-quantum key exchange the default (AUTH-10), so a recording of a
session cannot be read later by breaking classical cryptography. The other half of SSH's
public-key cryptography is signatures: the host's key and the person's key. A signature cannot
be broken backwards: a recorded session is not opened by forging a signature later. So it is
less urgent, but classical signatures must be replaced before they can be forged. The app says
today that host keys and the person's keys are not post-quantum yet.

### What was looked up on 2026-12-09
From the projects' own release notes, source and specifications:
- **The specification** is `draft-ietf-sshm-composite-sigs-01`: a working-group
  Internet-Draft of 2026-11-17, Standards Track, not an RFC.
  - It defines `ssh-mldsa44-ed25519` and `ssh-mldsa87-p384`, a signature valid only if both
    the ML-DSA and the classical signature verify.
  - Its section 5 gives their certificate forms, `ssh-mldsa44-ed25519-cert` and
    `ssh-mldsa87-p384-cert`, with no `-v01@openssh.com` suffix. It says nothing about a
    composite certificate authority or about a classical one.
  - `ssh-mldsa44-ed25519` has a 1344-byte public key and a 2484-byte signature (Ed25519's are
    32 and 64).
  - Other drafts define pure ML-DSA (`ssh-mldsa-44/65/87`, `draft-sfluhrer-ssh-mldsa-08`, an
    individual draft) and other composites; none is a working-group document.
- **OpenSSH, release notes:** 10.4 (2026-07-06) added `ssh-mldsa44-ed25519@openssh.com`,
  experimental and off. **10.6 (2026-10-06) turned `ssh-mldsa44-ed25519` on by default**,
  renamed without the suffix, so a 10.4 key must be made again. 10.6p2 allows it as a CA
  signature algorithm.
- **OpenSSH, the source at `V_10_6_P2`:**
  - `ssh-keygen -A`, which packages run to make a server's missing host keys, generates
    `ssh_host_mldsa44_ed25519_key` (`ssh-keygen.c`, `pathnames.h`), and `sshd` offers it by
    default (`servconf.c`). This holds wherever `USE_MLDSA` is defined, which `defines.h` does
    for any compiler with variable-length arrays.
  - The client lists `ssh-mldsa44-ed25519` **last** among host key types (`myproposal.h`), so
    a known host's classical key is still what it is shown.
  - The client then learns the hybrid key on its own: `UpdateHostKeys` is on by default
    (`readconf.c`), and the client adds the server's other keys of types it allows to
    `~/.ssh/known_hosts` (`clientloop.c`). **The user's `known_hosts`, which the app reads,
    already gets such lines.**
  - The certificate form is `ssh-mldsa44-ed25519-cert`, as in the draft.
  - `ssh-mldsa87-p384` is in OpenSSH's development tree (2026-12-05), but in no release.
  - `openssh.org/pq.html` still says signatures "will be added in the future": it is behind
    the releases.
- **Others**: Go's `x/crypto/ssh` v0.60.0 (2026-12-04, with Go 1.27), Bitvise 9.67 and 9.68
  (2026-11-09: a new server install generates such a host key, a new client profile prefers
  it) and wolfSSH 1.6.0 (only under the old suffixed name) accept `ssh-mldsa44-ed25519`.
  Dropbear 2026.94, libssh 0.12.2, AsyncSSH 2.24.2 and PuTTY 0.85 do not.
- **Agents**: Pageant (PuTTY 0.85) and KeePassXC (2.8.0-beta1) cannot hold such a key;
  1Password targets the first quarter of 2027. From its source, OpenSSH's `ssh-agent` 10.6
  should hold one; this was not tested.
- **russh**: 0.66.0 (2026-12-04) added the `key-mldsa` feature (`ssh-mldsa44-ed25519` and
  `ssh-mldsa87-p384`, for host keys and public-key authentication), on by default. It also
  asks for their certificate forms under the draft's names: its `ssh-key` 0.7.0-rc.13 names
  them so.
  - **The transport builds russh with `default-features = false` and does not turn the
    feature on: the app asks for and accepts no ML-DSA key today.**
  - russh reads OpenSSH's `hostkeys-00@openssh.com` announcement of a server's other host
    keys, and can ask the server to prove it holds each (`hostkeys-prove-00@openssh.com`).
- **What a hybrid line does today** (checked with a throwaway program on each product's russh
  and features, with `ssh-key`'s OpenSSH fixture `mldsa44_ed25519_1.pub`): neither russh can
  read the line ("invalid label").
  - **SpelaionSSH** (russh 0.66.1, `hostkeys.rs`) refuses a host as soon as a file it reads
    names the host with such a line ("invalid or unsupported host key"). It does so even when
    a classical line beside it pins the key presented. With what OpenSSH 10.6 writes to
    `~/.ssh/known_hosts`, that is a host the app can no longer reach: SSH-240.
  - **SpelaionDB** (the `dev` branch of 2026-12-09, russh 0.65.0 without ML-DSA,
    `crates/spelaion-ssh/src/hostkeys.rs`) does the same, and it reads the personal folder's
    `known_hosts`, which the app writes, and every trusted team's. It never asks again and
    never adds a classical line: a hybrid line written there cuts it off that host until
    someone removes the line.
- **What it adds**: `ssh-key`'s `mldsa` features pull in `ml-dsa` 0.1.2, `ed25519-dalek` 3 and
  `p384` 0.14, all already in `Cargo.lock` at those versions; the installer's growth is not
  measured (it is SSH-218's).

Not looked up or not verified:
- Tectia;
- the OpenSSH that ships with Windows (Win32-OpenSSH 10.4 Preview has only the experimental
  name);
- `ssh-agent` with such a key in practice;
- an OpenSSH 10.6 server and client in `testing/docker`: the facts above are from source.

## Decision

### 1. Host keys: asked for and accepted, never as a changed key
- **What is accepted.** The transport turns on `key-mldsa`. It accepts `ssh-mldsa44-ed25519`
  and its certificate form `ssh-mldsa44-ed25519-cert`.
  - `ssh-mldsa87-p384` is **not** accepted until an OpenSSH release has it. The rename from
    10.4 to 10.6 already made keys be generated again, and a key pinned under a name still in
    flux can break the same way.
- **A host the app has never seen** is asked for `ssh-mldsa44-ed25519` first, then the
  classical types in today's order. This is not OpenSSH's order, which lists the hybrid type
  last and learns it afterwards, but a host with nothing pinned has no key to read as
  changed. Its first-use confirmation (ADR-007) shows the key's type as "post-quantum hybrid"
  beside its fingerprint. That is subject to point 2.
- **A known host whose files pin only classical keys keeps them.** The pinned types stay
  first, as today (SSH-190's `preferred_key_types`). A server that adds a hybrid key never
  presents it in place of the key the person accepted, so it never reads as a changed key.
- **A host with a pinned hybrid key is asked for that key alone.**
  - **When it applies:** the file that decides for a host pins a hybrid key for it. The order
    is ADR-007's: every trusted team's file first, then the user's, then the app's own. The
    pin may be one the app wrote, or one OpenSSH added to the user's file.
  - **What the hop asks:** only the hybrid type, and its certificate form when the file
    trusts an authority for the host. The classical lines for that host no longer
    authenticate it in SpelaionSSH. Otherwise anyone who can forge the classical signature
    would simply not offer the hybrid type, and the classical key would be accepted as
    today. The added key would then protect nothing against the threat it was added for.
  - **A server that does not present the pinned hybrid key is a blocking error, as a changed
    key is (ADR-007).** This covers a server that offers only classical keys, and a
    negotiation that finds no host key type in common. There is no button. The error names
    the file and line of the hybrid key, and says the server no longer shows its
    post-quantum key. A server whose operator removed the key is reached again by the person
    removing the line, deliberately, as for a changed key.
  - **Order:** there is none to choose between the hybrid and a classical key: only the
    hybrid is asked. If a file pinned two hybrid types, they would go in the defaults'
    order, but only one is accepted today.
  - **The classical line** is never removed by the app. Once the hybrid line is pinned, the
    classical line no longer authenticates the host in SpelaionSSH. It stays for SpelaionDB
    and for other programs that read the file, until they read hybrid keys. The person may
    remove it from the known hosts page (SSH-132). Removing the hybrid line returns the host
    to its classical key, which is the person's deliberate act.
- **A known host gains a hybrid key only by proving it.**
  - **The proof:** a server may announce its other host keys (`hostkeys-00@openssh.com`)
    over a connection authenticated with the key the person accepted. If one is a hybrid key
    the app does not have, the core asks the server to prove it holds it
    (`hostkeys-prove-00@openssh.com`).
  - **Once proven:** the session offers "this server also has a post-quantum host key: add
    it", and the person adds it in one step. It is written to the app's own known-hosts file
    beside the old line, never over it.
  - **When the offer appears:** only when the app's own file decides for the host. When a
    team's file decides, the session says the server has a post-quantum key and gives its
    line for the team to review and pin (ADR-014). The user's `known_hosts` is never
    written.
  - **Who adds it:** nothing is added without the person, and an agent's connection
    (ADR-011) never adds one.
  - **What the proof is worth:** it travels over a connection the classical key
    authenticated. That is fine today, and it is worth something only if taken before
    classical signatures can be forged. A host that gains its hybrid key after that has
    gained no more than a first use would give.
- **A team folder may pin a hybrid key for a host**, as it pins any (ADR-014), with the same
  rule. SpelaionDB reads a trusted team's `known_hosts` too, so the team-folder guide says
  what point 2 says.
- **Certificates.** A host certificate of the hybrid form is accepted wherever a certificate
  is (`@cert-authority`, ADR-014's point 8). It counts as post-quantum only when the key of
  the authority that signed it is a hybrid key too: a hybrid key signed by a classical
  authority is not. A host for which the deciding file also trusts a classical
  `@cert-authority` is not protected by its pinned hybrid key, since that authority's
  classical signature can vouch for any key, and the padlock says so: that hop's host key
  reads as not post-quantum, even when the server presented the pinned hybrid key.

### 2. SpelaionDB and the shared files: no hybrid line written until SpelaionDB reads it
- **What waits:** the app writes no hybrid line to a file SpelaionDB reads (the personal
  folder's `known_hosts`) until a SpelaionDB release verifies such a line by point 1's rule:
  a pinned hybrid key asked for alone, and its absence a blocking error. Until then:
  - a new host is asked for the classical types first, as today, and its classical key is
    the one pinned;
  - the proven-key offer is not shown.
- **What does not wait:**
  - turning on `key-mldsa`;
  - reading hybrid lines that other programs wrote (SSH-240);
  - asking a host with a pinned hybrid key for that key alone.
  These write nothing.
- **Why it waits:** as checked above, a hybrid line in a shared file cuts SpelaionDB off the
  host. That includes a bastion of a shared network profile that SpelaionSSH saw first.
- **Why not a file of SpelaionSSH's own:** a hybrid line kept only there would split the
  trust of one host between two files. SpelaionDB would ask the person to confirm a host the
  person had already accepted, against its classical key. ADR-007 keeps one own file.
- **Conditional acceptance:** this ADR is accepted conditional on SpelaionDB's change, as
  ADR-019 is on SSH-130. The parts that write hybrid lines ship only once it is done.

### 3. The person's keys: offered, never the default yet
- The key generator (SSH-136) offers `ssh-mldsa44-ed25519` beside Ed25519, which stays the
  default. Its choice says where such a key works (OpenSSH 10.6 or later, Bitvise 9.67 or
  later, Go's SSH) and where it does not (older OpenSSH, Dropbear, libssh, PuTTY's Pageant):
  a key no server accepts is a trap.
- Such a key logs in from a file, or from an agent that holds it. SpelaionSSH never loads it
  into Pageant or KeePassXC, which would refuse it, and it says so.
- A team's user certificate (ADR-014's point 8) of the hybrid form logs in like any
  certificate. It counts as post-quantum only when its authority's key is a hybrid key.
- The default becomes the hybrid key only by a later decision, when the servers people use
  accept it.

### 4. What a session says: AUTH-10's new text
AUTH-10 becomes:

> **AUTH-10** A session says, for each hop of its route, which key exchange it agreed, which
> host key the server proved itself with and how the person logged in, each post-quantum or
> not. A padlock beside its status takes its colour from the key exchanges alone: closed and
> green when every hop's exchange is post-quantum, closed and amber with an exclamation mark
> when one is not, open and red when the session uses a legacy algorithm (AUTH-6). Pointed
> at, it lists each hop's three parts:
> - a host key or the person's key is post-quantum when it is a hybrid key (ADR-029);
> - a certificate is post-quantum only when the key of the authority that signed it is one
>   too, and a host key is not post-quantum while a classical authority is trusted for the
>   host;
> - a login by password or keyboard-interactive has no key of the person's, and says so.
>
> Only when every part of every hop is post-quantum does it add that the session is
> post-quantum throughout; a password counts neither for nor against. It never blocks and
> takes no room from the terminal. The app offers every post-quantum key exchange it can
> speak before the classical ones. It never calls a connection safe against quantum
> computers.

- **The colour stays the key exchange's.** It answers the urgent question: can a recording of
  this session be read later? If green needed all three parts, nearly every session would
  turn amber on the update that ships this, and stay amber until servers and keys are
  replaced. A warning that is always on is one people learn to ignore. The other parts are
  in what the padlock says when pointed at.
- **A password counts neither for nor against.** The person's part has no key to forge: a
  password travels inside the key exchange and goes only to a server whose host key was
  verified. So it is named for what it is, and it does not keep the session from being
  post-quantum throughout.
- **Never "quantum-safe" or "quantum-proof".**

## Alternatives considered
- **Accept either pinned key, the hybrid or the classical.** This was the first draft. A
  forger of the classical signature removes the hybrid type from the server's offer, and the
  added key protects nothing. Rejected: a pinned hybrid key is asked for alone, and its
  absence blocks.
- **Green only when all three parts are post-quantum.** Rejected: nearly every session would
  turn amber at once and stay amber for years, which teaches people to ignore the padlock.
- **Hybrid lines in a file of SpelaionSSH's own until SpelaionDB reads them.** Rejected: it
  splits one host's trust between two files (point 2).
- **Wait for an RFC.** The working-group draft is what OpenSSH 10.6 turned on by default, and
  waiting leaves the app unable to see the keys servers now generate. Rejected for host keys.
  For the person's keys, the hybrid key is offered, not made the default.
- **Pure ML-DSA (`ssh-mldsa-65`).** Only Go and wolfSSH accept it, and OpenSSH has chosen the
  composite. Rejected while that holds.
- **Replace a known host's classical key by its hybrid one.** That is a changed key, which
  someone would learn to accept with one click. Rejected: the hybrid key is added beside the
  classical one, proven by the server over a connection the old key authenticated.

## Consequences
- AUTH-10 reads as in point 4. Its colours do not change.
- A host whose pinned hybrid key is not presented is blocked as a changed key is.
- The transport's tests run against an OpenSSH 10.6 in `testing/docker`. They cover:
  - a hybrid host key on first use;
  - a known classical host that announces a hybrid key, and a forged proof;
  - **a host with a pinned hybrid key whose server offers only its classical key, which must
    block**, and one whose server offers no type in common;
  - a hybrid host certificate signed by a classical authority, which must not be called
    post-quantum, and a pinned hybrid host key presented while a classical authority is
    trusted for the host, which must not be either;
  - a hybrid user key.
- The installer grows by what `ml-dsa` and the composite code add.

## Evidence
**Point 2's condition is met** (SSH-283, checked on 2026-12-22 in SpelaionDB's source at its
release tags): SpelaionDB verifies hybrid lines by point 1's rule since **0.21.0** (2026-12-10,
its commit `c33b6ee7`). `crates/spelaion-ssh/src/hostkeys.rs` is the same file in 0.21.0 and in
0.23.0, the latest release. Where the file that decides pins an `ssh-mldsa44-ed25519` key, it
asks for that type alone, a classical line beside it no longer authenticates the host, and a
server without the hybrid key is a blocking changed key at the hybrid line.
- The app's line is the one every key gets, `host key-type key`, with no other field. The file
  this app writes for a new host was given to SpelaionDB 0.23.0's own `spelaion-ssh`: it read
  the line whole, connected with it asking nothing, and refused the server that showed only its
  classical key.
- A new host is now asked for the hybrid type first, confirmed with its hybrid key and pinned
  by it. A SpelaionDB older than 0.21.0 refuses a host pinned that way.
- SpelaionDB still writes no hybrid line of its own: a host it sees first is pinned by its
  classical key.

## Revisit if
- An OpenSSH release has `ssh-mldsa87-p384`.
- The draft changes its names or its signature format.
- A pure ML-DSA algorithm becomes what servers default to.
- Forging classical signatures becomes practical. Then a host's first hybrid key, by proof
  or by first use, is worth no more than a first use, and the padlock's colour should be
  decided again.

## What the owner decides
1. Whether the app asks for and accepts `ssh-mldsa44-ed25519` host keys now, with a new host
   asked for one first once point 2 allows it, and `ssh-mldsa87-p384` left off.
2. Whether a host with a pinned hybrid key is asked for it alone, and its absence is a
   blocking error like a changed key.
3. Whether a known host may gain a hybrid key the server proves over a connection the old
   key authenticated, added by the person beside the old one.
4. Whether nothing hybrid is written to the shared `known_hosts` until SpelaionDB verifies it
   by the same rule, this ADR being accepted conditional on that.
5. Whether the key generator offers the hybrid key now, with Ed25519 staying the default.
6. AUTH-10's new text: the colour stays the key exchange's, and the padlock lists the host
   key and the person's login, saying "post-quantum throughout" only when every part is.

## Items that follow
In Backlog, each "Needs: SSH-193":
- SSH-218: hybrid host keys. It covers `key-mldsa`, the order, the first-use dialog, a
  pinned hybrid key asked for alone and blocking when missing, the OpenSSH 10.6 server in
  `testing/docker`, and measuring the installer's size.
- SSH-219: a known host gains a hybrid key it proves. It covers the announcement, the proof,
  the offer and the line added beside the old one, with tests that try to get a key in
  unproven.
- SSH-220: the key generator offers the hybrid key, saying where it works.
- SSH-221: the padlock lists the host key and the person's login, as in AUTH-10's new text.

Not waiting for this decision:
- SSH-240: a host that a `known_hosts` file also names with a hybrid key is refused today.
- SpelaionDB's own item, in its project: it reads and verifies hybrid lines by point 1's
  rule. SSH-218's writing parts and SSH-219 need it.
