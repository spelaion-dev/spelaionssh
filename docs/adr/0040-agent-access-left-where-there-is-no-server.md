# ADR-040: A new server never starts with the agent access or the password an old one left at its path

- **Status:** Accepted
- **Date:** 2026-12-22
- **Accepted by the owner:** 2026-12-22, in chat ("Accept all five", for ADR-038 to ADR-042: the
  four answers below, as recommended)
- **Amends:** nothing. It keeps what ADR-011 (agents get nothing until the person turns it on)
  and ADR-035 (an accepted proposal has no agent access) already promise. The texts it adds are
  under "What changes in other documents"; they come with the implementation (SSH-319).

## Context
Agent access and saved passwords belong to a server by its path: its folder and its file's name.
Moving or deleting a server in the app takes both along or away. But a server can also go
without the app: its file is deleted in the file manager, a `git pull` removes it, a branch does
not have it, or an older SpelaionSSH moved it. Then its line in `ssh/agents.toml` and its
password stay, and **the next server at that path gets them**. The person adds "web" months
later, and agents can already run commands on it, though nobody turned that on. If it has no
password of its own, it is offered the old one's.

What the code does today:
- **Nothing shows what is left.** `Config::agent_access`
  (`crates/spelaionssh-config/src/config.rs`) ignores a line whose server is not there, and the
  Security page lists only servers that exist.
- **Moving and deleting in the app are right.** `crates/spelaionssh-config/src/folders.rs` and
  `crates/spelaionssh-core/src/folders.rs` take the access and the password with them.
- **Creating clears nothing.** These write a server at a path without looking at what is there:
  - the new-server form and Duplicate (`save_new` in
    `apps/desktop/src-tauri/src/connections.rs`);
  - the imports, in the app and in the CLI, and an agent's accepted proposal (`save_import` in
    `crates/spelaionssh-config/src/import.rs`), so today **even an accepted proposal could start
    with agent access**, against ADR-035;
  - the encrypted import (`crates/spelaionssh-core/src/transfer/mod.rs`), which removes the old
    password but not the access;
  - a new cluster (`apps/desktop/src-tauri/src/clusters.rs`), whose access has the same problem.
- **A team folder's new server is not used until the person accepts it** (ADR-014), but
  accepting it does not look at what is left at its path either.
- **Passwords left behind cannot be listed.** The app asks the system's keychain for one name at
  a time (`Keychain` in `crates/spelaionssh-core/src/secrets.rs`), so it finds a password only
  if it knows the path.

What holds whatever is decided: nothing of the person's is deleted without saying so, and a team
folder that is out of reach (a drive not connected, a closed folder) does not lose its lines.

## The options
- **A. Leave it.** Rare, and silent when it happens: agents on a server where the person never
  allowed them.
- **B. Remove what is left as soon as the server is not there,** when the app starts or reloads.
  It cannot tell a server that is gone from one that is on another git branch or a drive that is
  not connected. The person would lose access they gave, by changing branch.
- **C. Clear the path when a new server is put there.** At that moment there is no doubt: the
  server is new, and what is left belonged to another.
- **D. Show what is left, and let the person remove it.** Nothing goes by itself. On its own it
  relies on the person looking.
- **E. Give the new server another name** when something is left at its path. The person asks for
  "web" and gets "web-2", with no reason they can see. The leftover stays.
- **F. Give each server an identity of its own,** written in its file, and tie the access to it.
  The complete answer on paper. A copied file carries the same identity, a repository could
  choose one that already has access, and it is a new field in every file.

## Recommendation: C and D

### 1. A new server starts with nothing
Whenever the app or the CLI creates a server or a cluster at a path, it first removes the agent
access left there (the server's own and its containers') and the saved password, and then writes
the file. This holds for every way of creating one listed above, through one function of the
core.
- **The person is told,** when there was something: "Agent access left by an earlier server at
  this path was removed." The same for a password.
- **Agent access is strict.** If it cannot be removed, or `agents.toml` does not load, the
  server is not created and the message says why, as moving a server does today.
