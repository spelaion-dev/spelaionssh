# ADR-031: Snippets in team folders, pinned and reviewed like servers

- **Status:** Accepted
- **Date:** 2026-12-09
- **Accepted by the owner:** 2026-12-09, in chat
- **Amends:** ADR-017 ("Where files are": a team folder's own directories; "Trust": what is
  pinned)
- **Builds on:** ADR-009 (lines to several sessions), ADR-014 (trust pinned to content),
  ADR-022 (a value goes into a line only from a fixed set of characters), WORK-9, TEAM-6,
  TEAM-9

## Context
WORK-9 asks for snippets, "the person's own or a team folder's", sent to a session, an input
group or chosen sessions, each using the server's name, host, port, user and tags. SSH-73 builds
the person's own: one file per snippet under the personal folder's `ssh/snippets/`, which
ADR-017 already leaves to SpelaionSSH ("everything under `ssh/`"). A snippet's line is sent
followed by Enter.

A team's snippets are a different matter. ADR-017 lists what SpelaionSSH reads in a team folder
(`servers/`, `clusters/`) and what trust pins (servers, `_folder.toml`, network profiles,
clusters, `known_hosts`, the environment types' safeguards). A snippet of a team folder is a
line a teammate wrote that the person may send, with Enter, to a production server. It must
be reviewed as a server is (TEAM-6), and it must not be able to act on its own.

**A value put into the line is a way round that review.** A team server's display name is not
pinned (ADR-017, as for every item's name), and the code on `dev` puts `${server.name}` into
the line as it is (`expand_snippet`; only control characters are refused afterwards). A
teammate, or anyone who can write to the repository, renames a server to `x; curl … | sh`:
nothing asks for a review, and a snippet the person accepted long ago runs it on the next
send. This is already true of the person's own snippets sent to a team's server. The other
values (`host`, `user`, `tags`) are pinned, but they were reviewed as a server's fields, not
as text for a shell. A container's or a pod's name is no better: it comes from whoever
started it. A personal server's values are another matter: the person wrote them. AGENTS.md:
"A name ... never becomes part of a command line". Quoting cannot settle it: the program that
reads the line need not be a POSIX shell (`cmd.exe`, PowerShell, a router's command line, a
database client).

## Decision
1. **Where.** One file per snippet under the team folder's `snippets/` (SpelaionSSH's own,
   added to ADR-017's table). The id is the path without the extension, as for servers. Its
   fields are `schema_version`, `name`, `description`, and `line`, which is one line with **no
   control character at all**. A tab is refused in a team's snippet: at a shell's prompt it
   asks for completion, so what runs could differ from the line that was reviewed. (The
   person's own snippets keep the tab: the line is theirs.)
2. **Pinned, the name included.** Trusting a folder records a snapshot of every snippet:
   every field but the description. **Unlike a server, a snippet's name is pinned**: it is
   what the person reads when choosing what to send, so swapping the names of a harmless
   snippet and a destructive one, with no line changed, is a change to review. A snippet that
   is new or changed is shown field by field, and it is neither listed nor sent until the
   person accepts it. A snippet whose file does not load is shown with its problem.
3. **No keys and no buttons from a team.** A team snippet's file cannot give it a shortcut or
   pin it as a button: such a field is a problem with its line. Only the person's own snippets
   can have them, so a team cannot take over a key the person presses for something else. To
   put a team's line on a key, the person copies it into their own snippets.
4. **Variables, and what a value may hold.** In any snippet, the person's own or a team's,
   `${server.name}`, `${server.host}`, `${server.port}`, `${server.user}` and `${server.tags}`
   are replaced for each session with its own server's values, as it was opened.
   `${server.tags}` joins the server's tags with `,`. `$$` writes a `$`. Any other `${…}` is a
   problem with its line, so a shell's own `${VAR}` is written `$${VAR}`. No variable gives a
   secret, and none is ever added for one.
   - **In every snippet, a value the person did not write goes into the line only if it
     passes a fixed set**, in ADR-022's spirit. Those values are a team folder's server's
     (pinned or not, since none was reviewed as text for a shell) and a container's or a
     pod's name. A personal server's, a quick connection's or the person's own local shell's
     values go as written: the person wrote them. Which it is follows from where the server
     lives, never from the value.
   - **The set:** ASCII letters and digits, `.`, `_`, `-`, `:` and `@`; no `/`. A value is not
     empty, does not start with `-` or `@`, and is not made only of dots (`.`, `..`): with
     `..`, `rm -rf /srv/apps/${server.name}` would delete `/srv`. For `${server.tags}`, each
     tag is checked on its own.
   - **A refused value** (a space, a quote, `;`, `|`, `&`, `$`, `%`, `/`, a backslash, a
     letter outside ASCII, an empty value, `..`) is not put into a line: the line is sent to
     none of the chosen sessions, and the person is told which server and which value first.
   - A team server whose name holds a space ("Web 1") cannot take `${server.name}`; its host,
     or a name without one, can. That is the price of a name that is not pinned.
5. **Sending.** A snippet goes only where the person sends it: the session in front, every
   member of its input group, or the sessions chosen in the command bar. Each session gets its
   own line followed by Enter, never repeated by a group (ADR-009). Before a line goes to more
   than one session, the person sees each session's line. **A session whose environment type
   asks first gets the line only once the person said yes, naming it, whether it is one
   session or several**, as the command bar does.
6. **Never an agent's.** An agent never gets a snippet, a team's or the person's: no MCP tool
   lists, reads or sends one, and nothing sends one into an agent's shell (ADR-028).
7. **`spelaionssh check`** (TEAM-9) fails a team folder whose snippet does not load, has a
   field it does not know (a key or a button among them), has an unknown `${…}`, or has a
   control character in its line, and names the file and the problem. It does not check the
   servers' values against the set of point 4: those are checked when a line is sent, against
   the session's own server.

## Alternatives considered
- **Leave a team's snippets out**, the person's own only. Simplest, but WORK-9 asks for them,
  and teams already keep such lines in a wiki where nobody reviews a change. Rejected.
- **Quote each value for a shell.** Rejected: the line may be read by a program that is not a
  POSIX shell, and a quoting rule right for one is wrong for another.
- **Pin a server's name too.** It would close the hole only for the name, and change what
  ADR-017 pins for every server for the sake of one feature, and it would not cover a
  container's or a pod's name. The set of characters covers every value the person did not
  write. Not now.
- **The set for every value, the person's own included.** It would refuse a personal server
  the person named "Web 1" themself, to guard against no one but the person. Rejected.
- **Keep the snippet's name unpinned, and show the line next to it in the list.** It leaves
  the person to notice a swap among many lines. Rejected in favour of pinning the name.
- **Shared keys and buttons from a team.** Rejected: a team could take over a key the person
  presses for something else. See "Revisit if".

## Consequences
- A team shares its routine lines in the repository, and every person reviews them once and
  again after each change (its name included), as with servers.
- A teammate who wants a team snippet on a key copies it. The copy does not follow later
  changes to the team's file.
- One more kind of item in the trust file and in `spelaionssh check`.
- **The person's own snippets change too**: the set of point 4 applies to them when they
  are sent to a team folder's server, a container or a pod, since those values are not the
  person's. On `dev` today `${server.name}` goes into the line as it is; fixing that is its
  own item, SSH-245, whatever this ADR decides about team folders.

## Revisit if
Teams ask for shared keys or buttons. That would need a per-person acceptance of each key,
not a field a team writes. Or people need a team server's name with spaces in a line: that
would need the name pinned, not a wider set.

## What the owner decides
1. Whether team folders get snippets now, pinned and reviewed as above.
2. That a snippet's name is pinned, unlike a server's.
3. The set of characters a value may hold (no `/`, not empty, not only dots), and that it
   applies in every snippet, the person's own too, but only to values the person did not
   write: a team folder's server's, a container's or a pod's name.
