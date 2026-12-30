# ADR-047: Who asked before a profile's program ended shares its run, and the route's passwords are read after it

- **Status:** Proposed
- **Date:** 2026-12-30
- **Amends:** ADR-046 (its point 5: whoever was already waiting *when a run began* shares its
  result) and says two things that ADR-046 and ADR-018 left open: when a route's passwords are read,
  and that on Unix the program has no terminal
- **Builds on:** ADR-008 (secrets by reference), ADR-018 (a server's own tool), ADR-021 (a server's
  connections)
- **Decides:** SSH-444

## Context
The review of what ADR-046 brought found three things in the way it was first built:

- **Waiting twice.** Only who was already waiting when a run began shared its result. So the first
  of several servers opened together ran the program alone, and the rest shared a second run. With
  the VPN down, they waited for the time limit twice, and more when several things were opened on
  the same server.
- **Passwords too early.** A password may come from a command (`cmd:`, `op://`), and the command may
  need the very network the program brings up. It was read before the program ran, so it failed.
- **A question nobody sees.** On Linux, a `sudo` inside the program asked for its password on the
  terminal the app was started from, if there was one, and waited there until the time limit.

## Decision
1. **Who asks before a run ends shares its result**, whichever server it is for and whether it went
   well or not, if the program and its arguments are the same. The time counts from when the person
   opens something, not from when its turn comes. Who asks once the run has ended starts another.
2. **A server's own tool still goes first.** When it ran for this request, a run of the profile's
   program that ended before the tool did is not shared: the tool may be what the program needs.
3. **The passwords of a route are read after everything that runs before it**, the server's tool
   and the profile's program, and not at all if one of them fails. It is so for whatever the person
   starts. A route with nothing to run first reads them when it did. The program may take minutes:
   a saved password that is of another server by then, because the person changed the files
   meanwhile, is not used, and it is asked.
4. **On Unix the program leads a session of its own**, so it has no terminal. A `sudo` that needs a
   password fails at once and says so, instead of waiting. The server's tool too: the same code
   starts both.

## Consequences
- With the VPN down, several things opened together wait for the program's time limit once at most.
- What fails fast is not tried again for who asked meanwhile, even if the network came back in
  between: they open it again, as with any failure.
- `sudo` does not see the credentials it remembered for the terminal the app was started from. A
  program that needs it wants a rule with no password in `sudoers`, or a graphical helper
  (`SUDO_ASKPASS` with `sudo -A`), as when the app is started from the desktop.
- Closing the terminal the app was started from does not reach the program.
- `process-wrap`, which the shared code already uses, starts the session: `std` and `tokio` only
  could with `unsafe` code of the project.
- A password is read while the route's stage is shown, and closing the tab does not wait for it.

## Alternatives
- **A result that serves for some seconds after it ended.** It would save a run when servers are
  opened one after another, and use a result that may be old. The program has to be safe to run
  twice, and one that finds its VPN up ends at once.
- **One run for each request**, the simplest to explain. Thirty servers would run it thirty times,
  one after another.
- **Read the passwords first and again if one fails.** It would run the person's command twice, and
  one that asks something would ask twice.
- **Close the program's input alone**, as until now. `sudo` does not read its input: it opens the
  terminal.

## Revisit if
- A program needs the terminal the app was started from. None is known to.
