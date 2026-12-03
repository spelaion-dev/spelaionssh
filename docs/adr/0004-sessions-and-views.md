# ADR-004: Sessions live in the core; windows, tabs and panes are views

- **Status:** Accepted, conditional on phase 0 (experiment 3)
- **Date:** 2026-12-01
- **Accepted by the owner:** 2026-12-01
- **Phase 0 evidence:** recorded 2026-12-02 (experiment 3, SSH-3), and a macOS runner on
  2026-12-03; still conditional until a real Linux machine is measured (SSH-141). Owner
  approval: blanket approval given in chat to the coordinator on 2026-12-02.
- **Superseded in part by ADR-020** (2026-12-02): a view that attaches receives the buffered
  output, then the core's copy of the screen drawn on top, then the live stream; and of the
  views of a session, only one speaks to the program. The text below is as it was accepted.

## Context
The product needs several windows, split panes, and tabs that move between windows without
dropping their connection (WORK-2, WORK-3). If a session belonged to the page that opened it,
closing or reloading that page would end it, and moving it would mean reconnecting.

## Decision
- A session is an actor in the core, identified by an id, with one lifecycle enum. It knows
  nothing about windows.
- A view attaches to a session and detaches from it. A session can have no view for a moment
  (while it moves) and more than one (the same session in two windows).
- A view that attaches receives the session's buffered output first and then the live stream
  (ADR-005), so its screen is rebuilt.
- The layout of a window (its tabs, their panes, the session each pane shows) is the page's
  state, saved through the core so it can be restored (WORK-6).
- Closing the last view of a live session asks before ending it. The app exiting ends every
  session; there is no background process.
- Moving a tab between windows is a command (a menu, a shortcut, and dropping a tab outside
  its window), not something the page does by itself.

## Consequences
- The page holds no session state it cannot get again from the core.
- The buffer costs memory per session, bounded by a setting (PERF-4).

## Revisit if
Experiment 3 shows that a window costs too much memory to keep several open (PERF-3), or that
rebuilding a screen from the buffer is visibly wrong for full-screen programs.

## Phase 0 evidence
Experiment 3 (SSH-3), measured on 2026-12-02 with the throwaway app in `spikes/windows/`:
release builds, Tauri 2.13, xterm.js 6.0 with its WebGL renderer, the session an actor in
Rust holding one SSH connection (russh, a PTY at 120x40) to a container with OpenSSH, vim and
htop. Every window loads the same page, a view: it attaches, receives a rebuilt screen and
then the live stream as raw bytes, and detaches. Its README says how each figure is taken and
how to repeat it; `spikes/windows/results/` holds every run (`launch` ten times and `move`
three times per system).

**Where it ran**
- Windows 11, WebView2 158: measured. Ryzen 9 5900X, RTX 3080 Ti, 32 GB: faster than the
  laptop the budgets are meant for, so PERF-1 and PERF-3 here say "met on a fast desktop",
  not "met". The machine was not idle: Docker Desktop with about 37 containers of
  SpelaionDB's test environment (about 5 % of the CPU), a browser, an animated wallpaper and
  vendor tools (about 5 % together).
- Linux, WebKitGTK 2.52 (the 4.1 API): measured **only in WSL**, on the same machine, with
  WebGL drawn by Mesa's software rasterizer and the window shown through WSLg. Its memory
  figures may owe much to drawing in software.
- macOS 26.7 (Tahoe), WKWebView (WebKit 21624.5.1.11.3): measured on 2026-12-03 **only on
  a GitHub runner** (`macos-latest`: a virtual Apple M2 Pro with 5 threads and 14 GB; run
  47037777802 of `.github/workflows/spike-windows.yml`, `results/macos-runner.*`). The
  runner has no Docker, so the session ran against the runner's own OpenSSH server with
  macOS's vim and Homebrew's htop. The runner's load average was 3.8 in the median and up to
  23 during the runs.
- Linux on a real machine: **not measured** (SSH-141). The script and the steps for the
  owner's laptop are in the README.

