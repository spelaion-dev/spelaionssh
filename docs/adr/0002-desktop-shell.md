# ADR-002: Desktop shell: Tauri 2 + React

- **Status:** Accepted, conditional on phase 0 (experiment 3)
- **Phase 0 evidence:** experiment 1 met its condition (ADR-005, confirmed on 2026-12-03,
  SSH-8): a webview meets PERF-5 and PERF-6 on Windows and on a real Linux laptop.
  Experiment 3's windows wait for a real Linux machine (SSH-141, as ADR-004), and with it
  PERF-3 on Linux, which an empty window missed there (about 305 MB against 150 MB, SSH-113).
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
left unmeasured are in ADR-005. Experiment 3 (SSH-3) is recorded in ADR-004. What
experiment 1 says about the shell:

- **WebView2 (Windows 11): measured.** Tauri 2.13 with a Content Security Policy that only
  adds Tauri's IPC origin and inline styles for xterm.js. Raw bytes cross in both
  directions, 100 MB are shown in 3.6 s with the window answering throughout, and a key
  reaches Rust in 3.2 ms (median) when nothing else runs.
- **WebKitGTK 4.1 (Linux): measured in WSL and on a real laptop.** In WSL, where it draws
  in software, it works but shows the weak point this ADR expected: colored output through
  WebGL stalls the page for up to 0.45 s, and the DOM renderer is the faster one. On a
  mid-range laptop (Ryzen 7 4800H, integrated GPU, Wayland, WebKitGTK 2.54; SSH-113) that
  weak point is not there: 100 MB are shown in 4.8 s, the page never went 100 ms without
  drawing, WebGL is the faster renderer, and a real key press reaches Rust in 1.5 ms
  (median; 1.9 ms at p95) when nothing else runs, 5.9 ms at p95 while another session
  floods. Not measured: an NVIDIA card, an X11 session, native Wayland key presses.
- **WKWebView (macOS): measured only on a GitHub runner** (2026-12-03, a virtual Apple M1
  with 3 threads, macOS 26.7). It works: WebGL 2 is there, raw bytes cross in both
  directions, every flood arrived complete and in order with no more than 1.25 MiB sent and
  not drawn, and injected key presses reached Rust. 100 MB took 4.9 s with WebGL. The runner
  has no real GPU or display, no person's keyboard and no timing one can trust, so this says
  that WKWebView works, not how fast a Mac is.
- **One window, one transport.** Every session of a window shares the page's thread and
  Tauri's IPC. While one session floods, a key typed into another takes 6 to 14 ms at p95
  instead of under 5 ms, on every webview measured, and the delay comes from the IPC, not
  from the terminal. This follows from drawing terminals inside a webview and is not solved.
- **A webview with no terminal** took 73 MB on Windows (private working set; 342 MB adding
  up the resident memory of the app's seven processes), 368 MB in WSL (proportional set size,
  with software rendering) and about 305 MB on the Linux laptop with its GPU (proportional
  set size; 638 MB adding up resident memory). PERF-3 (under 150 MB) belongs to experiment
  3; these are the first figures for it, not its result, but on Linux they are twice the
  budget.
- **16 WebGL contexts per webview**, on every one measured: terminals that are not on screen cannot keep
  one.
