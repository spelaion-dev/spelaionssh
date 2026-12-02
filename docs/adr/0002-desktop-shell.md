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

## Phase 0 evidence
Experiment 1 (SSH-1), measured on 2026-12-02; the figures, how they were taken and what was
left unmeasured are in ADR-005. Experiment 3 has not run. What experiment 1 says about the
shell:

- **WebView2 (Windows 11): measured.** Tauri 2.13 with a Content Security Policy that only
  adds Tauri's IPC origin and inline styles for xterm.js. Raw bytes cross in both
  directions, 100 MB are shown in 3.6 s with the window answering throughout, and a key
  reaches Rust in 3.2 ms (median) when nothing else runs.
- **WebKitGTK 4.1 (Linux): measured only in WSL**, where it draws in software. It works:
  WebGL 2 starts, output is complete, typing is fast. It also shows the weak point this ADR
  expected: with software rendering, colored output through WebGL stalls the page for up to
  0.45 s, and the DOM renderer is the faster one. A real Linux machine has **not** been
  measured.
- **WKWebView (macOS): not measured.** The workflow that runs the measurements on a GitHub
  runner is ready and has not been run.
- **One window, one transport.** Every session of a window shares the page's thread and
  Tauri's IPC. While one session floods, a key typed into another takes 11 to 14 ms at p95
  instead of under 5 ms, on both webviews measured, and the delay comes from the IPC, not
  from the terminal. This follows from drawing terminals inside a webview and is not solved.
- **A webview with no terminal** took 73 MB on Windows (private working set; 342 MB adding
  up the resident memory of the app's seven processes) and 368 MB in WSL (proportional set size,
  with software rendering). PERF-3 belongs to experiment 3; these are the first figures
  for it, not its result.
- **16 WebGL contexts per webview**, on both: terminals that are not on screen cannot keep
  one.
