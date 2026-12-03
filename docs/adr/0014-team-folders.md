# ADR-014: Team folders: trust pinned to content, shared host keys, checks before merging

- **Status:** Accepted
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01
- **Builds on:** ADR-007 (host keys and prompts), ADR-008 (configuration, variables, secrets)

## Context
A team's repository tells every member's app where to connect and which of that person's
secrets to send there. That makes it a way in: after a `git pull`, a connection whose `host`
changed would send the member's password to another server; a secret reference changed to
`env:` something would read another secret; a hop changed to an external command would run
it. A colleague's mistake, or anyone who gets write access to the repository, is enough.
SpelaionDB met the same problem and solved it (its ADR-022 and ADR-075); this is that
solution for a shell.

## Decision
1. **Nothing from a team folder is used until the user trusts it.** Its connections are
   listed, and cannot be opened.
2. **Trust is pinned to content.** Trusting records a snapshot of every connection, folder
   file and network profile: all their fields except display names. Before an item is
   resolved it is compared with its snapshot; if it changed, or is new, nothing is resolved
   (no variable replaced, no secret read, no command run) and the user is shown what changed,
   field by field, before and after. Accepting records the new snapshot for that item only.
   - Snapshots live in the user's own directory: a repository cannot write them.
   - What the user changes through the app's own editor is theirs: saving records it.
   - `spelaionssh mcp` never asks: it refuses a changed item and says to review it in the app.
3. **Shared host keys.** A reviewed `known_hosts` in the team folder is checked before the
   user's own, so a newcomer's first connection to a bastion is already verified. It is part
   of the snapshots, read and never written, and a different key stays a blocking error.
4. **Onboarding in one step.** Before anything is resolved, every `${user.*}` variable and
   every named secret a connection and its route use are collected; the ones this person has
   not given are asked for together, once, and saved (variables to `user.toml`, secrets to
   the keychain). The dialog says variables are not for passwords.
5. **`spelaionssh check`** for the repository's CI and pre-commit. It reads only the
   repository, needs no trust and no keychain, and fails on: a file that does not load, a
   route that names something missing, a malformed variable, an invalid secret reference, a
   password written in a file or inside a `cmd:`, a private key anywhere in the folder, and
   agent access turned on. It warns about a broken `known_hosts` line and a production
   connection with agent forwarding.
6. **Several team folders open at once**, each trusted on its own, each a group in the
   connection tree, beside the personal one. A connection sees its own folder and the
   personal layer, never another team's.
7. **Saving asks where:** a new or moved connection goes to the personal directory or to one
   of the open team folders.
8. **Logins without passwords are the documented way** for teams: keys in an agent, and SSH
   certificates from a team's authority.

## Alternatives
- **Trust by path, granted once:** simple, and it is the hole described in the context.
- **Hashes instead of snapshots:** they detect a change but cannot show it; the user would
  accept blind.
- **A synchronisation server:** git stops being the reviewer, and it is one more thing to run.

## Consequences
- Git and code review stay the place where a team's changes are decided; the app adds a
  second look on each member's machine before their secrets move.
- After a pull that changes many items, a member accepts them; a batch is reviewed as a list.

## Revisit if
Reviewing changes after every pull proves too heavy for large teams; then signed commits
from named reviewers could stand in for the second look.
