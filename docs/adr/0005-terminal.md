# ADR-005: Terminal: xterm.js fed raw bytes with backpressure

- **Status:** Accepted, conditional on phase 0 (experiment 1)
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01

## Context
The terminal is where people spend their time and where "fast" is judged. Inside a webview the
proven emulator is xterm.js, with a WebGL renderer. The risks are the path between Rust and
the page (JSON and base64 would dominate the cost of a flood of output) and each system's
webview, WebKitGTK above all.

## Decision
- xterm.js with its WebGL renderer, falling back to its DOM renderer when the graphics context
  is lost or missing.
- Output crosses from Rust as raw bytes over a Tauri channel, in batches of at most one per
  frame. Never as JSON text or base64.
- Backpressure from end to end: the view reports what it has drawn; past a high-water mark the
  session's actor stops reading from the network until the view catches up. A flood slows the
  server, it does not grow the app or starve other sessions (PERF-6).
- Input goes to the core as bytes. The page does not interpret what is typed.
- The core keeps a bounded buffer of each session's recent output, in bytes, to rebuild a
  screen when a view attaches (ADR-004). The scrollback the user reads is xterm.js's.
- Hidden terminals stop drawing but keep receiving, so a tab shows its latest screen at once.
- Writing to the clipboard from the server (OSC 52) is off by default.

## Consequences
- Screen state lives in the page; the core never parses escape sequences in the first
  releases. An agent reading an interactive screen would need a parser in the core: out of
  scope until decided (ADR-011).

## Revisit if
Experiment 1 misses PERF-5 or PERF-6 on a system. The fallback is the terminal's state in
Rust (a headless emulator) with the page only painting cells.
