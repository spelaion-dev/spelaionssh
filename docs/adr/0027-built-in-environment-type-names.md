# ADR-027: A built-in environment type's name is worded in the interface's language

- **Status:** Accepted
- **Date:** 2026-12-03
- **Accepted by the owner:** 2026-12-08, in chat
- **Amends:** ADR-017 ("Environment types": what SpelaionSSH shows of a type)
- **Builds on:** SpelaionDB's ADR-029 (connection types and `connection-types.toml`), ADR-002
  (both languages from the first screen)

## Context
A server's `env` names an environment type: the built-in `dev`, `test` and `prod`, or one of
the shared `connection-types.toml` (ADR-017). Its name shows on the tree's badge, in the tab
and above the terminal, always as text. The names come from SpelaionDB's `types.rs`:
"Development", "Test", "Production". In Spanish the badge still says "Production", against
PLAT-3, which says every text of the interface is in English and Spanish (SSH-153 found it).

How SpelaionDB has it today (read from its repository, which this ADR does not change):

- **The names are fixed English** in `BUILT_IN`. A layer's `name` replaces the built-in name,
  field by field: the personal file first, then the team's.
- **Only one place is translated.** The editor's toolbar shows Production as a translated
  "PRODUCTION" / "PRODUCCIÓN" badge (`TypeBadge.tsx`, its `editor` texts). Everywhere else,
  "Development" and "Test" are English in its Spanish interface as well.
- **Its settings page writes `name` only when the person gives one.** An empty name is
  removed, so a built-in type whose tone was changed for a person keeps no name of its own.

The file is shared and in SpelaionDB's format: AGENTS.md says never to add a field to it, and
SpelaionDB refuses a field it does not know. A name per language in the file is not ours to
add.

## Options
1. **Keep the names as written.** Nothing changes, and the Spanish interface keeps three
   English words on every badge.
2. **A key per built-in id, each product's own wording.** When no layer gives a built-in type
   a name, the core says so: "the built-in name of `prod`". Each interface words it from its
   own texts. A name a file writes is shown as written. The file does not change.
3. **A name per language in the file** (`name_es` or a table of names). A format change of
   SpelaionDB's: both products would have to ship it together, and an older SpelaionDB would
   refuse the file. Teams write their own types in their own language anyway.
4. **Translate whatever name equals an English built-in word.** A heuristic over free text: a
   team type named "Test" for something else would be renamed in Spanish.

## Decision
**Option 2**, with one narrow rule for names that repeat the built-in one.

- **The core gives a type's name as one of two things:**
  - **built-in**, with the type's id (`dev`, `test`, `prod`): no layer gives a name, or the name
    a layer gives is exactly the built-in English name ("Development", "Test", "Production",
    trimmed);
  - **written**, with the text: any other name a layer gives. It is shown as written in every
    language. It is the team's or the person's own word.

  The second case of "built-in" covers a file that repeats the name it inherited, for example
  because it only meant to change the tone. It applies only to the type's own id: a type
  `qa` named "Test" is written, not built-in.
- **The interface words a built-in name from its texts:** a key per id, in English and
  Spanish, like every other text:
  - English: Development, Test, Production;
  - Spanish: Desarrollo, Pruebas, Producción.

  The page only words what the core says. It never reads `env`, and never compares names
  itself.
- **A team's own types are shown as their file writes them,** in every language. A team that
  wants a name in each language picks the one its people read. That is a team's choice, not a
  format.
- **The file does not change.** Nothing is written by this rule. Where SpelaionSSH writes a
  type (it does not yet), it would write `name` only when the person gives one, as SpelaionDB
  does.
- **The CLI and the MCP server** show the English name (or the id), as their texts are English.
- **SpelaionDB is not changed by this ADR.** It is proposed to SpelaionDB's side as the same
  rule: a key per built-in id in its own texts, instead of its English constants. Until it
  adopts it, each product words its own interface. The shared file's meaning is the same in
  both, so nothing breaks while they differ.

## Consequences
- In Spanish the badges say Desarrollo, Pruebas, Producción. A team type keeps its own name.
- The listing carries the name as `built-in { id }` or `written { text }` instead of a string.
  The page has one more `switch`, which ends in a `never` check.
- A test of the core proves which name each case gives:
  - no layer;
  - a layer that repeats the English name;
  - a layer with its own name;
  - a team type named like a built-in one.
- Follow-up items:
  - the core and the page's change;
  - the texts in both languages;
  - one item for SpelaionDB's side, proposing the same rule (for the owner to file there, as
    its tracker is not this project's).

## Revisit if
- SpelaionDB and the owner want names per language in the shared file itself: that is a
  format change for both products, decided together.
- A third language is added: the built-in keys extend to it with no other change.
