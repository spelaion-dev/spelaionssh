# ADR-005: Terminal: xterm.js fed raw bytes with backpressure

- **Status:** Accepted (phase 0's experiment 1 met its condition: see "Phase 0 evidence")
- **Confirmed:** 2026-12-03 (SSH-8). PERF-5 and PERF-6 were met on Windows and on a real
  Linux laptop (SSH-113); macOS ran only on a GitHub runner, the most there will be without a
  Mac (PLAT-4), and its figures neither confirm nor correct the budgets. Owner approval: blanket approval given in chat to the coordinator on 2026-12-02.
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
- Linux on a real machine, WebKitGTK 2.54 (the 4.1 API): measured on 2026-12-02 by the
  owner (SSH-113). A mid-range laptop: Ryzen 7 4800H with its integrated Radeon (Vega)
  GPU, 15 GB, Arch Linux, Hyprland on Wayland, a 2160x1440 display at 60 Hz and a scale of
  1. Floods and memory ran on Wayland; the key presses through XWayland
  (`GDK_BACKEND=x11`), the only way the script can inject them. Results in
  `results/linux.*` (every scenario) and `results/linux-keys.*` (the typing scenarios
  again, with real key presses).
- macOS 26.7 (Tahoe), WKWebView (WebKit 21624.5.1.11.3): measured on 2026-12-03 **only on
  a GitHub runner** (`macos-latest`: a virtual Apple M1 with 3 threads and 7 GB; run
  47037773665 of `.github/workflows/spike-terminal.yml`, `results/macos-runner.*`). No SSH
  shell there.

A GitHub runner cannot show three things, so none of its figures says how a Mac performs:
there is no real GPU or display (a paravirtual GPU, a virtual display at a device pixel ratio
of 1), no person's keyboard (key presses are injected into a virtual machine), and no timing
one can trust (a few shared virtual cores, other jobs' load). Memory there is only the
resident memory of every process added up, which counts shared pages once per process: an
upper bound, not comparable with the private figures of the other systems. The README expected injected key presses not to reach the app on a runner;
on this one they did, so the row has figures, with the same caveat as every other timing
there.

**Figures.** A flood is 100 MB of generated log lines shown in a 1200x800 window (169x52
cells) while a second session of the same window is typed into; three runs, median, with the
range in brackets. Memory is the app plus every process of the webview: the private working
set on Windows, the proportional set size on Linux. Latencies are p50 / p95 / p99 of 200
key presses, one run per row.

| | Windows, WebView2 | Linux in WSL, WebKitGTK, software GL | Linux laptop, WebKitGTK, integrated GPU | macOS runner, WKWebView (see above) |
|---|---|---|---|---|
| WebGL 2 | Available, on the GPU | Available, drawn in software; the webview does not say which | Available; the webview names the renderer "Apple GPU", whatever it is | Available, named "Apple GPU": a virtual machine's paravirtual GPU |
| 100 MB shown, WebGL, plain lines | 3.6 s (3.0 to 4.7) | 4.8 s (4.4 to 4.8) | 4.8 s (4.5 to 4.9) | 4.9 s (4.9 to 5.4) |
| Same, lines with colors and text outside ASCII | 5.0 s (4.5 to 5.7) | 16.2 s (15.9 to 16.7) | 6.7 s (6.5 to 6.8) | 8.8 s (8.3 to 11.4) |
| Same, DOM renderer: plain / colors | 4.3 s / 7.2 s | 7.4 s / 5.0 s | 9.6 s / 17.1 s | 16.9 s / 13.3 s |
| Same bytes over the channel, no terminal | 1.6 s | 1.1 s | 0.7 s | 0.5 s |
| `cat` of 100 MB in a real SSH shell (russh, a PTY) | 3.5 s | Not measured | 4.7 s (4.6 to 4.9) | Not measured |
| Output complete, in order | Every run | Every run | Every run | Every run |
| Sent and not yet drawn, at most | 1.25 MiB | 1.25 MiB | 1.25 MiB | 1.25 MiB |
| Memory, idle to peak during a flood, WebGL | 96 to 193 MB | 433 to 492 MB | 344 to 403 MB | 244 to 335 MB resident (an upper bound) |
| Gap between frames, WebGL: median / longest | 6 ms / 12 ms (79 ms with colors) | 17 ms / 48 ms (452 ms with colors, 10 to 12 gaps over 100 ms per run) | 17 ms / 27 ms (82 ms with colors; no gap over 100 ms in any run) | 17 ms / 87 ms (264 ms with colors, one gap over 100 ms in three runs) |
| Native event loop, slowest answer during a flood | 10 ms | 12 ms | 3 ms | 9 ms (20 ms with colors) |
| Key press to its byte in Rust, nothing else running | 3.2 / 4.7 / 14.8 ms | 1.3 / 1.5 / 1.7 ms | 1.5 / 1.9 / 3.1 ms | 4.1 / 17.5 / 28.7 ms, injected into a virtual machine |
| Same, another session of the window flooding | 3.5 / 10.8 / 13.2 ms | 6.9 / 13.6 / 19.7 ms | 1.4 / 5.9 / 9.9 ms | 11.9 / 20.9 / 23.9 ms, same |
| Same, the flood crossing the channel with no terminal | 5.3 / 12.7 / 16.8 ms | 4.4 / 9.4 / 13.3 ms | 1.1 / 4.7 / 7.7 ms | 3.8 / 11.0 / 17.4 ms, same |
| Memory per extra session, 120x40, full scrollback of 1,000 / 2,000 / 5,000 / 10,000 lines | 5.3 / not run / 18.7 / 31.1 MB | 2.5 / not run / 10.4 / 20.5 MB | 3.1 / 4.1 / 10.2 / 21.5 MB | 5.3 / 6.8 / 12.1 / 28.1 MB resident |
| Terminals that keep WebGL when 20 draw at once | 16 | 16 | 16 | 16 |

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
3. *PERF-6, "the window keeps answering":* met on Windows and on the Linux laptop in
   every run (the longest gap there, 82 ms, with WebGL and colors). In WSL it is met with
   plain output and with the DOM renderer; with WebGL in software and colored output the
   page stalled for up to 0.45 s.
4. *PERF-5:* on Windows the median is 3.2 ms and the 95th percentile 4.7 ms, the 99th
   14.8 ms: met as the owner set it (99th under 20 ms). In WSL and on the Linux laptop it is
   met with room (1.5 / 1.9 / 3.1 ms on the laptop). On Linux the key travels through
   XWayland; a key press on native Wayland was not measured.
5. *PERF-6, "other sessions keep their latency":* met as the owner set it (95th under
   20 ms), but not at the idle figure. A key typed into another session of the window that
   floods takes 11 ms (Windows), 14 ms (WSL) or 5.9 ms (the Linux laptop) at p95. Handing
   xterm.js its input in 32 KiB slices, one per task, helps (whole batches: 5.1 / 13.2 /
   18.4 ms on Windows, 11.2 / 21.1 / 26.4 ms in WSL, 6.2 / 14.9 / 18.1 ms on the Linux
   laptop) but does not bring it back to the idle figure: the delay is about the same when
   the flood crosses the channel and no terminal parses it. It comes from the transport that every session of a window shares, not from
   the emulator, so the fallback of this ADR would only help by sending less across.
   Nothing that removes it was tried.
6. *"At most one batch per frame" is not what was measured above.* The spike sends a batch
   when it is full (256 KiB) or when the frame ends, whichever comes first. The wording
   taken literally, with 1 MiB batches, took 4.2 s on Windows, 4.4 s in WSL and 4.8 s on
   the Linux laptop in one run each: inside the range of the other runs, neither better nor clearly worse.
7. *A webview keeps 16 WebGL contexts.* The seventeenth terminal takes the oldest one's,
   on both webviews. Only terminals on screen can hold one; the fallback to the DOM renderer
   worked each time.
8. *WebGL being available does not mean it is fast.* In WSL colored output took three times
   longer with WebGL than with the DOM renderer, and WebKitGTK hides the graphics driver
   from the page (it names every renderer "Apple GPU"), so the app cannot tell by asking.
   On a Linux machine with a real GPU it is the other way round: WebGL was twice as fast
   with plain lines and two and a half times with colors, so WebGL stays the default and
   the DOM renderer the fallback.
9. *PERF-4 depends on a default the specification does not give.* xterm.js keeps every row
   of the scrollback at full width, so memory per session grows with lines times columns.
   At 120 columns the 15 MB budget is met at 1,000 lines on both webviews, missed on Windows
   at 5,000 and missed on both at 10,000. At the default the owner set since (2,000 lines),
   the Linux laptop took 4.1 MB per extra session; Windows did not run it. The core's replay
   buffer (1 MiB) is not in these figures: the spike keeps none.

**Not measured, so not proven**
- Linux beyond one laptop: an NVIDIA card and its driver, an X11 session (only XWayland
  was used, for the key presses), WebKitGTK without its DMA-BUF renderer, fractional
  scaling, another compositor, another distribution's WebKitGTK. A key press on native
  Wayland. WebKitGTK's page clock counts whole milliseconds, so its page-side latencies are
  rounded, and its key events are not stamped on that clock.
- A Mac: only a GitHub runner ran it (see "Where it ran"). Its figures say WKWebView works
  as decided (raw bytes, backpressure, 16 WebGL contexts, complete output); they do not say
  whether PERF-4, PERF-5 or PERF-6 are met on a Mac, and they are not used for that.
- What follows the Rust command on the way to the network (the session's actor, encryption,
  the socket). Through SSH only the echo of a key was timed, on Windows, against a container
  on the same machine: 2.8 / 3.4 / 3.8 ms from the page to the echo drawn.
- A display with a device pixel ratio above 1, resizing or scrolling back during a flood,
  several sessions flooding at once, more than one window (experiment 3), an input method,
  hours of use, a Windows machine without a GPU, and recovery from a lost graphics context
  other than by reaching the 16-context limit.

**In the app (SSH-152, 2026-12-03)**, on the same Windows machine, the release build with
`--features measure` (`apps/desktop/scripts/measure.mjs`, figures in
`apps/desktop/measurements/windows.md`), against testing/docker's target over SSH: PERF-5
met (3.01 / 4.45 / 17.72 ms from a real key press to its bytes in the command); a key typed
while another session of the window floods, 10.38 ms at the 95th percentile (PERF-6 met);
with 100 MB on screen the longest frame gaps were 67.0, 103.6 and 97.5 ms in three runs, so
PERF-6's 100 ms was missed once, by 3.6 ms. The flood went at 3.6–3.8 MB/s against the
spike's ~29 MB/s, a regression not explained yet (SSH-161), and the frame gaps were measured
at that low rate. SSH-161 found it: the session sent one batch per SSH packet (about 2.2 KB);
gathering what the server has already sent, up to a batch, took 100 MB to 23.3–24.6 MB/s,
with the longest frame gaps 12.3 / 18.2 / 6.5 ms (PERF-6 met) and a key during a flood at
8.54 ms at the 95th percentile (`apps/desktop/measurements/windows-batched.md`).

**A key typed during another session's flood (SSH-112, 2026-12-03).** Measured with the spike
(new scenarios `latency-during-flood-typing-ceiling` and
`latency-during-channel-only-flood-typing-ceiling`, `spikes/terminal/results/*typing-ceiling*`):
for 250 ms after each key typed into another session, the flooding session sends at most one
batch per frame, of at most 128 KiB. The 95th percentile of the key, against the same scenario
without the ceiling:

| | Windows, WebView2, from the page | Linux runner 1, real keys | Linux runner 2, real keys |
|---|---|---|---|
| Nothing else running | 4.6 ms | 1.3 ms | 1.5 ms |
| Another session flooding, drawn | 13.1 → 5.6 ms | 15.2 → 14.1 ms | 10.0 → 8.9 ms |
| Another session flooding, over the channel only | 13.0 → 4.4 ms | 12.0 → 1.9 ms | 3.8 → 1.7 ms |
| The flood while a key is typed every 40 ms | 27 → 4.5 MB/s | 11.5 → 7.3 MB/s | 18.7 → 7.4 MB/s |

On Windows the four previous runs agree (13.3 to 16.0 ms without the ceiling, 5.3 to 7.7 ms
with it). One message per frame is what matters: 16, 64 and 128 KiB per frame gave the same
latency on Windows, and 256 KiB per frame (pacing alone) 5.5 to 7.1 ms. The Linux runners have
no GPU: there a drawn flood costs the page's thread its drawing in software, which no ceiling
changes (32 and 64 KiB: 9.8 and 10.9 ms), while the flood over the channel alone, the shared
way this ceiling relieves, drops to the idle figure. Windows was measured from the page
(`--no-os-keys`): the machine was in use, and injected keys go to whatever window is in front.

The app does this since SSH-112 (`spelaionssh-core`'s `pacing`): it is ADR-005's "at most one
batch per frame", applied while it matters, where before the app sent a batch as soon as
backpressure allowed. The cost is the flooding session's speed while the person types
elsewhere; it reads less from the network meanwhile, so nothing is lost. Not measured: the app
itself with real keys (`apps/desktop/scripts/measure.mjs`), and a real Linux machine with a
GPU, which is where the drawn case would show whether the ceiling helps there. PERF-6 stays as
it is until that run.
