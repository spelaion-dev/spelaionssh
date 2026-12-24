# ADR-016: License, repository and how work is done

- **Status:** Accepted
- **Date:** 2026-12-01
- **Decided by the owner:** 2026-12-01
- **Superseded in part by ADR-045** (2026-12-23): with a second owner, a pull request that
  touches a file of `.github/CODEOWNERS`, an ADR included, waits for the owner who is not its
  author. The text below is as it was accepted.

## Context
All the code is written by agents and nobody reviews it line by line: the compiler, the tests
and CI are the reviewer. For agents to work without stopping to ask, what they may do alone,
what waits for a person and where each thing is tracked has to be written down once.
SpelaionDB works this way (its `AGENTS.md`, ADR-012 and ADR-013) and it holds.

## Decision
**License and repository**
- Apache-2.0, with a Developer Certificate of Origin for contributions.
- A public repository, `spelaion-dev/spelaionssh`, from the first day.
- Everything in it is in English: code, comments, documents, interface keys' source text,
  tests and commit messages. The interface is translated (ADR-002).

**Branches and merging**
- `main` and `dev`. Nobody pushes to either: they change only through pull requests whose CI
  is green. Pull requests target `dev` and go through its merge queue; `main` receives
  releases from `dev`.
- One task, one short branch, named after who works on it and what, from an up-to-date `dev`.
- An agent merges its own pull request once CI is green. No person reviews it, with one
  exception: a pull request that touches a file listed in `.github/CODEOWNERS` waits for the
  owner's approval. That list holds the security files (host keys, secrets and their
  redaction, trust of team folders, agent access and the MCP server, updates, CI) and
  `docs/adr/`.
- Branch protection with required checks is turned on with the first CI (SSH-11); until then
  the same rules hold by agreement.

**Decisions**
- A decision is an ADR in `docs/adr/`, never only a comment or a work item. An agent may
  write one; it is accepted when the owner approves its pull request. An accepted ADR is not
  edited to change its decision: a new one supersedes it.
- An agent that finds an ADR in its way stops that part and proposes the new ADR; it does not
  work around it.

**Work tracking**
- Plane, workspace `spelaion`, project `spelaionssh` (identifier `SSH`). A work item is the
  unit of work; each release is a module; labels give the type, the area and the size.
- States: Backlog, Todo (ready: everything it needs is done), In Progress, In Review (its
  pull request is open), Done, Cancelled (with a comment saying why).
- Before starting, an agent takes an item from Todo, assigns it to itself and moves it to In
  Progress. Its "Constraints" and "Done when" are part of the task, and "Needs" lists the
  items that must be done first. Work found along the way is a new item in Backlog, not part
  of the current pull request.

**Order of work**
- Phase 0's experiments run at the same time as the repository's start (the workspace, CI,
  the test environment, the rules for agents), which do not depend on them. The rest of v0.1
  waits for the experiment it depends on.

**What can be tested, and by whom**
- The main machine is Windows 11, with Docker and WSL. The owner has a real Linux machine for
  measurements and passes by hand. There is no Mac: macOS is built and tested only on
  GitHub's runners.
- Skipped does not count as tested. What could not be tried on a system is written in the
  pull request, and for macOS that is the normal case for anything a runner cannot show.

## Consequences
- Agents work in parallel on items whose needs are done, without waiting for a person, except
  on security files and decisions.
- macOS problems that only a person at a screen would notice may reach users; the release
  checklist says so until someone can test there.

## Revisit if
A second person joins as an owner (then approvals of security files are by the other owner),
or a Mac becomes available.
