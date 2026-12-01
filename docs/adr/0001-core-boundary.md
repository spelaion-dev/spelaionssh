# ADR-001: Core in Rust, independent of the shell

- **Status:** Accepted
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01

## Context
The same behavior is reached from three places: the desktop app, the MCP server and, later, a
CLI. All the code is written by agents and reviewed by the compiler, the tests and CI, so the
rules that matter must sit where they can be tested without a window. SpelaionDB made the same
decision (its ADR-001 and ADR-002) and it held.

## Decision
- The product's behavior is a Rust library, `spelaionssh-core`, with `spelaionssh-config`,
  the SSH transport and `spelaionssh-store` under it. None of them depends on Tauri.
- The desktop app, the MCP server and the CLI are thin adapters: they translate calls and
  events, and decide nothing.
- All security lives in the core: host keys, secrets and their redaction, agent access and
  the audit. Never in React or in a Tauri command.
- Concurrency with actors: tokio tasks that own their data and communicate through channels.
  No `Mutex` guard held across an `.await`.
- A lifecycle is one enum owned by the core, with its transitions in one place. No flags that
  together mean a state.
- Public APIs take and return owned types. `unsafe` is forbidden in the workspace.

## Consequences
- Every rule is testable with `cargo test`, against real servers in containers.
- Types that cross to TypeScript are generated from the Rust ones.

## Revisit if
An adapter needs a rule the core cannot express without knowing about the shell.
