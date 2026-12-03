# Terminal spike results: linux-wsl

- Date: 2026-12-02T07:23:28.889Z
- System: Linux (Ubuntu 24.04) (linux/x86_64), kernel 6.6.87.1-microsoft-standard-WSL2
- CPU: AMD Ryzen 9 5900X 12-Core Processor, 24 threads; RAM 16 GB
- Webview: 2.52.6; Tauri 2.13.0; release build: true
- WebGL2: true; renderer: Apple GPU
- Display: device pixel ratio 1; session n/a; GDK_BACKEND unset; WSL Ubuntu; CI no
- Input reached Rust as raw bytes: yes

`rss` adds up the resident memory of the app and of every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows and the proportional set size on Linux; it is not available on macOS.

## Flood

| Scenario | Runs | MB | Seconds (min / median / max) | MB/s | Complete | Renderer | Peak rss MB | Peak private MB | Before rss / private MB | Frame gap p50 / p99 / max ms | Gaps > 100 ms | Timer late max ms | Native loop max ms | Max unacknowledged KiB | Other session echo p50 / p99 / max ms (idle) | (during flood) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| flood-webgl-plain | 3 | 100 | 4.38 / 4.76 / 4.79 | 21.0 | true | webgl | 638 | 488 | 581 / 433 | 17.0 / 34.0 / 48.0 | 0 | 16.0 | 8.4 | 1280 | 2.0 / 10.0 / 10.0 | 4.0 / 21.0 / 21.0 |
| flood-webgl-color | 3 | 100 | 15.90 / 16.20 / 16.71 | 6.2 | true | webgl | 643 | 492 | 584 / 431 | 29.0 / 133.0 / 452.0 | 12 | 439.0 | 9.0 | 1280 | 1.0 / 3.0 / 3.0 | 2.0 / 39.0 / 73.0 |
| flood-dom-plain | 3 | 100 | 7.16 / 7.45 / 8.38 | 13.4 | true | dom | 695 | 546 | 547 / 395 | 17.0 / 31.0 / 34.0 | 0 | 24.0 | 11.6 | 1280 | 2.0 / 4.0 / 4.0 | 4.0 / 13.0 / 14.0 |
| flood-channel-only | 3 | 100 | 1.06 / 1.08 / 1.16 | 92.9 | true | none | 680 | 528 | 589 / 436 | 16.0 / 31.0 / 31.0 | 0 | 7.0 | 6.6 | 1280 | 2.0 / 4.0 / 4.0 | 4.0 / 7.0 / 7.0 |
| flood-webgl-plain-whole-batches | 1 | 100 | 3.16 / 3.16 / 3.16 | 31.6 | true | webgl | 645 | 491 | 585 / 431 | 18.0 / 35.0 / 57.0 | 0 | 27.0 | 7.1 | 1280 | 2.0 / 3.0 / 3.0 | 8.0 / 31.0 / 31.0 |
| flood-webgl-plain-one-batch-per-frame | 1 | 100 | 4.45 / 4.45 / 4.45 | 22.5 | true | webgl | 640 | 490 | 588 / 435 | 18.0 / 30.0 / 36.0 | 0 | 12.0 | 8.7 | 3040 | 2.0 / 5.0 / 5.0 | 2.0 / 15.0 / 15.0 |

## Typing latency: latency-idle (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 1.28 | 1.48 | 1.69 | 3.54 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 287 | 1.00 | 2.00 | 2.00 | 2.00 |
| Page -> Rust -> echo processed by the terminal | 287 | 1.00 | 2.00 | 3.00 | 3.00 |

## Typing latency: latency-during-flood (another session in the window showing 18.2 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 6.89 | 13.57 | 19.67 | 26.23 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 281 | 2.00 | 6.00 | 8.00 | 17.00 |
| Page -> Rust -> echo processed by the terminal | 281 | 2.00 | 6.00 | 9.00 | 18.00 |

## Typing latency: latency-during-flood-whole-batches (another session in the window showing 31.7 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 11.18 | 21.09 | 26.44 | 30.91 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 238 | 7.00 | 16.00 | 20.00 | 25.00 |
| Page -> Rust -> echo processed by the terminal | 238 | 8.00 | 22.00 | 28.00 | 31.00 |

## Typing latency: latency-during-channel-only-flood (another session in the window receiving and dropping 107.1 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 4.43 | 9.39 | 13.33 | 16.40 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 279 | 4.00 | 10.00 | 12.00 | 15.00 |
| Page -> Rust -> echo processed by the terminal | 279 | 4.00 | 10.00 | 12.00 | 15.00 |

## Memory with many sessions

| Sessions | Scrollback | Size | Buffers full | Window, no terminal (rss / private MB) | One session | All sessions | All, later | First session costs | Each extra session costs (rss / private MB) |
|---|---|---|---|---|---|---|---|---|---|
| 20 | 1000 | 120x40 | true | 512 / 368 | 592 / 439 | 644 / 491 | 639 / 486 | 80.2 / 71.2 | 2.5 / 2.5 |
| 20 | 5000 | 120x40 | true | 520 / 373 | 605 / 453 | 807 / 656 | 804 / 651 | 85.3 / 80.0 | 10.4 / 10.4 |
| 20 | 10000 | 120x40 | true | 511 / 368 | 619 / 466 | 1013 / 860 | 1010 / 856 | 107.8 / 98.4 | 20.5 / 20.5 |

## WebGL

Of 20 terminals drawing at once, 20 started with WebGL and 16 still had it after a few seconds (4 contexts lost).

