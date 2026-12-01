# ADR-002: Desktop shell: Tauri 2 + React

- **Status:** Accepted, conditional on phase 0 (experiments 1 and 3)
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01

## Context
The app must be light and fast on Windows, Linux and macOS, look like SpelaionDB, and be
written once. The options: Electron (heavy: it ships a browser), a native toolkit per system
(three code bases), a Rust GUI toolkit with a native terminal widget (light and fast, but no
shared look with SpelaionDB and far more to write), or Tauri with the system's webview, which
is what SpelaionDB uses.

## Decision
- Tauri 2 with React and strict TypeScript, built with Vite: SpelaionDB's stack, at the
  versions it uses.
- The interface follows SpelaionDB's `docs/ui-guidelines.md`: its tokens (surfaces, text,
  lines, one blue accent, status colors, the tone palette), its type scale and spacing, its
  component heights, its dark theme, its wording. SpelaionSSH's copy of the guidelines starts
  from that file and only adds what a terminal needs.
- The brand's lamp amber marks the terminal's cursor and nothing else.
- TypeScript types for commands and events are generated from Rust.
- Every text of the interface has a key, in English and Spanish, from the first screen, and
  the build fails when one is missing (decided by the owner on 2026-12-01).
- A Content Security Policy as strict as SpelaionDB's.

## Consequences
- The terminal draws inside a webview: its speed depends on each system's webview (ADR-005).
- Each window is a webview; its memory cost is what experiment 3 measures.
- Linux needs WebKitGTK 4.1, whose graphics path is the least proven of the three.

## Revisit if
Experiment 1 shows that a webview cannot meet PERF-5 and PERF-6 on one of the three systems.
The fallback keeps the shell and moves the terminal's state into Rust, drawing to a canvas.
