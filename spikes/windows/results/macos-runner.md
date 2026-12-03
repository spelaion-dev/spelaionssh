# Windows spike results: ci-macos-latest

- Date: 2026-12-03T05:02:43.255Z
- System: macOS 26.7.2 Tahoe (macos/aarch64), kernel 25.6.0
- CPU: Apple M2 Pro (Virtual), 5 threads; RAM 14 GB
- Webview: 21624.5.1.11.3; Tauri 2.13.0; release build: true; terminal renderer: webgl
- Display: device pixel ratio 1; session n/a; GDK_BACKEND unset; WSL no; CI true
- Machine meanwhile: 1.4 (0.8 to 3.1, n=13) GB free; n/a Docker containers running; load average 3.81 (1.51 to 23.27, n=13)
- Note: GitHub runner macos-latest; nothing else runs on it

Memory: `rss` adds up the resident memory of the app and every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows (Task Manager) and the proportional set size (PSS) on Linux. `exclusive` is the commit charge (private bytes) on Windows and the unique set size (USS) on Linux. Each figure is the median of five readings taken after the window settled for 3 s (2 s in `move`). Spreads are "median (min to max, n)" over runs.

## Launch to a usable window

Usable: the page has an xterm.js terminal open and has drawn two frames. No session yet (PERF-1, PERF-3).

| Measure | Median (min to max, n) |
|---|---|
| Process spawned -> first window usable (ms) | 2028.5 (522.9 to 3926.0, n=10) |
| `main` -> first window usable (ms) | 2015.0 (507.1 to 3915.3, n=10) |
| First run only, spawned -> usable (ms) | 3926.0 |
| Extra window: asked -> usable (ms) | 180.1 (132.0 to 306.5, n=40) |

## Memory per window, no session

| Windows open | rss MB | private MB | exclusive MB | Processes |
|---|---|---|---|---|
| 1 | 234 (233 to 361, n=10) | 0 (0 to 0, n=10) | 0 (0 to 0, n=10) | 4 (4 to 8, n=10) |
| 2 | 323 (321 to 453, n=10) | 0 (0 to 0, n=10) | 0 (0 to 0, n=10) | 5 (5 to 9, n=10) |
| 3 | 408 (406 to 538, n=10) | 0 (0 to 0, n=10) | 0 (0 to 0, n=10) | 6 (6 to 10, n=10) |
| 4 | 493 (491 to 623, n=10) | 0 (0 to 0, n=10) | 0 (0 to 0, n=10) | 7 (7 to 11, n=10) |
| 5 | 580 (576 to 668, n=10) | 0 (0 to 0, n=10) | 0 (0 to 0, n=10) | 8 (8 to 11, n=10) |
| 1 again, after closing the others | 245 (243 to 331, n=10) | 0 (0 to 0, n=10) | 0 (0 to 0, n=10) | 4 (4 to 7, n=10) |

| Each extra window adds | rss MB | private MB | exclusive MB |
|---|---|---|---|
| (every step of every run) | 85.3 (42.2 to 91.9, n=40) | 0.0 (0.0 to 0.0, n=40) | 0.0 (0.0 to 0.0, n=40) |

Processes in one run (private MB): one window: spike-windows 0, com.apple.WebKit.WebContent 0, com.apple.WebKit.GPU 0, com.apple.WebKit.Networking 0. With 5 windows: spike-windows 0, com.apple.WebKit.WebContent 0, com.apple.WebKit.WebContent 0, com.apple.WebKit.WebContent 0, com.apple.WebKit.WebContent 0, com.apple.WebKit.WebContent 0, com.apple.WebKit.GPU 0, com.apple.WebKit.Networking 0.

## The session does not reconnect

