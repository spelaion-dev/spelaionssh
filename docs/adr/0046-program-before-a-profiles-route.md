# ADR-046: The program of a personal network profile runs before its route opens; a team folder's does not

- **Status:** Accepted
- **Date:** 2026-12-30
- **Accepted by the owners:** 2026-12-30 (@petilolz, and @frglez by approving the pull request that
  brought it)
- **Builds on:** SpelaionDB's ADR-076 (the `[before]` table and how its program runs), ADR-006
  (routes), ADR-011 and ADR-035 (agents), ADR-014 (trust), ADR-017 (the files shared with
  SpelaionDB), ADR-018 (only the person chooses a program), ADR-021 (a server's connections) and
  ADR-023 (the encrypted export)
- **Amended by:** ADR-047 (who shares a run of the program, and what waits for it)
- **Decides:** SSH-405

## Context
A network profile is a file the products share. SpelaionDB lets one have a `[before]` table: a
program, its arguments and a time limit, run before the profile's route opens, to bring a VPN up
for instance. SpelaionSSH reads the table and refuses every server that goes through such a
profile (SSH-398): opening it as if the table were not there would send the connection down a way
its author did not mean.

So a person who works behind a VPN cannot use here the profile that works in SpelaionDB. What
they have is ADR-018's `before_connect`, set again on each server and with a tool of its own.

SpelaionDB also runs the program of a repository's profile once the folder is trusted. Here "a file
of a repository can never choose a program to run", and ADR-018 was accepted on that.

## Decision
1. **The program runs when a server of the person's goes through a profile of the person's.** Both
   files are in their own folder. Two cases stay refused, each saying why:
   - **A team folder's profile**, whoever's server goes through it: the repository would choose the
     program.
   - **A team folder's server that names a profile only the person has.** The profile is theirs, but
     the repository would choose when it runs.
2. **It runs as in SpelaionDB's ADR-076.** A program and a list of arguments, never a shell; no
   window and no input. Only `${user.…}` is replaced, each inside its own argument, and the program
   and the arguments are judged again after that. The program is a name on the `PATH`, an absolute
   path or one under the home folder, found before it starts and never in the current directory.
   Nothing of the server and no secret is given to it. It has to end with 0 within its time limit
   (30 seconds unless it says, 600 at most), or nothing is opened.
3. **The limit covers what it started.** At the limit, or when the person cancels, the program and
   the processes it started are stopped together. On Windows it does not run at all if the system
   refuses to hold them together. Two are not stopped, and the failure says that something may still
   be running:
   - **One that runs as another user** (`sudo`), which is not ours to stop.
   - **One that the program set apart from itself on purpose**, by leaving its process group on Unix
     (`setsid`) or its job on Windows (`CREATE_BREAKAWAY_FROM_JOB`), as what starts a service does.
     Windows could refuse it, and then the program itself would fail with "Access is denied".
4. **What a program that ended by itself left running stays**, also when the app closes. Its output
   is read, and dropped, while the app runs. Once the app closes nobody reads it: one that still
   writes there gets an error, and may end because of it. Until now the output of a server's tool
   was closed half a second after the tool ended.
5. **Once per route.** It runs before the first connection of a server's route opens, not while one
   is up, a second connection to the same server included. The connection test and an external tool
   open a route of their own, so they run it too. One run at a time for each profile: opening
   thirty servers behind a VPN does not start it thirty times at once, and whoever was already
   waiting when a run began shares its result.
6. **Only for what the person starts.** A transfer that goes on by itself or a forward that starts
   with a session never makes it run: if the route is gone, they fail and say so. The tabs that
   connect when the app starts do, where the person turned that on. It must be safe to run twice,
   since the next click may run it again, and the editor says so.
7. **An agent never makes it run.** Its call to such a server is refused whether or not the route is
   up, before a secret is read, without naming the program. When an agent proposes a server that
   goes through such a profile, the review says which program would run.
8. **Its output is shown to who opened the route and kept nowhere:** in the terminal, or with the
   error of whatever it stopped. Never in the session's log, the app's log, the audit or an agent's
   answer.
9. **No import brings one.** The encrypted import still refuses a profile that has the table: it
   writes to the person's own folder, where the program would run with nobody having read it. The
   imports from other programs never write one.
10. **The file does not change.** The editor shows and saves the table's three fields.

A server that also has a `before_connect` runs that tool first, then the profile's program. Both are
started by the same code, so the tool is now also stopped with what it started.

## Consequences
- The rule of `AGENTS.md` stands as it is written.
- The first trust of a folder does not list the programs its files name, because none of them runs.
- A team that shares a profile with `[before]` cannot use it here. Each person writes theirs, with
  a server of their own.
- Servers behind one profile each have their own route, so opening another one later runs the
  program again.
- The code that holds a program and what it started is in this repository. `spelaion-common` has it
  too, but for its own use, and it waits for the outputs to close, which a VPN may never do. One
  copy for the three products is worth an item there.

## Alternatives
- **Refuse what asks to be apart** on Windows, so that nothing outlives the limit. The clients that
  start a service of their own that way would not run, `setsid` cannot be refused on Unix, and what
  asks for it means to last.
- **A team folder's too, once trusted**, as SpelaionDB. It changes the rule above, and needs the
  first trust to list the programs, which today shows no contents.
- **Ask the first time a team folder's server uses a profile of the person's**, as ADR-018 does with
  a tool. It fits the rule. It is left out until someone needs it: the question and its answer would
  need words and a record of their own.
- **For agents too**, as SpelaionDB, or when the route is already up. An agent would then depend on
  a program it cannot see, and "only the person" would have an exception.
- **Tell people to use `before_connect`.** It works, and the profile shared with SpelaionDB still
  could not be used.

## Revisit if
- Both owners want a team folder's program to run. The list in the first trust comes first.
- People need a program that stays running while the route is open: that is another kind of profile.
