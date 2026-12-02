# Store

`crates/spelaionssh-store`: the local SQLite file (ADR-013), `ssh/state.db` in the personal
folder. Audit entries, the windows to restore, recent servers.

## State
An empty crate. It arrives with SSH-45; the workspace to restore with SSH-46; the audit's
first writer with SSH-60.

## Rules
- Typed functions only: no SQL leaves the crate.
- WAL mode. The app and `spelaionssh mcp` open it at the same time.
- Migrations are numbered and run at open. A file from a newer version is refused.
- Audit entries are appended, never changed. An agent's call is written before its result is
  returned, and a refused call is written too.
- Never a secret, and never a session's output.
- Losing the file loses history and layout, never a connection: connections are files.

## Tests
Two processes writing at once; every migration from the first version; a newer file refused.
