# ADR-038: The person may clear the agents' audit from the app, and a record of it stays

- **Status:** Accepted
- **Date:** 2026-12-22
- **Accepted by the owner:** 2026-12-22, in chat ("Accept all five", for ADR-038 to ADR-042: the
  four answers below, as recommended)
- **Amends:** ADR-013 ("audit entries are appended, never edited"), `docs/contracts.md`,
  `docs/mcp-security.md` and `docs/agent-map/store.md`. The exact texts are under "What changes
  in other documents"; all but ADR-013's line come with the implementation (SSH-317), as every
  claim of the threat model names a test.

## Context
Every call of an agent is recorded, and the MCP agents page shows the record under Activity. It
only grows. A person who wants to start afresh, or who does not want months of command lines,
paths and server names kept on their computer, has no way to do it from the app.

What the code does today:
- The store refuses to change or delete an entry: the triggers `audit_entry_never_changed` and
  `audit_entry_never_deleted` of `crates/spelaionssh-store/src/migrations.rs`, with the test
  `no_program_can_change_or_delete_an_entry` in `crates/spelaionssh-store/tests/audit.rs`.
- `docs/mcp-security.md` claims it: "No program can change or delete an entry, not even SQL
  from outside the app." That is true of a plain `DELETE`. It is not a wall: a program running
  as the person can drop the trigger, or delete the file.
- ADR-013 says that how long entries are kept is a setting. It is not built:
  `docs/agent-map/store.md` says it needs a migration that replaces the delete trigger with a
  rule of its own.
- Pages of the record are read by sequence number, and rely on a number never being given
  twice (`AuditQuery.older_than` in `crates/spelaionssh-store/src/audit.rs`). The table has no
  `AUTOINCREMENT`: were it left empty, SQLite would start again at 1.
- The app has no control that deletes anything there
  (`apps/desktop/src/components/McpActivity.tsx`).

**How SpelaionDB does it** (its ADR-033, point 16, and `clear_audit` in its store): "Clear
log…" opens one dialog, "Clear the MCP activity?", which says that every recorded call is
deleted from this computer and that a record of the clearing stays. One transaction counts the
entries, drops the delete trigger, deletes everything, creates the trigger again and writes a
record with the count. Earlier clearing records go too, counted in the new one. Single entries
cannot be removed.

What holds whatever is decided: an agent can never clear the audit, so there is no MCP tool and
no CLI command for it; and nothing is deleted without a record of it.

## The options
- **A. Never.** The record stays as strong as it is today. The person who wants it gone deletes
  `state.db`, which also loses their recent servers, their workspace and the agents' proposals,
  and leaves no trace that anything was deleted.
- **B. Clear everything at once, and keep a record of it.** What SpelaionDB does. Someone
  looking at the page sees that there was a clearing, when, and of how many calls; not what
  they were.
- **C. Delete the entries the person picks, or the ones a filter keeps.** It lets one
  inconvenient call vanish from the middle of a record that looks complete. A record of each
  deletion would fix that only by saying what was deleted.
