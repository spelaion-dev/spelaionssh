# ADR-042: A team folder's keychain entries have SpelaionDB's names, and end the folder in `//`

- **Status:** Proposed
- **Date:** 2026-12-22
- **Amends:** ADR-017 (how a team folder's keychain entries are named, and that
  `trusted-workspaces.toml` is never read)
- **Builds on:** ADR-008 (an entry carries its folder's path, which no file can choose),
  ADR-014 (trust), and SpelaionDB's ADR-113 (its repositories' names end their root with `//`)
  and ADR-111 (a repository's named reference is its own)

## Context
A team that uses both products has one bastion in its folder's `tunnels/`. ADR-017 promises
that each person types that bastion's password once, because both products read the same
keychain entry. **That does not happen today**: the person types it in SpelaionDB and
SpelaionSSH asks for it again, and the other way round. Nothing is lost or sent to the wrong
place; it is the promise that is broken.

A second problem has the same cause. On Linux and macOS, a team folder inside another one can
have entries with the same name as the outer one's.

### The names really differ today
Read in both repositories on 2026-12-22 (SpelaionSSH `a854f14c`, SpelaionDB `v0.23.0`). For hop 1
of the profile `bastion` in the folder `C:\work\a`, or `/work/a`:

| | Windows | Linux and macOS |
|---|---|---|
| SpelaionSSH | `repo:C:\work\a/tunnel/bastion/1/password` | `repo:/work/a/tunnel/bastion/1/password` |
| SpelaionDB up to 0.21 | `repo:\\?\C:\work\a/tunnel/bastion/1/password` | `repo:/work/a/tunnel/bastion/1/password` |
| SpelaionDB from 0.22 (2026-12-15) | `repo:\\?\C:\work\a//tunnel/bastion/1/password` | `repo:/work/a//tunnel/bastion/1/password` |

There are **two** differences:

1. **The two slashes**, since SpelaionDB 0.22: `keychain_prefix` in its
   `crates/spelaion-config/src/identity.rs`. SpelaionSSH writes one (`scope` in
   `crates/spelaionssh-config/src/references.rs:79`). This one is on every system.
2. **The folder's path on Windows**, which ADR-113 does not mention. The system's full form of a
   path starts with `\\?\`. SpelaionDB keeps it; SpelaionSSH takes it off when it opens a folder
   on a drive (`plain`, `crates/spelaionssh-config/src/open_folders.rs:149`), so that people see
   the path as they write it. **So on Windows the names have never matched**, not even before
   SpelaionDB's change, and adding the slashes alone would not fix it.

The Windows column was checked by running both products' naming code on one folder. It was not
reproduced with the two apps and a real keychain: the item that builds this does it first.

A **named** password in a team's file (`keychain:directory`) had a third difference, now gone:
SpelaionDB read the bare name until 0.22, when its ADR-111 gave it the folder's path as here.
Only the two differences above are left. Personal entries (`~/…`, `ssh~/…`, a bare name) and a
key's passphrase (`key:…`) already agree and do not change.

### A team folder inside another
A server's own entry is `ssh-repo:<folder>/<id>/password` (`references.rs:58`). With team
folders at `/work/a` and `/work/a/sub`, the outer one's server `sub/web` and the inner one's
`web` are both `ssh-repo:/work/a/sub/web/password`. The outer folder's file chooses the host
that password is sent to, so one repository can receive another's password, which ADR-008 says
cannot happen. Both folders must be trusted, and one must lie inside the other. The `repo:`
names here have the same problem. On Windows it cannot happen: a folder's path there holds no
`/`, so its first `/` is where it ends.

## The options

| | What it costs |
|---|---|
| **A. Leave it.** | The bastion's password is typed twice, and the nested folders' hole stays. |
| **B. Change only the shared names** (`repo:`). | Fixes the first problem. The hole stays for servers, and the two kinds of name follow different rules. |
| **C. Change both, reading no old entry.** | The simplest code. Every saved password of a team folder is asked once more, on every machine. |
| **D. Change both, and move an old entry when it can only be this folder's.** | A check before an old entry is read. Almost nobody is asked anything. |
| **E. Have SpelaionDB change instead.** | It released these names a week ago, and they are the ones without the hole. |

## Recommendation
**D.**

### The names
1. **A team folder's entry is `repo:<folder>//<own part>`**, exactly SpelaionDB's: a hop's
   `tunnel/<name>/<n>/password`, a proxy's `tunnel/<name>/proxy/password`, and a named
   reference's `<name>`.
2. **A team's server is `ssh-repo:<folder>//<id>/password`.** It stays apart from SpelaionDB's
   connections, as ADR-017 says.
3. **`<folder>` is the path in SpelaionDB's form** in both: on Windows, a folder on a drive gets
   its `\\?\` back when the name is made. The app's own files, its trust and what the person
   sees keep the short form.

A full path never holds `//`, so the first one is where the folder ends, and no folder can have
another's names. One function makes every name, with a test that holds SpelaionDB's names as
text, for each system.

### Old entries
An entry is looked for under its new name. When there is none, these older names are tried, in
order, and the first found is used:

1. SpelaionDB's before 0.22 (only for the shared names);
2. SpelaionSSH's own until now. On Linux and macOS it is the same text as the first.

**An old name is read only when no other folder can have written it**, which is ADR-113's rule:
- it holds no `//`;
- and none of the other folders it could be split at is, or may have been, a team folder: it
  has no `.spelaion/` or `.spelunk/` on disk (one that cannot be looked at counts as having
  it), and no list of trusted folders names it.

On Windows that is always so. On Linux and macOS it leaves out only folders inside one another.

**What is read is moved:** written under the new name, read back, and only then deleted under
the old one. If the write fails, it stays where it was and is used all the same. If the old
name is empty, the new one is looked at once more, since the other product may have just moved
it.

**When it is not certain, the old entry is not read, moved or deleted.** The password is asked,
and "Remember" keeps it under the new name.

**Everything else follows the same rule.** Deleting a server, or moving one onto a name, clears
the new name and the old ones that are certainly its own, so an old password never comes back
for another server. The pages that say whether a password is saved look in the same places.
Only new names are ever written.

### Reading SpelaionDB's list of trusted folders
ADR-017 says SpelaionSSH never reads `trusted-workspaces.toml`. ADR-113's rule needs it on Linux
and macOS: a nested repository that only SpelaionDB knows, on a disk that is not connected now,
is named nowhere else. Without looking there, SpelaionSSH could take an entry that SpelaionDB
refuses to touch.

So it reads **the paths of the folders in that file, for this check only**. It never writes it,
and trusts nothing because of it: each product still asks for its own trust (ADR-017). A file
that is there and cannot be read counts as "not certain".

## What would be built
The item exists already ("A team folder's keychain entries follow SpelaionDB's new names").
- **Configuration crate:** the names, the check, and the list of old names a reference may read.
- **Core:** one function each to read (and move), to ask whether there is one, and to delete.
  They replace the direct calls in `secrets.rs:352`, `folders.rs:222` to `256` and
  `onboarding.rs:79`, for the app, the command line and the MCP server alike.
- **Tests**, with a keychain in memory and never the person's:
  - the three names above on each system;
  - two nested folders, both ways, under the new names and the old;
  - an old entry moved, a write that fails, and one that may be another's left alone;
  - a server deleted or moved leaves no old entry of its own behind;
  - by hand on Windows, both apps with a test folder: a bastion's password typed in one is not
    asked in the other.
- **Documents:** `docs/configuration.md` ("Secret references" still says a team's named password
  is not shared with SpelaionDB), `docs/agent-map/configuration.md`, and the release notes.

## Consequences
- A bastion's password, a proxy's and a named password of a team folder are typed once for both
  products, on Windows for the first time.
- No team folder can reach another's entries.
- Saved passwords move by themselves the first time each is used. Only on Linux and macOS, and
  only for team folders inside one another, are some asked once more.
- **Both products must be up to date.** SpelaionDB before 0.22 and SpelaionSSH before this do
  not find an entry that moved, and ask for it.
- If the two products had saved different passwords for one bastion on Windows, SpelaionDB's is
  used. If the server refuses it, the person is asked, as with any saved password that changed.

## What remains uncovered
- An old entry of a folder that is neither on disk nor in any list (deleted after its trust was
  removed) may be read by the folder around it, on Linux and macOS. ADR-113 has the same limit.
- SpelaionDB does not look at SpelaionSSH's list of trusted folders. A nested folder known only
  to SpelaionSSH, on a disk that is not connected, could have an old entry taken by SpelaionDB.
  It ends as entries move to the new names; closing it sooner is a change in SpelaionDB.
- On Windows, two folders whose paths differ only in upper and lower case (a setting per folder
  allows it) share their entries, as in SpelaionDB.

## Alternatives considered
- **Show and store Windows paths as `\\?\C:\…` everywhere**, instead of only in the names: people
  would see it in the tree and in the app's files, and every trusted folder would look new.
- **Keep the short path in `ssh-repo:` names**, which are ours alone: two forms of the same path
  in one list of entries, for nothing.
- **Move every entry at once when the app starts:** it would read passwords nobody is using,
  and on macOS each read may ask for permission.

## Revisit if
- SpelaionDB changes its names again: both products move together, with an ADR in each.
- Support for versions before this one ends: the old names, and the check, go away.

## What the owner decides
1. Should a team's bastions, proxies and named passwords use **SpelaionDB's names**, so that each
   is typed once for both products? *Recommended: **yes**.*
2. Should the passwords of a team's servers change **the same way**, so that no team folder can
   reach another's? *Recommended: **yes**.*
3. Passwords already saved: **move them by themselves** when it is certain whose they are;
   otherwise ask once more, and delete nothing? *Recommended: **yes**.*
4. To be certain, may SpelaionSSH read **SpelaionDB's list of trusted folders**, only the paths and
   without changing it? *Recommended: **yes**. With no, one rare case stays open: a folder inside
   another, known only to SpelaionDB and on a disk that is not connected.*
