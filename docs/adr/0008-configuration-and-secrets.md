# ADR-008: Configuration shared through git; variables and secrets by reference

- **Status:** Accepted (the exact schema of the files is SSH-6, and ends in an amendment here)
- **Date:** 2026-12-01
- **Decided by the owner:** 2026-12-01 (shared through git; per-person values outside the
  repository; no vault in a repository; the same `.spelaion/` folder as SpelaionDB)

## Context
SpelaionSSH is for teams: the list of servers, their folders, bastions and settings is one
thing the whole team keeps, reviews and changes together. WinSSHTerm does it with a shared
file and a master password. SpelaionDB does it with TOML files in a git repository, values
that differ per person named as variables, secrets referenced and never stored, and trust
asked before a shared folder is used (its ADR-009 and ADR-022). People who use both products
would rather learn one model, and bastions are the same for a database and for a shell.

What differs per person in a team is small and repeats: a user name, a key, one or two
passwords used on hundreds of servers. The shared files must be able to say "this person's
user" and "this person's directory password" without holding either.

Considered and rejected by the owner (2026-12-01): a vault inside the repository, with the
team's common passwords encrypted for each member's key. It needs no other tool, but removing
a member means changing every password in it, git's history keeps the old ciphertexts forever,
and reviewers cannot see what changed. SpelaionDB rejected it for the same reasons.

## Decision
- **TOML files a person can read and diff**, one per connection and per network profile;
  folders are directories, each with a file of the defaults it gives; stable ids; a schema
  version in every file. The app rewrites a file keeping its comments and order, so a change
  made in the editor is a small diff.
- **Layers:** the team's repository folders, then the user's own directory (outside any
  repository), then environment variables. Personal connections live in the user's directory.
- **Folders give defaults** (user, authentication, route, terminal options, tone) that their
  subfolders and connections inherit and may override. The resolved value of every setting can
  be shown with where it came from.
- **Variables for what differs per person:** `${user.<name>}` in any field of a shared file is
  replaced by the value in that person's own `user.toml`. They are for values that are not
  secret: a user name, the path of a key. A missing one is asked for, once (ADR-014).
- **Secrets by reference, never by value.** A password or passphrase in a file is a reference:
  - `keychain`: an entry of the system's keychain named after the connection;
  - `keychain:<name>`: a named entry, the same for every connection that names it, so one
    password typed once serves hundreds of servers and is changed in one place;
  - `prompt`: asked every time, never stored;
  - `env:<VAR>`, `op://…` (1Password), `cmd:<command>`: the team's secret manager, for
    passwords the whole team shares.
  Values are read when connecting, live in memory, and never reach files, logs, the session
  log, audit entries or agents.
- **Nothing secret is ever written to a repository, in clear or encrypted.** No passwords, no
  private keys. Keys are paths outside the repository.
- **Keychain entries of a team folder carry that folder's path in their name**, which a
  repository's files cannot choose, so two repositories never share an entry and one cannot
  ask for another's password.
- **A team folder cannot turn agent access on** (ADR-011): only the personal layer can.
- Files are written atomically. A file written by a newer version is refused, not rewritten.
  An unknown field is an error with its line, not something ignored.
- **Moving personal connections between machines:** an export encrypted with a passphrase
  carries them and their secrets; importing puts the secrets in the new keychain. Team folders
  are never in it: they move with their repository.
- **One team folder for both products.** A team's folder is the same `.spelaion/` that
  SpelaionDB uses: SpelaionSSH keeps its servers in a subfolder of its own and reads the
  bastions and proxies already defined in `tunnels/`, so they are written once for a database
  and for a shell. SpelaionDB reads only `connections/` and `tunnels/` there (checked in its
  loader on 2026-12-01, at commit `89437a7`), so the new subfolder does not affect it. The
  personal directory is SpelaionSSH's own.

## Consequences
- A newcomer clones the repository, opens it, and is asked for their few values once.
- No master password: the system's keychain is each person's vault.
- A team that shares passwords needs a secret manager, or types them at a prompt.
- A machine without a keychain can use keys, agents, `prompt`, `env:` and `cmd:`.

## Revisit if
Teams without a secret manager ask for shared passwords more than they fear the costs above;
that would be a new ADR, not a quiet change to this one.
