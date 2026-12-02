# ADR-005: Terminal: xterm.js fed raw bytes with backpressure

- **Status:** Accepted, conditional on phase 0 (experiment 1)
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01
- **Superseded in part by ADR-020** (2026-12-02): the core keeps a copy of each session's
  screen with a terminal parser and rebuilds a view from it, so "the core never parses
  escape sequences" no longer holds; the buffer of recent output stays, for a view's history
  and for a session with no view, but no longer rebuilds a screen by itself. The text below
  is as it was accepted.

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

## Phase 0 evidence
Experiment 1 (SSH-1), measured on 2026-12-02 with the throwaway app in `spikes/terminal/`:
release builds, Tauri 2.13, xterm.js 6.0 with its WebGL renderer, raw bytes over a Tauri
channel, acknowledgements and backpressure as decided above. Its README says how each figure
is taken and how to repeat it; `spikes/terminal/results/` holds every run.

**Where it ran**
- Windows 11, WebView2 158: measured. Ryzen 9 5900X, RTX 3080 Ti, a 165 Hz display.
- Linux, WebKitGTK 2.52 (the 4.1 API): measured **only in WSL**, on the same machine. There
  WebGL starts but is drawn by Mesa's software rasterizer, and the window is shown through
  WSLg's remote display. It says whether WebKitGTK works at all, not how a Linux desktop
  performs.
- Linux on a real machine: **not measured**. The script and its instructions are ready for
  the owner.
- macOS, WKWebView: **not measured**. A manually started workflow runs the script on a
  GitHub runner; it has not been run, and the README lists what a runner cannot show.

**Figures.** A flood is 100 MB of generated log lines shown in a 1200x800 window (169x52
cells) while a second session of the same window is typed into; three runs, median, with the
range in brackets. Memory is the app plus every process of the webview: the private working
set on Windows, the proportional set size on Linux. Latencies are p50 / p95 / p99 of 200
key presses, one run per row.

| | Windows, WebView2 | Linux in WSL, WebKitGTK, software GL |
|---|---|---|
| WebGL 2 | Available, on the GPU | Available, drawn in software; the webview does not say which |
| 100 MB shown, WebGL, plain lines | 3.6 s (3.0 to 4.7) | 4.8 s (4.4 to 4.8) |
| Same, lines with colors and text outside ASCII | 5.0 s (4.5 to 5.7) | 16.2 s (15.9 to 16.7) |
| Same, DOM renderer: plain / colors | 4.3 s / 7.2 s | 7.4 s / 5.0 s |
| Same bytes over the channel, no terminal | 1.6 s | 1.1 s |
| `cat` of 100 MB in a real SSH shell (russh, a PTY) | 3.5 s | Not measured |
| Output complete, in order | Every run | Every run |
| Sent and not yet drawn, at most | 1.25 MiB | 1.25 MiB |
| Memory, idle to peak during a flood, WebGL | 96 to 193 MB | 433 to 492 MB |
| Gap between frames, WebGL: median / longest | 6 ms / 12 ms (79 ms with colors) | 17 ms / 48 ms (452 ms with colors, 10 to 12 gaps over 100 ms per run) |
| Native event loop, slowest answer during a flood | 10 ms | 12 ms |
| Key press to its byte in Rust, nothing else running | 3.2 / 4.7 / 14.8 ms | 1.3 / 1.5 / 1.7 ms |
| Same, another session of the window flooding | 3.5 / 10.8 / 13.2 ms | 6.9 / 13.6 / 19.7 ms |
| Same, the flood crossing the channel with no terminal | 5.3 / 12.7 / 16.8 ms | 4.4 / 9.4 / 13.3 ms |
| Memory per extra session, 120x40, full scrollback of 1,000 / 5,000 / 10,000 lines | 5.3 / 18.7 / 31.1 MB | 2.5 / 10.4 / 20.5 MB |
| Terminals that keep WebGL when 20 draw at once | 16 | 16 |

The key press is a real one, injected into the system's input queue and timed in Rust up to
the command that would hand the byte to the session: it includes the system and the webview
delivering the key, and it stops before encryption and the socket.

**What the figures show**
1. *The path between Rust and the page is not the limit; xterm.js is.* The channel alone
   carries 60 to 100 MB/s, every batch arrived as an `ArrayBuffer` and every typed byte as a
   raw body. Tauri sends channel messages under 1,024 bytes as a JavaScript array literal
   instead: a keystroke's echo is not JSON or base64, but it is not a raw buffer either.
2. *Backpressure holds as decided.* With a 1 MiB high-water mark and 256 KiB batches, never
   more than 1.25 MiB was sent and not drawn, and a flood added at most about 100 MB to the
   app at its peak. From SSH, the pump spent about 3.0 of the 3.5 s waiting for acknowledgements:
   the server was slowed, the app did not grow.
3. *PERF-6, "the window keeps answering":* met on Windows in every run. In WSL it is met
   with plain output and with the DOM renderer; with WebGL in software and colored output
   the page stalled for up to 0.45 s.
4. *PERF-5:* on Windows the median is 3.2 ms and 95 % of keys are under 5 ms, but one in a
   hundred takes 15 ms; the budget does not say which of these it means. In WSL it is met
   with room.
5. *PERF-6, "other sessions keep their latency":* **not met inside one window.** A key
   typed into another session of the window that floods takes 11 ms (Windows) or 14 ms (WSL)
   at p95. Handing xterm.js its input in 32 KiB slices, one per task, helps (whole
   batches: 5.1 / 13.2 / 18.4 ms on Windows, 11.2 / 21.1 / 26.4 ms in WSL) but is not
   enough: the delay is the same when the flood crosses the channel and no terminal
   parses it. It comes from the transport that every session of a window shares, not from
   the emulator, so the fallback of this ADR would only help by sending less across.
   Nothing that removes it was tried.
6. *"At most one batch per frame" is not what was measured above.* The spike sends a batch
   when it is full (256 KiB) or when the frame ends, whichever comes first. The wording
   taken literally, with 1 MiB batches, took 4.2 s on Windows and 4.4 s in WSL in one run
   each: inside the range of the other runs, neither better nor clearly worse.
7. *A webview keeps 16 WebGL contexts.* The seventeenth terminal takes the oldest one's,
   on both webviews. Only terminals on screen can hold one; the fallback to the DOM renderer
   worked each time.
8. *WebGL being available does not mean it is fast.* In WSL colored output took three times
   longer with WebGL than with the DOM renderer, and WebKitGTK hides the graphics driver
   from the page, so the app cannot tell by asking.
9. *PERF-4 depends on a default the specification does not give.* xterm.js keeps every row
   of the scrollback at full width, so memory per session grows with lines times columns.
   At 120 columns the 15 MB budget is met at 1,000 lines on both webviews, missed on Windows
   at 5,000 and missed on both at 10,000. The core's replay buffer is not in these figures:
   the spike keeps none.

**Not measured, so not proven**
- Linux on a real machine: a GPU driver, a compositor, Wayland against X11, WebKitGTK's
  DMA-BUF renderer. The WSL figures for memory and for WebGL are those of software
  rendering.
- macOS, in full.
- What follows the Rust command on the way to the network (the session's actor, encryption,
  the socket). Through SSH only the echo of a key was timed, on Windows, against a container
  on the same machine: 2.8 / 3.4 / 3.8 ms from the page to the echo drawn.
- A display with a device pixel ratio above 1, resizing or scrolling back during a flood,
  several sessions flooding at once, more than one window (experiment 3), an input method,
  hours of use, a Windows machine without a GPU, and recovery from a lost graphics context
  other than by reaching the 16-context limit.
