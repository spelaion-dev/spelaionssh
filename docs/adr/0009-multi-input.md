# ADR-009: Multi-input: input groups owned by the core

- **Status:** Accepted
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01

## Context
Typing the same thing into several sessions at once is a main reason to use this kind of tool
(WORK-4, WORK-5), and the most dangerous thing it does: one line can reach fifty servers.
Sessions of a group can be in different windows.

## Decision
- An input group is a set of sessions held by the core. A session is in at most one group.
- Input written to a member is written by the core to every member, in the same order to
  each. The page does not fan out keystrokes.
- A session that is not connected is skipped and the group says so; it does not receive the
  input later.
- Every member shows, as text and with a marker, that it is in a group and how many sessions
  the group has. The marker is visible in every window.
- Pasting several lines into a group asks first and names the number of sessions.
- A production connection (red tone) joining a group asks first.
- Input from an agent is never broadcast.
- A command bar sends one line to chosen sessions without making a group.

## Consequences
- One place to test ordering and the rules above.
- Sessions in a group see the same bytes, whatever each one's screen size or state: it is the
  user's job to know they are at the same prompt.

## Revisit if
Users need per-session variables in a broadcast line (a host name, an index); that would be a
feature of the command bar, not of the group.
