# Windows spike results: linux-wsl

- Date: 2026-12-02T18:27:20.236Z
- System: Linux (Ubuntu 24.04) (linux/x86_64), kernel 6.6.87.1-microsoft-standard-WSL2
- CPU: AMD Ryzen 9 5900X 12-Core Processor, 24 threads; RAM 16 GB
- Webview: 2.52.6; Tauri 2.13.0; release build: true; terminal renderer: webgl
- Display: device pixel ratio 1; session n/a; GDK_BACKEND unset; WSL Ubuntu; CI no
- Machine meanwhile: 6.7 (6.6 to 6.8, n=13) GB free; n/a Docker containers running; load average 4.52 (2.81 to 9.11, n=13)
- Note: WSL 2 (Ubuntu 24.04) on the main Windows machine: WebKitGTK through WSLg, Mesa software rendering. SSH server: the container on the Windows side, reached at 127.0.0.1:2223. Also running on the machine: Docker Desktop with about 37 containers of SpelaionDB test environment, a browser, an animated wallpaper; other agent sessions idle.

Memory: `rss` adds up the resident memory of the app and every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows (Task Manager) and the proportional set size (PSS) on Linux. `exclusive` is the commit charge (private bytes) on Windows and the unique set size (USS) on Linux. Each figure is the median of five readings taken after the window settled for 3 s (2 s in `move`). Spreads are "median (min to max, n)" over runs.

## Launch to a usable window

Usable: the page has an xterm.js terminal open and has drawn two frames. No session yet (PERF-1, PERF-3).

| Measure | Median (min to max, n) |
|---|---|
| Process spawned -> first window usable (ms) | 702.3 (678.5 to 1678.7, n=10) |
| `main` -> first window usable (ms) | 669.7 (643.5 to 1554.9, n=10) |
| First run only, spawned -> usable (ms) | 1678.7 |
| Extra window: asked -> usable (ms) | 496.6 (450.5 to 605.4, n=40) |

## Memory per window, no session

| Windows open | rss MB | private MB | exclusive MB | Processes |
|---|---|---|---|---|
| 1 | 555 (552 to 556, n=10) | 406 (404 to 407, n=10) | 301 (299 to 302, n=10) | 3 (3 to 3, n=10) |
| 2 | 886 (884 to 888, n=10) | 575 (572 to 576, n=10) | 405 (402 to 408, n=10) | 4 (4 to 4, n=10) |
| 3 | 1215 (1212 to 1219, n=10) | 739 (738 to 742, n=10) | 563 (562 to 567, n=10) | 5 (5 to 5, n=10) |
| 4 | 1543 (1542 to 1548, n=10) | 905 (903 to 907, n=10) | 723 (721 to 725, n=10) | 6 (6 to 6, n=10) |
| 5 | 1871 (1869 to 1875, n=10) | 1068 (1064 to 1070, n=10) | 880 (875 to 883, n=10) | 7 (7 to 7, n=10) |
| 1 again, after closing the others | 552 (550 to 554, n=10) | 403 (402 to 405, n=10) | 299 (296 to 302, n=10) | 3 (3 to 3, n=10) |

| Each extra window adds | rss MB | private MB | exclusive MB |
|---|---|---|---|
| (every step of every run) | 329.1 (323.7 to 332.7, n=40) | 165.0 (160.5 to 171.2, n=40) | 157.6 (101.9 to 163.5, n=40) |

Processes in one run (private MB): one window: WebKitWebProces 263, spike-windows 121, WebKitNetworkPr 20. With 5 windows: WebKitWebProces 190, WebKitWebProces 189, WebKitWebProces 185, WebKitWebProces 185, WebKitWebProces 184, spike-windows 119, WebKitNetworkPr 15.

## The session does not reconnect

