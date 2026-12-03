# Windows spike results: windows

- Date: 2026-12-02T18:10:21.693Z
- System: Windows 11 Pro (windows/x86_64), kernel 26300
- CPU: AMD Ryzen 9 5900X 12-Core Processor, 24 threads; RAM 32 GB
- Webview: 158.0.4370.45; Tauri 2.13.0; release build: true; terminal renderer: webgl
- Display: device pixel ratio 1; session n/a; GDK_BACKEND unset; WSL no; CI no
- Machine meanwhile: 6.0 (5.8 to 6.3, n=13) GB free; 43 Docker containers running
- Note: Windows 11 on the main machine (faster than PERF budgets' reference laptop). Also running: Docker Desktop with about 37 containers of SpelaionDB's test environment (Oracle, SQL Server, Cassandra, Couchbase and others; about 5% of the CPU), a browser, an animated wallpaper, NVIDIA Broadcast, NZXT CAM and Battle.net (together about 5%). Other agent sessions idle.

Memory: `rss` adds up the resident memory of the app and every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows (Task Manager) and the proportional set size (PSS) on Linux. `exclusive` is the commit charge (private bytes) on Windows and the unique set size (USS) on Linux. Each figure is the median of five readings taken after the window settled for 3 s (2 s in `move`). Spreads are "median (min to max, n)" over runs.

## Launch to a usable window

Usable: the page has an xterm.js terminal open and has drawn two frames. No session yet (PERF-1, PERF-3).

| Measure | Median (min to max, n) |
|---|---|
| Process spawned -> first window usable (ms) | 767.0 (723.1 to 841.7, n=10) |
| `main` -> first window usable (ms) | 750.4 (698.9 to 824.5, n=10) |
| First run only, spawned -> usable (ms) | 765.5 |
| Extra window: asked -> usable (ms) | 210.1 (182.4 to 322.9, n=40) |

## Memory per window, no session

| Windows open | rss MB | private MB | exclusive MB | Processes |
|---|---|---|---|---|
| 1 | 360 (359 to 362, n=10) | 85 (85 to 88, n=10) | 193 (191 to 196, n=10) | 7 (7 to 7, n=10) |
| 2 | 444 (443 to 450, n=10) | 112 (111 to 117, n=10) | 251 (248 to 256, n=10) | 8 (8 to 8, n=10) |
| 3 | 527 (526 to 537, n=10) | 140 (139 to 148, n=10) | 305 (303 to 312, n=10) | 9 (9 to 9, n=10) |
| 4 | 608 (606 to 619, n=10) | 166 (163 to 173, n=10) | 357 (353 to 362, n=10) | 10 (10 to 10, n=10) |
| 5 | 694 (690 to 701, n=10) | 194 (191 to 199, n=10) | 410 (406 to 417, n=10) | 11 (11 to 11, n=10) |
| 1 again, after closing the others | 377 (374 to 380, n=10) | 98 (96 to 99, n=10) | 268 (263 to 273, n=10) | 7 (7 to 7, n=10) |

| Each extra window adds | rss MB | private MB | exclusive MB |
|---|---|---|---|
| (every step of every run) | 83.7 (78.9 to 88.7, n=40) | 27.4 (22.8 to 31.1, n=40) | 54.9 (47.9 to 61.9, n=40) |

Processes in one run (private MB): one window: msedgewebview2.exe 26, msedgewebview2.exe 23, msedgewebview2.exe 22, msedgewebview2.exe 6, spike-windows.exe 5, msedgewebview2.exe 3, msedgewebview2.exe 2. With 5 windows: msedgewebview2.exe 34, msedgewebview2.exe 28, msedgewebview2.exe 23, msedgewebview2.exe 23, msedgewebview2.exe 23, msedgewebview2.exe 23, msedgewebview2.exe 23, msedgewebview2.exe 7, spike-windows.exe 6, msedgewebview2.exe 3, msedgewebview2.exe 2.

## The session does not reconnect

| Run | Client TCP connections | Shell pid before / after | Connection seen by the server, before / after | SSH sessions of the user on the server, before / after | Attaches / detaches | First window closed, session shown in | Same shell and connection |
|---|---|---|---|---|---|---|---|
| 1 | 1 | 11 / 11 | 172.17.0.1 35048 172.17.0.3 22 / 172.17.0.1 35048 172.17.0.3 22 | 1 / 1 | 19 / 18 | w2 (output shown) | true |
| 2 | 1 | 26 / 26 | 172.17.0.1 52468 172.17.0.3 22 / 172.17.0.1 52468 172.17.0.3 22 | 1 / 1 | 19 / 18 | w2 (output shown) | true |
| 3 | 1 | 41 / 41 | 172.17.0.1 56868 172.17.0.3 22 / 172.17.0.1 56868 172.17.0.3 22 | 1 / 1 | 19 / 18 | w2 (output shown) | true |

vim kept its unsaved text through the moves: 5 of 5 lines typed before, text typed after shown: true; 5 of 5 lines typed before, text typed after shown: true; 5 of 5 lines typed before, text typed after shown: true.

## What the terminals answered

Nobody types into a view during `move`: everything the scenario types goes to the session through the core. Every input a view sent is therefore its terminal answering a query (of the program, or of a replayed one). Policy: Owner (`All`: every view's answer reaches the program; `Owner`: only the view attached last, and nothing produced while a rebuilt screen is drawn).

| Run | Inputs from views | While drawing a rebuilt screen | From a view that was not the owner | Reached the program | Distinct answers |
|---|---|---|---|---|---|
| 1 | 98 | 75 | 11 | 12 | `\x1b[11;17R`, `\x1b[14;17R`, `\x1b[40;17R`, `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R` |
| 2 | 98 | 74 | 11 | 13 | `\x1b[11;17R`, `\x1b[14;17R`, `\x1b[40;17R`, `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R` |
| 3 | 98 | 75 | 11 | 12 | `\x1b[11;17R`, `\x1b[14;17R`, `\x1b[40;17R`, `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R` |

## The screen after a move

Each move attaches a fresh terminal in another window, rebuilds its screen one way, and detaches the window it came from. The moved view is then compared with a window that watched the session from the start, at the same offset of the stream: text of each of the 40 rows, a signature of each row's colors and attributes, the cursor, and which buffer (normal or alternate) is active.

- `replay`: the last 1 MiB of output, as it was (what ADR-004 says).
- `replay-redraw`: the same, then the PTY is made one row shorter and back, so the program redraws.
- `snapshot`: the core's own copy of the screen (`vt100`), written out as escape codes. No history.
- `replay-snapshot`: the replay for the history, then the snapshot on top.

| Case | Way | Identical screens | Rows equal (text / attributes), worst run | Cursor equal | Buffer equal | History equal | Ring wrapped | Rebuilt bytes | Attach to drawn ms |
|---|---|---|---|---|---|---|---|---|---|
| shell | replay | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 5375 (5375 to 5375, n=3) | 25.9 (24.1 to 35.6, n=3) |
| shell | replay-redraw | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 5375 (5375 to 5375, n=3) | 15.1 (15.0 to 21.5, n=3) |
| shell | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 0/3 | 2851 (2851 to 2851, n=3) | 13.9 (11.9 to 14.5, n=3) |
| shell | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 8278 (8278 to 8278, n=3) | 21.2 (16.5 to 21.8, n=3) |
| vim | replay | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 15988 (15988 to 15988, n=3) | 18.6 (17.2 to 21.2, n=3) |
| vim | replay-redraw | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 15988 (15988 to 15988, n=3) | 17.8 (13.8 to 23.9, n=3) |
| vim | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 0/3 | 4272 (4272 to 4272, n=3) | 12.6 (11.7 to 12.8, n=3) |
| vim | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 28971 (28971 to 28971, n=3) | 19.9 (16.3 to 23.0, n=3) |
| htop-fresh | replay | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 44541 (44248 to 46260, n=3) | 42.6 (42.2 to 58.0, n=3) |
| htop-fresh | replay-redraw | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 47108 (46937 to 48201, n=3) | 24.8 (24.6 to 38.2, n=3) |
| htop-fresh | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 0/3 | 2516 (2467 to 2624, n=3) | 17.7 (17.7 to 19.1, n=3) |
| htop-fresh | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 65023 (64258 to 67183, n=3) | 25.4 (24.2 to 33.7, n=3) |
| htop-wrapped | replay | 0/3 | 30 / 30 of 40 | 3/3 | 0/3 | 0/3 | 3/3 | 1048576 (1048576 to 1048576, n=3) | 50.4 (47.3 to 56.3, n=3) |
| htop-wrapped | replay-redraw | 0/3 | 40 / 40 of 40 | 3/3 | 0/3 | 0/3 | 3/3 | 1048576 (1048576 to 1048576, n=3) | 46.7 (44.7 to 48.3, n=3) |
| htop-wrapped | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 3/3 | 2595 (2556 to 2599, n=3) | 18.6 (18.0 to 18.9, n=3) |
| htop-wrapped | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 3/3 | 1051010 (1050989 to 1051171, n=3) | 52.0 (42.5 to 55.0, n=3) |

After htop exits, in the wrapped case (a view moved with each way, compared with the reference once the shell is back):

| Way | Identical screens | Rows equal (text / attributes), worst run | Buffer equal |
|---|---|---|---|
| replay | 0/3 | 0 / 15 of 40 | 3/3 |
| replay-snapshot | 0/3 | 0 / 14 of 40 | 3/3 |

### Examples of rows that differ

- run 1, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
  - row 0: reference `` / moved `4;109H     0.0`
  - row 1: reference `    0[|   10.0%]   3[     0.0%]  6[     0.0%]  9[     0.0%]  12[|   10.0%]  15[     0.0%] ` / moved `      |   10.0%           0.0%]  6[     0.0%]  9[     0.0%      |   10.0%           0.0%  `
  - row 2: reference `    1[     0.0%]   4[|    9.1%]  7[     0.0%] 10[|   10.0%]  13[     0.0%]  16[|   10.0%] ` / moved `           0.0%      |    9.1%]  7[     0.0%] 10[|   10.0%           0.0%      |   10.0%  `
- run 1, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
- run 2, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
  - row 0: reference `` / moved `(B||  2`
  - row 1: reference `    0[     0.0%]   3[     0.0%]  6[     0.0%]  9[     0.0%]  12[     0.0%]  15[     0.0%] ` / moved `           0.0%           0.0%]  6[     0.0%]  9[     0.0%           0.0%           0.0%  `
  - row 2: reference `    1[     0.0%]   4[|    9.1%]  7[     0.0%] 10[     0.0%]  13[     0.0%]  16[     0.0%] ` / moved `           0.0%      |    9.1%]  7[     0.0%] 10[     0.0%           0.0%           0.0%  `
- run 2, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
- run 3, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
  - row 0: reference `` / moved `||  2`
  - row 1: reference `    0[||| 27.3%]   3[||  16.7%]  6[|   11.1%]  9[     0.0%]  12[||| 30.0%]  15[     0.0%] ` / moved `      ||| 27.3%      ||  16.7%]  6[|   11.1%]  9[     0.0%      ||| 30.0%           0.0%  `
  - row 2: reference `    1[||| 27.3%]   4[||  22.2%]  7[|   10.0%] 10[|   10.0%]  13[     0.0%]  16[     0.0%] ` / moved `      ||| 27.3%      ||  22.2%]  7[|   10.0%] 10[|   10.0%           0.0%           0.0%  `
- run 3, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}

## Memory with the session

| Windows | rss MB | private MB | exclusive MB | Processes |
|---|---|---|---|---|
| 1, attached to the SSH session | 363 (363 to 365, n=3) | 88 (88 to 91, n=3) | 197 (197 to 200, n=3) | 7 (7 to 7, n=3) |
| 3 (two not attached yet) | 536 (532 to 539, n=3) | 145 (143 to 148, n=3) | 311 (311 to 312, n=3) | 9 (9 to 9, n=3) |

SSH connection and authentication: 75.1 (74.3 to 77.3, n=3) ms.

