# ADR-004: Sessions live in the core; windows, tabs and panes are views

- **Status:** Accepted, conditional on phase 0 (experiment 3)
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01

## Context
The product needs several windows, split panes, and tabs that move between windows without
dropping their connection (WORK-2, WORK-3). If a session belonged to the page that opened it,
closing or reloading that page would end it, and moving it would mean reconnecting.

## Decision
- A session is an actor in the core, identified by an id, with one lifecycle enum. It knows
  nothing about windows.
- A view attaches to a session and detaches from it. A session can have no view for a moment
  (while it moves) and more than one (the same session in two windows).
- A view that attaches receives the session's buffered output first and then the live stream
  (ADR-005), so its screen is rebuilt.
- The layout of a window (its tabs, their panes, the session each pane shows) is the page's
  state, saved through the core so it can be restored (WORK-6).
- Closing the last view of a live session asks before ending it. The app exiting ends every
  session; there is no background process.
- Moving a tab between windows is a command (a menu, a shortcut, and dropping a tab outside
  its window), not something the page does by itself.

## Consequences
- The page holds no session state it cannot get again from the core.
- The buffer costs memory per session, bounded by a setting (PERF-4).

## Revisit if
Experiment 3 shows that a window costs too much memory to keep several open (PERF-3), or that
rebuilding a screen from the buffer is visibly wrong for full-screen programs.
