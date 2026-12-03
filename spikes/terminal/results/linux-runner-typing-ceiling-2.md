# Terminal spike results: ci-ubuntu-24.04

- Date: 2026-12-03T12:59:27.431Z
- System: Linux (Ubuntu 24.04) (linux/x86_64), kernel 7.0.0-1018-aws
- CPU: Intel(R) Xeon(R) 6975P-C, 4 threads; RAM 15 GB
- Webview: 2.52.6; Tauri 2.13.0; release build: true
- WebGL2: true; renderer: Apple GPU
- Display: device pixel ratio 1; session n/a; GDK_BACKEND unset; WSL no; CI true
- Input reached Rust as raw bytes: yes

`rss` adds up the resident memory of the app and of every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows and the proportional set size on Linux; it is not available on macOS.

## Flood

| Scenario | Runs | MB | Seconds (min / median / max) | MB/s | Complete | Renderer | Peak rss MB | Peak private MB | Before rss / private MB | Frame gap p50 / p99 / max ms | Gaps > 100 ms | Timer late max ms | Native loop max ms | Max unacknowledged KiB | Other session echo p50 / p99 / max ms (idle) | (during flood) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| flood-webgl-plain | 3 | 100 | 6.40 / 6.89 / 7.25 | 14.5 | true | webgl | 640 | 461 | 562 / 390 | 22.0 / 47.0 / 89.0 | 0 | 16.0 | 13.4 | 1280 | 2.0 / 4.0 / 4.0 | 4.0 / 13.0 / 18.0 |
| flood-webgl-color | 3 | 100 | 9.81 / 9.98 / 10.78 | 10.0 | true | webgl | 629 | 459 | 563 / 393 | 23.0 / 101.0 / 353.0 | 5 | 343.0 | 8.6 | 1280 | 1.0 / 3.0 / 3.0 | 3.0 / 17.0 / 23.0 |
| flood-dom-plain | 3 | 100 | 4.85 / 4.94 / 4.99 | 20.3 | true | dom | 610 | 437 | 526 / 355 | 17.0 / 32.0 / 38.0 | 0 | 13.0 | 7.0 | 1280 | 1.0 / 3.0 / 3.0 | 2.0 / 8.0 / 8.0 |
| flood-dom-color | 3 | 100 | 5.68 / 5.82 / 6.08 | 17.2 | true | dom | 631 | 459 | 529 / 358 | 17.0 / 34.0 / 70.0 | 0 | 35.0 | 8.7 | 1280 | 1.0 / 3.0 / 3.0 | 2.0 / 10.0 / 11.0 |
| flood-channel-only | 3 | 100 | 0.46 / 0.47 / 0.47 | 213.7 | true | none | 636 | 466 | 572 / 401 | 16.0 / 20.0 / 20.0 | 0 | 5.0 | 4.7 | 1280 | 1.0 / 3.0 / 3.0 | 1.0 / 2.0 / 2.0 |
| flood-webgl-plain-whole-batches | 1 | 100 | 2.95 / 2.95 / 2.95 | 33.9 | true | webgl | 627 | 456 | 568 / 397 | 25.0 / 61.0 / 62.0 | 0 | 22.0 | 13.9 | 1280 | 1.0 / 4.0 / 4.0 | 5.0 / 21.0 / 21.0 |
| flood-webgl-plain-one-batch-per-frame | 1 | 100 | 5.94 / 5.94 / 5.94 | 16.8 | true | webgl | 624 | 454 | 569 / 400 | 18.0 / 35.0 / 55.0 | 0 | 11.0 | 9.3 | 3040 | 1.0 / 3.0 / 3.0 | 3.0 / 12.0 / 16.0 |

## Typing latency: latency-idle (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 0.87 | 1.49 | 2.19 | 3.22 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 305 | 1.00 | 1.00 | 2.00 | 2.00 |
| Page -> Rust -> echo processed by the terminal | 305 | 1.00 | 2.00 | 2.00 | 3.00 |

## Typing latency: latency-during-flood (another session in the window showing 18.7 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 3.10 | 10.02 | 12.47 | 15.23 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 280 | 3.00 | 7.00 | 10.00 | 14.00 |
| Page -> Rust -> echo processed by the terminal | 280 | 3.00 | 8.00 | 11.00 | 14.00 |

## Typing latency: latency-during-flood-whole-batches (another session in the window showing 37.6 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 8.32 | 19.03 | 23.66 | 26.35 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 250 | 4.00 | 15.00 | 20.00 | 22.00 |
| Page -> Rust -> echo processed by the terminal | 250 | 4.00 | 18.00 | 22.00 | 23.00 |

## Typing latency: latency-during-channel-only-flood (another session in the window receiving and dropping 230.8 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 1.83 | 3.77 | 8.86 | 9.42 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 296 | 2.00 | 5.00 | 9.00 | 12.00 |
| Page -> Rust -> echo processed by the terminal | 296 | 2.00 | 5.00 | 9.00 | 12.00 |

## Typing latency: latency-during-flood-typing-ceiling (another session in the window showing 7.4 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 2.74 | 8.86 | 12.35 | 14.89 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 284 | 2.00 | 7.00 | 10.00 | 10.00 |
| Page -> Rust -> echo processed by the terminal | 284 | 3.00 | 8.00 | 10.00 | 12.00 |

## Typing latency: latency-during-channel-only-flood-typing-ceiling (another session in the window receiving and dropping 12.4 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 0.85 | 1.72 | 3.78 | 5.64 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 296 | 1.00 | 1.00 | 2.00 | 4.00 |
| Page -> Rust -> echo processed by the terminal | 296 | 1.00 | 1.00 | 2.00 | 4.00 |

## Typing latency: latency-during-flood-typing-ceiling-64k (another session in the window showing 3.8 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 3.07 | 10.89 | 13.49 | 16.00 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 279 | 2.00 | 9.00 | 11.00 | 11.00 |
| Page -> Rust -> echo processed by the terminal | 279 | 3.00 | 10.00 | 12.00 | 24.00 |

## Typing latency: latency-during-flood-typing-ceiling-32k (another session in the window showing 2.0 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 2.62 | 9.77 | 13.24 | 13.95 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 271 | 2.00 | 8.00 | 12.00 | 15.00 |
| Page -> Rust -> echo processed by the terminal | 271 | 3.00 | 9.00 | 14.00 | 21.00 |

## Memory with many sessions

| Sessions | Scrollback | Size | Buffers full | Window, no terminal (rss / private MB) | One session | All sessions | All, later | First session costs | Each extra session costs (rss / private MB) |
|---|---|---|---|---|---|---|---|---|---|
| 20 | 1000 | 120x40 | true | 495 / 332 | 573 / 403 | 627 / 457 | 621 / 451 | 78.0 / 71.7 | 2.5 / 2.5 |
| 20 | 2000 | 120x40 | true | 498 / 334 | 581 / 410 | 668 / 497 | 665 / 494 | 82.9 / 76.6 | 4.4 / 4.4 |
| 20 | 5000 | 120x40 | true | 495 / 331 | 583 / 413 | 790 / 620 | 786 / 616 | 88.3 / 82.0 | 10.7 / 10.7 |
| 20 | 10000 | 120x40 | true | 495 / 331 | 597 / 427 | 992 / 823 | 988 / 818 | 102.1 / 95.8 | 20.6 / 20.6 |

## WebGL

Of 20 terminals drawing at once, 20 started with WebGL and 16 still had it after a few seconds (4 contexts lost).

