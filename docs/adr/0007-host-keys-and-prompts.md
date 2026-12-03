# ADR-007: Host keys and prompts

- **Status:** Accepted
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01

## Context
A manager of hundreds of connections makes it easy to click through warnings. The one warning
that must never be clicked through is a host key that changed. The same core also runs with no
person in front of it, in the MCP server.

## Decision
- The user's `known_hosts` is read and never written. Keys accepted in the app go to the
  app's own file. Shared folders can pin host keys for their connections.
- A host seen for the first time: its key's fingerprint is shown and must be accepted.
- A host key that changed is a blocking error that names the file and line of the old key.
  There is no button that accepts it; the user removes the old key deliberately.
- Everything that needs a person (unknown host key, passphrase, password, one-time code) goes
  through one trait, `Interaction`. The desktop answers it with a dialog owned by the window
  that asked. The MCP server's implementation refuses every question.
- Every hop of a route is checked this way, not only the target.
- A prompt says which hop of which connection is asking.

## Consequences
- The MCP server only reaches hosts whose keys the user already accepted in the app.
- The rule is the same as SpelaionDB's (its `AGENTS.md`), and shares its code if ADR-003's
  proposal is accepted.

## Revisit if
Never for the changed key. The first-use confirmation could be relaxed for hosts whose key a
trusted shared folder pins.