- **D. Delete the old ones automatically** (ADR-013's setting). Useful, and another question:
  it deletes with nobody looking, so it needs its own notice and default.

## Recommendation: B
It is what the person asks for, close to SpelaionDB's page, and it stays honest: the record says
that it was cleared.

### What the person sees
- **"Clear log…"** in Activity. It clears the whole record, whatever filter is on.
- **One dialog, asked once,** with how many calls there are and from when to when: "Clear the
  agents' activity? 1,234 recorded calls, from 3 October to today, are deleted from this
  computer. A record that the log was cleared, when, and how many calls went stays in it." The
  buttons are Cancel, which has the focus, and "Clear the log". Nothing to type.
- **The record of the clearing** is a row like the others: when, by the person in SpelaionSSH,
  how many calls went and from when to when.

### How it works
- **One transaction** writes the clearing record and deletes the entries up to the last one the
  dialog counted. If either fails, neither happens. A call that arrives while the dialog is open
  is kept.
- **The trigger is replaced, not lifted.** A migration changes the rule: an entry can be
  deleted only when a clearing record with a later number exists, and a clearing record can
  never be deleted. So no program can delete an entry with a plain `DELETE` and leave no
  record. The rule was tried on a scratch SQLite file: a `DELETE` before the record was refused,
  the clearing went through, and deleting the record was refused.
- **Numbers are never given again,** because the clearing record takes the next one before
  anything goes.
- **What was deleted does not stay in the file.** By default SQLite leaves deleted text in the
  file's free pages. The clearing turns `secure_delete` on for its connection and truncates the
  write-ahead log after it. On the scratch file, with SQLite 3.50.4, both were needed: with
  either one alone the text was still found, and with both it was not. The implementation tests
  it with the SQLite the app ships. While another process is reading, the log is truncated
  later. Backups, and what a disk keeps by itself, are beyond the app.
- **Only the app calls it.** The core has two functions, one that counts and one that clears up
  to an entry. The MCP server and the CLI do not use them.

### What it does not touch
- **Calls waiting for approval**, and the approvals themselves.
- **Agents' proposals of connections** and their answers: they are kept in tables of their own
  (ADR-035), and the page lists the ones still waiting.
- **What clients keep.** An AI client has its own history of what it asked.

### Where it differs from SpelaionDB, and why
| | SpelaionDB | Here | Why |
|---|---|---|---|
| The dialog | says that every call goes | also says how many, and from when to when | the person knows what they delete |
| Calls recorded while the dialog is open | go too | stay | nobody was told about them |
| Earlier clearing records | go, counted in the new one | stay | the page shows every clearing there was |
| The delete trigger | dropped and created again | a rule that asks for the record | no program can delete with a plain `DELETE` and leave no record |

## What changes in other documents
With this acceptance: ADR-013 and its row in the index say that this ADR amends it.

With the implementation:
- **`docs/mcp-security.md`**: the claim becomes "No program can change an entry, nor delete one
  without leaving a record of the clearing, short of dropping the store's own rules. An agent
  has no way to clear it", with the tests that prove it.
- **`docs/contracts.md`** and **`docs/agent-map/store.md`**: the new rule, in place of "never
  deleted".
- **`docs/product-spec.md`**, MCP-5: "The person may clear it from the app; a record of the
  clearing stays."
- **The guide**: how to clear it and what stays.

## Alternatives considered
- **Typing a word to confirm.** Kept for what cannot be recovered and hurts someone. Here the
  person deletes their own record of what already happened.
- **Exporting before clearing.** Worth having, and it is SSH-301's. The dialog can offer it once
  it exists; this does not wait for it.
- **Moving the entries to an archive file** instead of deleting them. The person who wants them
  gone would still have them, in a second place.

## Consequences
- The audit stops being a record nobody can shorten. It becomes one that says when it was
  shortened. Someone with the person's computer in front of them can clear it, as they could
  already delete the file.
- An older SpelaionSSH refuses a store with the new migration, as with every migration.
- Automatic retention (D), if it is ever wanted, fits the same rule: it writes a record first.

## Revisit if
A team needs an audit that its members cannot clear, which a file on their own computer cannot
give; or the record grows enough to slow the app, which would bring D forward.

## What the owner decides
Decided on 2026-12-22: all four, as recommended.

1. May the person clear the agents' activity from the app? **Yes, leaving a record of when and
   how many calls went** (recommended) / no, it stays as it is.
2. All at once, or also single calls? **All at once only** (recommended) / also the ones picked.
3. How is it confirmed? **One dialog that says how many calls and from when to when**
   (recommended) / typing a word too.
4. Should old calls also be deleted automatically after some time? **Not now** (recommended) /
   yes, as another setting.

## Items that follow ("Needs: SSH-302")
- SSH-317, the implementation, as decided.
