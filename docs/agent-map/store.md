# Store

`crates/spelaionssh-store`: the local SQLite file (ADR-013), `ssh/state.db` in the personal
folder. Audit entries, the windows to restore, recent and pinned servers.

## State
The file, its migrations and recent connections are in (SSH-45); the audit, migration 2
(SSH-60): `audit_entry`, one row per call of an agent, with triggers that refuse an update or a
delete from any program, and `append_audit` / `audit` (latest first). `audit_query` filters by
connection, cluster, tool and outcome, searches with `search` (`LIKE ... ESCAPE '!'`, the text's
own wildcards escaped by `like_pattern`) and pages with `older_than`, a sequence: a page never
overlaps or skips the one before while another process appends (SSH-261,
`tests/audit.rs`). The workspace to restore,
migration 3 (SSH-46): `workspace_window`, `workspace_tab` and `workspace_node` (each tab's layout
in preorder, a node naming its parent), saved whole every time; and `app_run`, whether the app
is running, so the next start knows a crash from a close. A tab whose rows make no layout is
left out when read, never an error. Pinned servers, migration 4 (SSH-137): `pinned_connection`,
keyed as `recent_connection` is, in the order they were pinned; a server's move carries its pin
and its recent row to its new key (`moved`, one transaction) and its deletion drops both
(`forget`); a folder's servers go together, in one transaction (`all_moved`, `forget_all`, SSH-304). The files panel's sizes, migration 6 (SSH-266): `workspace_window`'s
`files_width` and `files_local_share`, NULL for the default, and anything that cannot be a size
(`FilesPanel::checked`) written and read as NULL. Proposals of connections, migration 7 (SSH-275, ADR-035): `proposal` (waiting, then accepted
or refused once: a trigger refuses any other change, and a delete), `proposal_item` (each
checked item as JSON, by its number in the agent's call; never changed or deleted),
`proposal_origin` (the mark of a connection added from one, keyed as `recent_connection` is,
moved by `moved` and dropped by `forget`), and `audit_entry.proposal`. `add_proposal` counts
the waiting items, stores the proposal and appends its call's audit entry in one transaction;
`answer_proposal` changes the state, writes the marks and appends the answer's entry together.
Its tests are `tests/proposals.rs`. A call's session and duration, migration 8 (SSH-301):
`audit_entry.session` (one run of `spelaionssh mcp`) and `duration_ms`, both written with the
entry and NULL in the ones from before and in what the person did in the app. `audit_page` is
`audit_query` with how many entries the filters keep in all, one condition (`AUDIT_KEPT`) for
both in one read transaction; `audit_sessions` groups the entries by session, its counts without
`approve_in_app`, which is the person's answer and no call. `tests/fixtures/state-0.10.0.db` is a
file the released 0.10.0's own store wrote, kept to see it migrated. The person's clearing of the audit, migration 9
(SSH-317, ADR-038): `audit_entry.cleared_count`, `cleared_oldest_ms` and `cleared_newest_ms`,
which a `clear_audit` entry must have and no other may (`CHECK`), so `append_audit` cannot write
one; and the rule that replaces "never deleted": an entry goes only when a later `clear_audit`
exists, and a `clear_audit` never goes. An insert over an entry is refused by a trigger too:
`REPLACE` deletes the row in its way without firing a delete trigger. `clear_audit` appends the
record and then deletes, in one transaction, so the record takes the next number before any is
free; `audit_clearable` counts first, and its `up_to` keeps what is appended meanwhile. Then
`wipe_deleted` leaves nothing of it in the file: `secure_delete` blanks the pages freed, the log is
truncated, and the file is rewritten (`VACUUM`), because SQLite does not blank what is unused in a
page it still uses and a small table's text stayed there. `calls_only` leaves the clearings out.
Its tests are `tests/clearing.rs`. Migration 10 (SSH-331) refuses an insert over a `proposal` or a
`proposal_item` too; a new table whose rows are never deleted needs the same rule beside its delete
trigger. Each adds its tables as a new migration. Retention (ADR-013: a
setting) fits the same rule: it writes its record first.

## How it is built
- `Store` is a handle to an actor: one thread owns the `rusqlite` connection and runs the
  calls of every clone in order. Its methods are `async` and never block a runtime thread.
- SQLite is `rusqlite` with `bundled`: compiled in, no system library on any platform.
- Migrations are `MIGRATIONS` in `src/migrations.rs`, the schema version is SQLite's
  `user_version`. **Append only**: never edit or remove a merged migration. A new one adds an
  arm to the `seed` and `check_seed` of the migration test, so every version from the first
  keeps being migrated with data in it.
- All pending migrations run in one `IMMEDIATE` transaction: a file is at the latest version
  or as it was. A newer file is refused before anything in it changes, its journal mode
  included.
- Every write is an `IMMEDIATE` transaction, so the other process's write makes it wait
  (busy timeout, 10 s) instead of failing halfway. SQLite answers busy without waiting where
  waiting could deadlock, which two processes opening a new file together meet when both
  switch it to WAL: those steps are retried (`retry_while_busy`).
- Keys of connections are `ConnectionRef` (folder and id), the store's own copy of the
  configuration's `ConnectionKey`: the store depends on nothing of ours. A personal
  connection's folder is stored as `''`, because SQLite keeps NULLs apart in a primary key.

## Rules
- Typed functions only: no SQL leaves the crate.
- WAL mode. The app and `spelaionssh mcp` open it at the same time.
- Migrations are numbered and run at open. A file from a newer version is refused.
- Audit entries are appended, never changed, and deleted only by the person's clearing, which
  leaves its record (ADR-038). An agent's call is written before its result is
  returned, and a refused call is written too.
- Never a secret, and never a session's output.
- Losing the file loses history and layout, never a connection: connections are files.

## Tests
Two processes writing at once; every migration from the first version; a newer file refused.
- `tests/two_processes.rs` re-runs its own test executable twice (`writer_process`, ignored
  unless the parent sets its variable): two real OS processes create the same new file and
  write it together, and the test checks that their writes overlapped in time and none was
  lost.
- `src/migrations.rs` builds a file at every version from 0, with that version's data, and
  opens it; a migration that fails leaves the file at its old version.