| Run | Client TCP connections | Shell pid before / after | Connection seen by the server, before / after | SSH sessions of the user on the server, before / after | Attaches / detaches | First window closed, session shown in | Same shell and connection |
|---|---|---|---|---|---|---|---|
| 1 | 1 | 10841 / 10841 | 127.0.0.1 49200 127.0.0.1 2223 / 127.0.0.1 49200 127.0.0.1 2223 | 0 / 0 | 19 / 18 | w2 (output shown) | true |
| 2 | 1 | 15123 / 15123 | 127.0.0.1 49203 127.0.0.1 2223 / 127.0.0.1 49203 127.0.0.1 2223 | 0 / 0 | 19 / 18 | w2 (output shown) | true |
| 3 | 1 | 19700 / 19700 | 127.0.0.1 49207 127.0.0.1 2223 / 127.0.0.1 49207 127.0.0.1 2223 | 0 / 0 | 19 / 18 | w2 (output shown) | true |

vim kept its unsaved text through the moves: 5 of 5 lines typed before, text typed after shown: true; 5 of 5 lines typed before, text typed after shown: true; 5 of 5 lines typed before, text typed after shown: true.

## What the terminals answered

Nobody types into a view during `move`: everything the scenario types goes to the session through the core. Every input a view sent is therefore its terminal answering a query (of the program, or of a replayed one). Policy: Owner (`All`: every view's answer reaches the program; `Owner`: only the view attached last, and nothing produced while a rebuilt screen is drawn).

| Run | Inputs from views | While drawing a rebuilt screen | From a view that was not the owner | Reached the program | Distinct answers |
|---|---|---|---|---|---|
| 1 | 56 | 42 | 7 | 7 | `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R`, `\x1b[>0;276;0c`, `\x1b]11;rgb:1010/1414/1f1f\x1b\\`, `\x1b]10;rgb:d8d8/dede/e9e9\x1b\\` |
| 2 | 56 | 42 | 7 | 7 | `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R`, `\x1b[>0;276;0c`, `\x1b]11;rgb:1010/1414/1f1f\x1b\\`, `\x1b]10;rgb:d8d8/dede/e9e9\x1b\\` |
| 3 | 56 | 42 | 7 | 7 | `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R`, `\x1b[>0;276;0c`, `\x1b]11;rgb:1010/1414/1f1f\x1b\\`, `\x1b]10;rgb:d8d8/dede/e9e9\x1b\\` |

## The screen after a move

Each move attaches a fresh terminal in another window, rebuilds its screen one way, and detaches the window it came from. The moved view is then compared with a window that watched the session from the start, at the same offset of the stream: text of each of the 40 rows, a signature of each row's colors and attributes, the cursor, and which buffer (normal or alternate) is active.

- `replay`: the last 1 MiB of output, as it was (what ADR-004 says).
- `replay-redraw`: the same, then the PTY is made one row shorter and back, so the program redraws.
- `snapshot`: the core's own copy of the screen (`vt100`), written out as escape codes. No history.
- `replay-snapshot`: the replay for the history, then the snapshot on top.

| Case | Way | Identical screens | Rows equal (text / attributes), worst run | Cursor equal | Buffer equal | History equal | Ring wrapped | Rebuilt bytes | Attach to drawn ms |
|---|---|---|---|---|---|---|---|---|---|
| shell | replay | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 2146 (2131 to 2146, n=3) | 29.7 (29.1 to 34.1, n=3) |
| shell | replay-redraw | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 2146 (2131 to 2146, n=3) | 21.5 (17.3 to 32.9, n=3) |
| shell | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 0/3 | 356 (356 to 356, n=3) | 26.9 (22.9 to 31.7, n=3) |
| shell | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 2666 (2651 to 2666, n=3) | 24.7 (23.7 to 25.1, n=3) |
| vim | replay | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 12714 (12699 to 12714, n=3) | 31.6 (23.0 to 41.3, n=3) |
| vim | replay-redraw | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 12714 (12699 to 12714, n=3) | 31.3 (26.4 to 38.1, n=3) |
| vim | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 0/3 | 4253 (4253 to 4253, n=3) | 24.0 (17.3 to 36.5, n=3) |
| vim | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 25682 (25680 to 25695, n=3) | 27.0 (25.0 to 33.2, n=3) |
| htop-fresh | replay | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 40189 (39137 to 46408, n=3) | 35.5 (34.8 to 39.8, n=3) |
| htop-fresh | replay-redraw | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 43331 (42959 to 50539, n=3) | 39.2 (26.0 to 41.4, n=3) |
| htop-fresh | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 0/3 | 4471 (4443 to 4589, n=3) | 36.1 (35.0 to 36.9, n=3) |
| htop-fresh | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 67537 (67276 to 74965, n=3) | 41.6 (37.6 to 47.0, n=3) |
| htop-wrapped | replay | 0/3 | 31 / 31 of 40 | 3/3 | 0/3 | 0/3 | 3/3 | 1048576 (1048576 to 1048576, n=3) | 51.4 (45.6 to 53.9, n=3) |
| htop-wrapped | replay-redraw | 0/3 | 40 / 40 of 40 | 3/3 | 0/3 | 0/3 | 3/3 | 1048576 (1048576 to 1048576, n=3) | 53.9 (49.3 to 56.1, n=3) |
| htop-wrapped | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 3/3 | 4480 (4435 to 4532, n=3) | 45.0 (33.6 to 48.3, n=3) |
| htop-wrapped | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 3/3 | 1053044 (1053017 to 1053171, n=3) | 47.3 (46.7 to 51.3, n=3) |

After htop exits, in the wrapped case (a view moved with each way, compared with the reference once the shell is back):

| Way | Identical screens | Rows equal (text / attributes), worst run | Buffer equal |
|---|---|---|---|
| replay | 0/3 | 0 / 3 of 40 | 3/3 |
| replay-snapshot | 0/3 | 0 / 2 of 40 | 3/3 |

### Examples of rows that differ

- run 1, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
  - row 0: reference `` / moved ` 0  415G 40160 S   0.0  0.3  0:00.33 /System/Library/PrivateFrameworks/AppStoreDaemon.fram`
  - row 1: reference `    0[|||||||||||||||||||                            34.8%]   3[||||||||||||              ` / moved `      |||||||||||||||||||                            34.8       ||||||||||||              `
  - row 2: reference `    1[||||||||||||||||||||||                         39.1%]   4[||||||||||                ` / moved `      ||||||||||||||||||||||                         39.1       ||||||||||                `
- run 1, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
- run 2, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
  - row 0: reference `` / moved `(B 0.0  0:00.16 htop`
  - row 1: reference `    0[|||||||||||||||||                              31.6%]   3[|||||||||||||||           ` / moved `      |||||||||||||||||                              31.6       |||||||||||||||           `
  - row 2: reference `    1[||||||||||||                                   21.1%]   4[||||||||||||||            ` / moved `      ||||||||||||                                   21.1       ||||||||||||||            `
- run 2, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
- run 3, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
  - row 0: reference `` / moved `3.6  0.8  0:02.28`
  - row 1: reference `    0[|||||||||||||||||||||||||||||||||||            64.7%]   3[||||||                    ` / moved `      |||||||||||||||||||||||||||||||||||            64.7       ||||||                    `
  - row 2: reference `    1[||||||||||||||||||                             33.3%]   4[||||||                    ` / moved `      ||||||||||||||||||                             33.3       ||||||                    `
- run 3, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}

## Memory with the session

| Windows | rss MB | private MB | exclusive MB | Processes |
|---|---|---|---|---|
| 1, attached to the SSH session | 238 (237 to 238, n=3) | 0 (0 to 0, n=3) | 0 (0 to 0, n=3) | 4 (4 to 4, n=3) |
| 3 (two not attached yet) | 412 (412 to 413, n=3) | 0 (0 to 0, n=3) | 0 (0 to 0, n=3) | 6 (6 to 6, n=3) |

SSH connection and authentication: 141.2 (136.3 to 184.9, n=3) ms.

