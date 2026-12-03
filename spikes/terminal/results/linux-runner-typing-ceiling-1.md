# Terminal spike results: ci-ubuntu-24.04

- Date: 2026-12-03T12:39:14.662Z
- System: Linux (Ubuntu 24.04) (linux/x86_64), kernel 7.0.0-1020-azure
- CPU: AMD EPYC 7763 64-Core Processor, 4 threads; RAM 16 GB
- Webview: 2.52.6; Tauri 2.13.0; release build: true
- WebGL2: true; renderer: Apple GPU
- Display: device pixel ratio 1; session n/a; GDK_BACKEND unset; WSL no; CI true
- Input reached Rust as raw bytes: yes

`rss` adds up the resident memory of the app and of every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows and the proportional set size on Linux; it is not available on macOS.

## Flood

| Scenario | Runs | MB | Seconds (min / median / max) | MB/s | Complete | Renderer | Peak rss MB | Peak private MB | Before rss / private MB | Frame gap p50 / p99 / max ms | Gaps > 100 ms | Timer late max ms | Native loop max ms | Max unacknowledged KiB | Other session echo p50 / p99 / max ms (idle) | (during flood) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| flood-webgl-plain | 3 | 100 | 9.15 / 9.41 / 9.58 | 10.6 | true | webgl | 633 | 453 | 566 / 393 | 27.0 / 62.0 / 95.0 | 0 | 35.0 | 20.2 | 1280 | 1.0 / 4.0 / 4.0 | 6.0 / 25.0 / 35.0 |
| flood-webgl-color | 3 | 100 | 14.61 / 14.66 / 15.59 | 6.8 | true | webgl | 620 | 448 | 568 / 396 | 33.0 / 113.0 / 608.0 | 8 | 588.0 | 17.6 | 1280 | 1.0 / 5.0 / 5.0 | 4.0 / 26.0 / 51.0 |
| flood-dom-plain | 3 | 100 | 9.94 / 9.99 / 10.06 | 10.0 | true | dom | 605 | 435 | 528 / 357 | 18.0 / 38.0 / 53.0 | 0 | 27.0 | 16.0 | 1280 | 1.0 / 4.0 / 4.0 | 7.0 / 22.0 / 27.0 |
| flood-dom-color | 3 | 100 | 11.89 / 12.22 / 12.35 | 8.2 | true | dom | 623 | 451 | 531 / 360 | 21.0 / 44.0 / 93.0 | 0 | 53.0 | 15.1 | 1280 | 1.0 / 7.0 / 7.0 | 4.0 / 27.0 / 37.0 |
| flood-channel-only | 3 | 100 | 1.31 / 1.33 / 1.41 | 75.1 | true | none | 621 | 450 | 568 / 397 | 17.0 / 38.0 / 38.0 | 0 | 15.0 | 6.7 | 1280 | 1.0 / 4.0 / 4.0 | 4.0 / 31.0 / 31.0 |
| flood-webgl-plain-whole-batches | 1 | 100 | 5.08 / 5.08 / 5.08 | 19.7 | true | webgl | 622 | 452 | 560 / 390 | 36.0 / 74.0 / 82.0 | 0 | 52.0 | 17.3 | 1280 | 1.0 / 4.0 / 4.0 | 14.0 / 56.0 / 56.0 |
| flood-webgl-plain-one-batch-per-frame | 1 | 100 | 9.40 / 9.40 / 9.40 | 10.6 | true | webgl | 613 | 443 | 561 / 392 | 27.0 / 57.0 / 79.0 | 0 | 19.0 | 16.0 | 3072 | 1.0 / 3.0 / 3.0 | 6.0 / 28.0 / 35.0 |

## Typing latency: latency-idle (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 1.13 | 1.25 | 1.84 | 43.15 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 299 | 1.00 | 2.00 | 5.00 | 7.00 |
| Page -> Rust -> echo processed by the terminal | 299 | 1.00 | 2.00 | 5.00 | 7.00 |

## Typing latency: latency-during-flood (another session in the window showing 11.5 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 4.86 | 15.22 | 25.13 | 27.25 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 254 | 4.00 | 13.00 | 16.00 | 33.00 |
| Page -> Rust -> echo processed by the terminal | 254 | 5.00 | 14.00 | 17.00 | 34.00 |

## Typing latency: latency-during-flood-whole-batches (another session in the window showing 21.6 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 9.99 | 23.68 | 36.66 | 40.36 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 225 | 8.00 | 26.00 | 34.00 | 46.00 |
| Page -> Rust -> echo processed by the terminal | 225 | 9.00 | 29.00 | 36.00 | 46.00 |

## Typing latency: latency-during-channel-only-flood (another session in the window receiving and dropping 84.7 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 4.63 | 12.00 | 21.02 | 22.86 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 269 | 5.00 | 15.00 | 23.00 | 25.00 |
| Page -> Rust -> echo processed by the terminal | 269 | 5.00 | 15.00 | 23.00 | 25.00 |

## Typing latency: latency-during-flood-typing-ceiling (another session in the window showing 7.3 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 3.90 | 14.05 | 22.65 | 27.80 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 263 | 5.00 | 12.00 | 16.00 | 20.00 |
| Page -> Rust -> echo processed by the terminal | 263 | 5.00 | 13.00 | 20.00 | 33.00 |

## Typing latency: latency-during-channel-only-flood-typing-ceiling (another session in the window receiving and dropping 9.2 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 0.81 | 1.92 | 6.54 | 10.69 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 293 | 1.00 | 4.00 | 11.00 | 12.00 |
| Page -> Rust -> echo processed by the terminal | 293 | 1.00 | 4.00 | 12.00 | 13.00 |

## Memory with many sessions

| Sessions | Scrollback | Size | Buffers full | Window, no terminal (rss / private MB) | One session | All sessions | All, later | First session costs | Each extra session costs (rss / private MB) |
|---|---|---|---|---|---|---|---|---|---|
| 20 | 1000 | 120x40 | true | 498 / 334 | 577 / 406 | 628 / 456 | 623 / 452 | 79.0 / 72.7 | 2.4 / 2.4 |
| 20 | 2000 | 120x40 | true | 499 / 334 | 574 / 403 | 669 / 498 | 666 / 494 | 75.2 / 68.9 | 4.8 / 4.8 |
| 20 | 5000 | 120x40 | true | 499 / 334 | 588 / 417 | 795 / 624 | 792 / 621 | 89.2 / 82.9 | 10.8 / 10.7 |
| 20 | 10000 | 120x40 | true | 497 / 333 | 598 / 428 | 1000 / 829 | 996 / 826 | 101.5 / 95.2 | 20.9 / 20.9 |

## WebGL

Of 20 terminals drawing at once, 20 started with WebGL and 16 still had it after a few seconds (4 contexts lost).