- **The password is not.** If the keychain does not answer, the server is created and the person
  is told that an old password may still be there. On a Linux with no keychain, the other rule
  would stop them adding servers at all.
- What the action itself brings is written after: a password typed in the form, or the one an
  encrypted import carries.

### 2. A team folder's new server too
- When the person accepts a **new** server or cluster in the review, it starts with nothing in
  the same way, and the review says so when something was left there. The same when they trust a
  folder, for everything in it.
- **Changing branch loses nothing.** A server that disappears and comes back as it was, without
  the person having accepted its removal, is not new: there is nothing to review, and it keeps
  its access and password. If they did accept the removal, it comes back as new.
- A closed folder keeps its lines and its trust, so opening it again changes nothing.

### 3. The Security page shows what is left
Under the servers, only when there is something to show, "Access with no server":
- **One row per path,** with its folder, what agents could do there and "Remove". Removing it
  also removes the password saved at that path, and the question says both. For a team folder
  the row adds that the server may be on another branch.
- **Apart, "Folders not available now":** the lines of a team folder that is closed or out of
  reach. They are not presented as left over. They can be removed one by one, and the question
  says that the folder cannot be read, so the server may still exist.
- **No "Remove all", and nothing goes by itself.**
- A server whose file exists and does not load is not in the list: it is there, with a problem.

## What is not covered, and is said
- **A file the person puts by hand in their own folder,** at a path with something left, gets it.
  The app cannot tell that file from the one that was there. The list lets them clear it before.
- **A server that a pull changes** instead of adding keeps its access once the person accepts
  the change, as today: the review shows each field that changed.
- **Passwords left with no line in `agents.toml`** cannot be shown. They are removed when a
  server is created at their path, so no new server is offered one. The libraries behind the
  keychains can search, but the app does not use it, and nobody has checked that it works alike
  on Windows, macOS and Linux.

## What changes in other documents
With the implementation:
- **`docs/product-spec.md`**, MCP-2: "A server or cluster that is new at a path starts without
  access, whatever was there before." CONN-6: the same for its saved password.
- **`docs/mcp-security.md`**: that claim, with a test for each way of creating a server, and the
  hand-written file under "Not covered".
- **`docs/contracts.md`** and **`docs/agent-map/`**: the core's function, and that nothing
  creates a server without it.
- **The guide**: the list and what "Remove" does.

## Alternatives considered
- **Asking, when creating, whether the new server keeps the old access.** The person would have
  to know what an old server had. Turning access on is one click, on purpose, afterwards.
- **Removing the lines of folders that have been out of reach for months.** No number of months
  is right for someone's external drive.

## Consequences
- That a new server is one agents cannot use becomes true whatever was at its path.
- Someone who deletes a server's file by hand and adds it again in the app has to turn agents on
  and type the password again. The app tells them why.
- Creating a server depends on `agents.toml` being readable. When it is not, agents have
  nothing, and the message says which line to fix.
- Deleting a folder should also say when the keychain kept a password, as deleting a server
  does: `Core::delete_folder` drops that answer today. SSH-319 fixes it.

## Revisit if
Servers get an identity of their own for another reason, which would bring F back; or listing the
keychain proves reliable on the three systems, which would let the page show passwords left
behind too.

## What the owner decides
Decided on 2026-12-22: all four, as recommended.

1. When a new server or cluster is created at a path where something was left, does the app
   remove the old agent access and password, and say so? **Yes** (recommended) / no.
2. The same when you accept a new server of a team folder? **Yes** (recommended) / no.
3. Should the Security page list the access that has no server, for you to remove one by one,
   with nothing removed by itself? **Yes** (recommended) / no list / remove it automatically.
4. A team folder that is closed or out of reach: show its access apart, never as left over, and
   removable only by hand after a question? **Yes** (recommended) / show it, but do not let it be
   removed.

## Items that follow ("Needs: SSH-315")
- SSH-319, the implementation, as decided.
