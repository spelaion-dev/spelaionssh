# ADR-013: Local SQLite for the audit, the workspace and recents

- **Status:** Accepted
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01
- **Amended by:** ADR-038 (the person may clear the audit from the app; a record of the clearing
  stays)

## Context
Some state is local to a machine, grows over time and is written by more than one process:
the audit (written by the app and by `spelaionssh mcp`, read by the app), the workspace to
restore, recent connections. TOML files are for what people read and share (ADR-008).
SpelaionDB keeps its own in SQLite in WAL mode (its ADR-011).

## Decision
- One SQLite file in the user's data directory, in WAL mode, owned by `spelaionssh-store`.
- It holds: audit entries, the saved workspace (windows, tabs, panes), recent connections and
  the app's own bookkeeping. Never secrets, never session output.
- Migrations are numbered and run at open; a file from a newer version is refused.
- Audit entries are appended, never edited. Their retention is a setting.

## Consequences
- The app and the MCP command can run at the same time on the same file.
- Losing the file loses history and layout, never connections.

## Revisit if
The store needs to be shared between machines; it is not designed for that.