| Run | Client TCP connections | Shell pid before / after | Connection seen by the server, before / after | SSH sessions of the user on the server, before / after | Attaches / detaches | First window closed, session shown in | Same shell and connection |
|---|---|---|---|---|---|---|---|
| 1 | 1 | 11 / 11 | 172.17.0.1 60414 172.17.0.3 22 / 172.17.0.1 60414 172.17.0.3 22 | 1 / 1 | 19 / 18 | w2 (output shown) | true |
| 2 | 1 | 26 / 26 | 172.17.0.1 57282 172.17.0.3 22 / 172.17.0.1 57282 172.17.0.3 22 | 1 / 1 | 19 / 18 | w2 (output shown) | true |
| 3 | 1 | 41 / 41 | 172.17.0.1 48772 172.17.0.3 22 / 172.17.0.1 48772 172.17.0.3 22 | 1 / 1 | 19 / 18 | w2 (output shown) | true |

vim kept its unsaved text through the moves: 5 of 5 lines typed before, text typed after shown: true; 5 of 5 lines typed before, text typed after shown: true; 5 of 5 lines typed before, text typed after shown: true.

## What the terminals answered

Nobody types into a view during `move`: everything the scenario types goes to the session through the core. Every input a view sent is therefore its terminal answering a query (of the program, or of a replayed one). Policy: Owner (`All`: every view's answer reaches the program; `Owner`: only the view attached last, and nothing produced while a rebuilt screen is drawn).

| Run | Inputs from views | While drawing a rebuilt screen | From a view that was not the owner | Reached the program | Distinct answers |
|---|---|---|---|---|---|
| 1 | 98 | 75 | 11 | 12 | `\x1b[11;17R`, `\x1b[14;17R`, `\x1b[40;17R`, `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R` |
| 2 | 98 | 74 | 11 | 13 | `\x1b[11;17R`, `\x1b[14;17R`, `\x1b[40;17R`, `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R` |
| 3 | 98 | 74 | 11 | 13 | `\x1b[11;17R`, `\x1b[14;17R`, `\x1b[40;17R`, `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R` |

## The screen after a move

Each move attaches a fresh terminal in another window, rebuilds its screen one way, and detaches the window it came from. The moved view is then compared with a window that watched the session from the start, at the same offset of the stream: text of each of the 40 rows, a signature of each row's colors and attributes, the cursor, and which buffer (normal or alternate) is active.

- `replay`: the last 1 MiB of output, as it was (what ADR-004 says).
- `replay-redraw`: the same, then the PTY is made one row shorter and back, so the program redraws.
- `snapshot`: the core's own copy of the screen (`vt100`), written out as escape codes. No history.
- `replay-snapshot`: the replay for the history, then the snapshot on top.

| Case | Way | Identical screens | Rows equal (text / attributes), worst run | Cursor equal | Buffer equal | History equal | Ring wrapped | Rebuilt bytes | Attach to drawn ms |
|---|---|---|---|---|---|---|---|---|---|
| shell | replay | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 5375 (5375 to 5375, n=3) | 178.2 (176.6 to 190.1, n=3) |
| shell | replay-redraw | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 5375 (5375 to 5375, n=3) | 130.4 (125.7 to 135.4, n=3) |
| shell | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 0/3 | 2851 (2851 to 2851, n=3) | 127.0 (126.7 to 143.0, n=3) |
| shell | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 8278 (8278 to 8278, n=3) | 126.3 (122.9 to 143.3, n=3) |
| vim | replay | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 15988 (15988 to 15988, n=3) | 109.3 (104.7 to 118.7, n=3) |
| vim | replay-redraw | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 15988 (15988 to 15988, n=3) | 123.5 (111.6 to 135.8, n=3) |
| vim | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 0/3 | 4272 (4272 to 4272, n=3) | 101.6 (94.8 to 120.3, n=3) |
| vim | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 28971 (28971 to 28971, n=3) | 101.4 (96.7 to 117.3, n=3) |
| htop-fresh | replay | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 48443 (48389 to 50158, n=3) | 230.6 (217.5 to 251.1, n=3) |
| htop-fresh | replay-redraw | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 53492 (52943 to 55157, n=3) | 234.2 (220.2 to 247.3, n=3) |
| htop-fresh | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 0/3 | 2677 (2661 to 2677, n=3) | 218.0 (202.9 to 218.6, n=3) |
| htop-fresh | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 3/3 | 0/3 | 79403 (78651 to 79919, n=3) | 223.7 (218.3 to 265.4, n=3) |
| htop-wrapped | replay | 0/3 | 30 / 30 of 40 | 3/3 | 0/3 | 0/3 | 3/3 | 1048576 (1048576 to 1048576, n=3) | 221.3 (195.9 to 256.1, n=3) |
| htop-wrapped | replay-redraw | 0/3 | 40 / 40 of 40 | 3/3 | 0/3 | 0/3 | 3/3 | 1048576 (1048576 to 1048576, n=3) | 209.6 (195.5 to 240.6, n=3) |
| htop-wrapped | snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 3/3 | 2637 (2581 to 2688, n=3) | 213.1 (212.8 to 215.7, n=3) |
| htop-wrapped | replay-snapshot | 3/3 | 40 / 40 of 40 | 3/3 | 3/3 | 0/3 | 3/3 | 1051292 (1051242 to 1051304, n=3) | 226.1 (213.9 to 234.5, n=3) |

After htop exits, in the wrapped case (a view moved with each way, compared with the reference once the shell is back):

| Way | Identical screens | Rows equal (text / attributes), worst run | Buffer equal |
|---|---|---|---|
| replay | 0/3 | 0 / 15 of 40 | 3/3 |
| replay-snapshot | 0/3 | 0 / 14 of 40 | 3/3 |

### Examples of rows that differ

- run 1, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
  - row 0: reference `` / moved `|||40.0                                                                                   `
  - row 1: reference `    0[||||50.0%]   3[|   10.0%]  6[||  20.0%]  9[|   11.1%]  12[||| 27.3%]  15[||  18.2%] ` / moved `      ||||50.0%      |   10.0%]  6[||  20.0%]  9[|   11.1%      ||| 27.3%      ||  18.2%  `
  - row 2: reference `    1[||||36.4%]   4[||| 27.3%]  7[||||36.4%] 10[|   11.1%]  13[|   10.0%]  16[     0.0%] ` / moved `      ||||36.4%      ||| 27.3%]  7[||||36.4%] 10[|   11.1%      |   10.0%           0.0%  `
- run 1, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
- run 2, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
  - row 0: reference `` / moved `0m  2`
  - row 1: reference `    0[||  20.0%]   3[     0.0%]  6[|   10.0%]  9[     0.0%]  12[|   10.0%]  15[     0.0%] ` / moved `      ||  20.0%           0.0%]  6[|   10.0%]  9[     0.0%      |   10.0%           0.0%  `
  - row 2: reference `    1[|   10.0%]   4[||||50.0%]  7[     0.0%] 10[|   11.1%]  13[|    9.1%]  16[|   10.0%] ` / moved `      |   10.0%      ||||50.0%]  7[     0.0%] 10[|   11.1%      |    9.1%      |   10.0%  `
- run 2, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
- run 3, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
  - row 0: reference `` / moved `44.4                                                                                      `
  - row 1: reference `    0[||||50.0%]   3[     0.0%]  6[||  20.0%]  9[     0.0%]  12[||| 25.0%]  15[||| 27.3%] ` / moved `      ||||50.0%           0.0%     ||  20.0%]  9[     0.0%      ||| 25.0%      ||| 27.3%  `
  - row 2: reference `    1[||  20.0%]   4[||  18.2%]  7[|   10.0%] 10[||| 27.3%]  13[|   10.0%]  16[||| 27.3%] ` / moved `      ||  20.0%      ||  18.2%]  7[|   10.0%] 10[||| 27.3%      |   10.0%      ||| 27.3%  `
- run 3, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}

## Memory with the session

| Windows | rss MB | private MB | exclusive MB | Processes |
|---|---|---|---|---|
| 1, attached to the SSH session | 558 (557 to 559, n=3) | 408 (408 to 409, n=3) | 303 (303 to 304, n=3) | 3 (3 to 3, n=3) |
| 3 (two not attached yet) | 1225 (1225 to 1227, n=3) | 750 (749 to 750, n=3) | 574 (573 to 574, n=3) | 5 (5 to 5, n=3) |

SSH connection and authentication: 67.7 (66.6 to 75.2, n=3) ms.