A GitHub runner cannot show three things, so none of its figures says how a Mac performs:
there is no real GPU or display (a paravirtual GPU, a virtual display at a device pixel ratio
of 1), no person's keyboard (key presses are injected into a virtual machine), and no timing
one can trust (a few shared virtual cores, other jobs' load). Memory there is only the
resident memory of every process added up, which counts shared pages once per process: an
upper bound, not comparable with the private figures of the other systems.

**Figures.** Median, with the range over runs in brackets. Memory is the app plus every
process of the webview, read after the window settled for 3 s: the private working set (and
the commit charge) on Windows, the proportional set size (and the unique set size) on Linux,
and only the resident memory added up on the macOS runner (marked "resident").

| | Windows, WebView2 | Linux in WSL, WebKitGTK, software GL | macOS runner, WKWebView |
|---|---|---|---|
| TCP connections the app opened, over 19 attaches, 18 detaches and the first window closed | 1, in every run | 1, in every run | 1, in every run |
| Shell pid and connection as the server sees it (`$SSH_CONNECTION`), before and after | The same; the server has one SSH session of the user | The same; one session | The same (the script's count of the user's SSH sessions reads 0 on macOS) |
| vim's unsaved text after four moves | All there; text typed after the moves appears | All there | All there; text typed after the moves appears |
| Launch: process started to first window usable, no session | 767 ms (723 to 842) | 702 ms (679 to 1,679; the first run, cold) | 2,029 ms (523 to 3,926; the first run 3,926) |
| Extra window: asked to usable | 210 ms (182 to 323) | 497 ms (451 to 605) | 180 ms (132 to 307) |
| First window, no session | 85 MB (commit 193 MB; 7 processes) | 406 MB (USS 301 MB; 3 processes) | 234 MB resident (4 processes) |
| Each extra window adds | 27 MB (23 to 31; commit 55 MB): one renderer process | 165 MB (161 to 171; USS 158 MB): one `WebKitWebProcess` | 85 MB resident (42 to 92): one `com.apple.WebKit.WebContent` |
| Five windows | 194 MB | 1,068 MB | 580 MB resident |
| One window again, after closing four | 98 MB | 403 MB | 245 MB resident |
| A view attached and its rebuilt screen drawn | 13 to 52 ms | 100 to 230 ms | 17 to 56 ms |

How the moved view compared with a window that had watched the session from the start, at the
same offset of the stream (40 rows of text, a signature of each row's colors and attributes,
the cursor, the active screen). The same on all three systems, three runs each (on the macOS
runner 9 of 40 rows were wrong in the worst wrapped replay, instead of 10):

| Case | Replay of the last 1 MiB (what this ADR says) | Replay, then a PTY resize so the program redraws | The core's own copy of the screen (`vt100`) | Replay, then the core's copy on top |
|---|---|---|---|---|
| A shell with 300 lines of history | Identical, history too | Identical | Identical screen, no history | Identical, history too |
| vim with unsaved text | Identical | Identical | Identical, no history | Identical |
| htop just started | Identical | Identical | Identical, no history | Identical |
| htop after more than 1 MiB of its output | Normal screen instead of alternate; 10 of 40 rows wrong in the worst run | Rows right; normal screen instead of alternate | Identical, no history | Identical, history lost |
| ...and once htop quits | The shell's screen is not there (0 of 40 rows) | Not measured | Not measured | The shell's screen is not there |

**What the figures show**
1. *The session does not reconnect.* Views come and go, the window that opened the session
   closes, and the server sees the same connection and the same shell throughout. A view
   whose window has gone is dropped when sending to it fails.
2. *Replaying the buffer is enough until the buffer wraps under a full-screen program.* While
   the 1 MiB still holds the program's start, the replayed screen is exact. After htop had
   run for about two and a half minutes at ten redraws a second (half an hour at its default
   rate), the view came back on the wrong screen, partly wrong until htop redrew it, and with
   nothing behind it when htop quit. Making the program redraw fixes the rows, not the mode.
   A copy of the screen kept in the core rebuilt every case exactly in 2.5 to 4.7 KB, faster
   than the replay; it carries no history and, as built, only the active screen. This is
   one of this ADR's "Revisit if" conditions, met in that case only, and the remedy
   contradicts ADR-005 ("the core never parses escape sequences in the first releases"): the
   decision is SSH-142, not taken here.
3. *Not everything a view sends was typed.* xterm.js answers a program's queries (the cursor
   position reports BusyBox's shell asks for at every prompt, device attributes, OSC 10 and
   11 colors, DECRQM) and reports focus, through the same input as keys. Every attached view
   answers, and a view rebuilt from a replay answers every replayed query again: 98 such
   inputs per run with nobody typing, 75 of them while a rebuilt screen was drawn and 11 from
   a view that was not the one in use. When all of them reached the program, vim read the
   extra answers as keys and the five lines typed into it were lost
   (`results/windows-naive-answers.md`). When only the view attached last was heard, and
   nothing a view sent while drawing its rebuilt screen, 12 or 13 reached the program and
   vim kept every line. On the macOS runner, with that rule: 56 inputs per run, 42 of them
   while a rebuilt screen was drawn, 7 reached the program, and vim kept every line. The rule and where it lives are part of SSH-142; the core can know
   when a rebuild is drawn from ADR-005's acknowledgements.
4. *A window costs a renderer process.* On Windows 27 MB each, and PERF-3 (one window under
   150 MB) holds at 85 MB. In WSL a window costs 165 MB and the first 406 MB, far over
   PERF-3; drawing in software is the likely cause, but this run cannot show it, and SSH-113
   found an empty window at about 305 MB on a real Linux laptop. Whether several windows are
   affordable on Linux is the open question of SSH-141 and this ADR's other "Revisit if"
   condition. On the macOS runner a window added 85 MB of resident memory, one WebKit
   content process each; resident memory is an upper bound, so it says a window is
   affordable there but not whether PERF-3 is met (234 MB resident for the first).
5. *Launch, PERF-1 (1.5 s):* 0.7 to 0.8 s to a usable window on both, 1.7 s for the first,
   cold run in WSL; on a fast desktop. The macOS runner took 2.0 s in the median, from 0.5 s
   to 3.9 s, on a loaded virtual machine whose timing cannot be trusted: it neither meets nor
   misses PERF-1.

**Not measured:** a real Linux machine; a Mac (only a runner, see above); a move to a window of another size (the
terminals had a fixed size, so no resize); a tab dragged between windows by hand (the move was
a command, as this ADR decides); displays with a device pixel ratio above 1; a session
flooding while it moves; several tabs per window; Telnet.

**Status.** Stays "conditional on phase 0" until SSH-141 brings the real Linux figures
(macOS has a runner's figures, the most there will be without a Mac). The decision itself stands on this evidence (sessions in the core, views that attach
and detach, no reconnect); how a screen is rebuilt and whose input reaches the program are
left to SSH-142.
