# Windows spike results: windows-naive-answers

- Date: 2026-12-02T18:13:26.439Z
- System: Windows 11 Pro (windows/x86_64), kernel 26300
- CPU: AMD Ryzen 9 5900X 12-Core Processor, 24 threads; RAM 32 GB
- Webview: 158.0.4370.45; Tauri 2.13.0; release build: true; terminal renderer: n/a
- Display: device pixel ratio n/a; session n/a; GDK_BACKEND unset; WSL no; CI no
- Machine meanwhile: 6.4 (6.4 to 6.4, n=1) GB free; 43 Docker containers running
- Note: Windows 11 on the main machine (faster than PERF budgets' reference laptop). Also running: Docker Desktop with about 37 containers of SpelaionDB's test environment (Oracle, SQL Server, Cassandra, Couchbase and others; about 5% of the CPU), a browser, an animated wallpaper, NVIDIA Broadcast, NZXT CAM and Battle.net (together about 5%). Other agent sessions idle. Every view's terminal answers reach the program (--view-answers all).

Memory: `rss` adds up the resident memory of the app and every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows (Task Manager) and the proportional set size (PSS) on Linux. `exclusive` is the commit charge (private bytes) on Windows and the unique set size (USS) on Linux. Each figure is the median of five readings taken after the window settled for 3 s (2 s in `move`). Spreads are "median (min to max, n)" over runs.

## The session does not reconnect

| Run | Client TCP connections | Shell pid before / after | Connection seen by the server, before / after | SSH sessions of the user on the server, before / after | Attaches / detaches | First window closed, session shown in | Same shell and connection |
|---|---|---|---|---|---|---|---|
| 1 | 1 | 11 / 11 | 172.17.0.1 46190 172.17.0.3 22 / 172.17.0.1 46190 172.17.0.3 22 | 1 / 1 | 19 / 18 | w2 (output shown) | true |

vim kept its unsaved text through the moves: 0 of 5 lines typed before, text typed after shown: false.

## What the terminals answered

Nobody types into a view during `move`: everything the scenario types goes to the session through the core. Every input a view sent is therefore its terminal answering a query (of the program, or of a replayed one). Policy: All (`All`: every view's answer reaches the program; `Owner`: only the view attached last, and nothing produced while a rebuilt screen is drawn).

| Run | Inputs from views | While drawing a rebuilt screen | From a view that was not the owner | Reached the program | Distinct answers |
|---|---|---|---|---|---|
| 1 | 98 | 75 | 11 | 98 | `\x1b[11;17R`, `\x1b[14;17R`, `\x1b[40;17R`, `\x1b[O`, `\x1b[2;2R`, `\x1b[3;1R` |

## The screen after a move

Each move attaches a fresh terminal in another window, rebuilds its screen one way, and detaches the window it came from. The moved view is then compared with a window that watched the session from the start, at the same offset of the stream: text of each of the 40 rows, a signature of each row's colors and attributes, the cursor, and which buffer (normal or alternate) is active.

- `replay`: the last 1 MiB of output, as it was (what ADR-004 says).
- `replay-redraw`: the same, then the PTY is made one row shorter and back, so the program redraws.
- `snapshot`: the core's own copy of the screen (`vt100`), written out as escape codes. No history.
- `replay-snapshot`: the replay for the history, then the snapshot on top.

| Case | Way | Identical screens | Rows equal (text / attributes), worst run | Cursor equal | Buffer equal | History equal | Ring wrapped | Rebuilt bytes | Attach to drawn ms |
|---|---|---|---|---|---|---|---|---|---|
| shell | replay | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 1/1 | 0/1 | 5375 (5375 to 5375, n=1) | 35.6 (35.6 to 35.6, n=1) |
| shell | replay-redraw | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 1/1 | 0/1 | 5375 (5375 to 5375, n=1) | 24.0 (24.0 to 24.0, n=1) |
| shell | snapshot | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 0/1 | 0/1 | 2851 (2851 to 2851, n=1) | 16.4 (16.4 to 16.4, n=1) |
| shell | replay-snapshot | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 1/1 | 0/1 | 8278 (8278 to 8278, n=1) | 21.3 (21.3 to 21.3, n=1) |
| vim | replay | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 1/1 | 0/1 | 17403 (17403 to 17403, n=1) | 22.3 (22.3 to 22.3, n=1) |
| vim | replay-redraw | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 1/1 | 0/1 | 17531 (17531 to 17531, n=1) | 20.0 (20.0 to 20.0, n=1) |
| vim | snapshot | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 0/1 | 0/1 | 4722 (4722 to 4722, n=1) | 12.3 (12.3 to 12.3, n=1) |
| vim | replay-snapshot | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 1/1 | 0/1 | 32049 (32049 to 32049, n=1) | 15.5 (15.5 to 15.5, n=1) |
| htop-fresh | replay | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 1/1 | 0/1 | 48245 (48245 to 48245, n=1) | 55.0 (55.0 to 55.0, n=1) |
| htop-fresh | replay-redraw | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 1/1 | 0/1 | 68179 (68179 to 68179, n=1) | 35.6 (35.6 to 35.6, n=1) |
| htop-fresh | snapshot | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 0/1 | 0/1 | 2334 (2334 to 2334, n=1) | 16.3 (16.3 to 16.3, n=1) |
| htop-fresh | replay-snapshot | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 1/1 | 0/1 | 106227 (106227 to 106227, n=1) | 31.4 (31.4 to 31.4, n=1) |
| htop-wrapped | replay | 0/1 | 40 / 40 of 40 | 1/1 | 0/1 | 0/1 | 1/1 | 1048576 (1048576 to 1048576, n=1) | 60.1 (60.1 to 60.1, n=1) |
| htop-wrapped | replay-redraw | 0/1 | 40 / 40 of 40 | 1/1 | 0/1 | 0/1 | 1/1 | 1048576 (1048576 to 1048576, n=1) | 48.2 (48.2 to 48.2, n=1) |
| htop-wrapped | snapshot | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 0/1 | 1/1 | 2204 (2204 to 2204, n=1) | 19.1 (19.1 to 19.1, n=1) |
| htop-wrapped | replay-snapshot | 1/1 | 40 / 40 of 40 | 1/1 | 1/1 | 0/1 | 1/1 | 1050794 (1050794 to 1050794, n=1) | 47.6 (47.6 to 47.6, n=1) |

After htop exits, in the wrapped case (a view moved with each way, compared with the reference once the shell is back):

| Way | Identical screens | Rows equal (text / attributes), worst run | Buffer equal |
|---|---|---|---|
| replay | 0/1 | 0 / 15 of 40 | 1/1 |
| replay-snapshot | 0/1 | 0 / 14 of 40 | 1/1 |

### Examples of rows that differ

- run 1, htop-wrapped, replay: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}
- run 1, htop-wrapped, replay-redraw: cursor {"moved":[81,39],"reference":[81,39]}, buffer {"moved":"normal","reference":"alternate"}

## Memory with the session

| Windows | rss MB | private MB | exclusive MB | Processes |
|---|---|---|---|---|
| 1, attached to the SSH session | 359 (359 to 359, n=1) | 88 (88 to 88, n=1) | 198 (198 to 198, n=1) | 7 (7 to 7, n=1) |
| 3 (two not attached yet) | 534 (534 to 534, n=1) | 145 (145 to 145, n=1) | 312 (312 to 312, n=1) | 9 (9 to 9, n=1) |

SSH connection and authentication: 81.8 (81.8 to 81.8, n=1) ms.

