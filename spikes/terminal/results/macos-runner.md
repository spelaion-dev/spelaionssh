# Terminal spike results: ci-macos-latest

- Date: 2026-12-03T05:02:24.711Z
- System: macOS 26.7.2 Tahoe (macos/aarch64), kernel 25.6.0
- CPU: Apple M1 (Virtual), 3 threads; RAM 7 GB
- Webview: 21624.5.1.11.3; Tauri 2.13.0; release build: true
- WebGL2: true; renderer: Apple GPU
- Display: device pixel ratio 1; session n/a; GDK_BACKEND unset; WSL no; CI true
- Input reached Rust as raw bytes: yes

`rss` adds up the resident memory of the app and of every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows and the proportional set size on Linux; it is not available on macOS.

## Flood

| Scenario | Runs | MB | Seconds (min / median / max) | MB/s | Complete | Renderer | Peak rss MB | Peak private MB | Before rss / private MB | Frame gap p50 / p99 / max ms | Gaps > 100 ms | Timer late max ms | Native loop max ms | Max unacknowledged KiB | Other session echo p50 / p99 / max ms (idle) | (during flood) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| flood-webgl-plain | 3 | 100 | 4.87 / 4.90 / 5.40 | 20.4 | true | webgl | 335 | 0 | 244 / 0 | 17.0 / 34.0 / 87.0 | 0 | 63.0 | 9.0 | 1280 | 2.0 / 17.0 / 17.0 | 3.0 / 16.0 / 16.0 |
| flood-webgl-color | 3 | 100 | 8.26 / 8.79 / 11.38 | 11.4 | true | webgl | 347 | 0 | 244 / 0 | 17.0 / 52.0 / 264.0 | 1 | 247.0 | 19.9 | 1280 | 2.0 / 19.0 / 19.0 | 3.0 / 40.0 / 72.0 |
| flood-dom-plain | 3 | 100 | 7.79 / 16.87 / 19.03 | 5.9 | true | dom | 334 | 0 | 209 / 0 | 17.0 / 49.0 / 99.0 | 0 | 87.0 | 35.8 | 1280 | 3.0 / 7.0 / 7.0 | 11.0 / 46.0 / 68.0 |
| flood-dom-color | 3 | 100 | 11.42 / 13.31 / 21.66 | 7.5 | true | dom | 365 | 0 | 209 / 0 | 17.0 / 55.0 / 143.0 | 1 | 128.0 | 26.2 | 1280 | 2.0 / 5.0 / 5.0 | 4.0 / 23.0 / 37.0 |
| flood-channel-only | 3 | 100 | 0.40 / 0.54 / 0.66 | 184.5 | true | none | 408 | 0 | 252 / 0 | 16.0 / 29.0 / 29.0 | 0 | 7.0 | 2.8 | 1280 | 3.0 / 5.0 / 5.0 | 3.0 / 19.0 / 19.0 |
| flood-webgl-plain-whole-batches | 1 | 100 | 2.45 / 2.45 / 2.45 | 40.8 | true | webgl | 330 | 0 | 245 / 0 | 17.0 / 47.0 / 62.0 | 0 | 44.0 | 1.4 | 1280 | 3.0 / 6.0 / 6.0 | 7.0 / 55.0 / 55.0 |
| flood-webgl-plain-one-batch-per-frame | 1 | 100 | 4.36 / 4.36 / 4.36 | 23.0 | true | webgl | 322 | 0 | 243 / 0 | 17.0 / 22.0 / 38.0 | 0 | 34.0 | 2.5 | 2976 | 2.0 / 4.0 / 4.0 | 2.0 / 17.0 / 17.0 |

## Typing latency: latency-idle (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 4.05 | 17.50 | 28.70 | 186.23 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 265 | 2.00 | 4.00 | 8.00 | 45.00 |
| Page -> Rust -> echo processed by the terminal | 265 | 3.00 | 5.00 | 12.00 | 47.00 |

## Typing latency: latency-during-flood (another session in the window showing 23.3 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 11.85 | 20.90 | 23.93 | 77.22 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 282 | 2.00 | 4.00 | 6.00 | 7.00 |
| Page -> Rust -> echo processed by the terminal | 282 | 2.00 | 5.00 | 9.00 | 20.00 |

## Typing latency: latency-during-flood-whole-batches (another session in the window showing 49.6 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 15.67 | 28.21 | 38.92 | 40.02 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 239 | 3.00 | 14.00 | 16.00 | 22.00 |
| Page -> Rust -> echo processed by the terminal | 239 | 5.00 | 16.00 | 20.00 | 26.00 |

## Typing latency: latency-during-channel-only-flood (another session in the window receiving and dropping 333.1 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 3.83 | 11.02 | 17.43 | 43.62 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 285 | 1.00 | 3.00 | 6.00 | 7.00 |
| Page -> Rust -> echo processed by the terminal | 285 | 2.00 | 5.00 | 8.00 | 11.00 |

## Memory with many sessions

| Sessions | Scrollback | Size | Buffers full | Window, no terminal (rss / private MB) | One session | All sessions | All, later | First session costs | Each extra session costs (rss / private MB) |
|---|---|---|---|---|---|---|---|---|---|
| 20 | 1000 | 120x40 | true | 194 / 0 | 256 / 0 | 357 / 0 | 357 / 0 | 63.0 / 0.0 | 5.3 / 0.0 |
| 20 | 2000 | 120x40 | true | 194 / 0 | 265 / 0 | 396 / 0 | 395 / 0 | 71.4 / 0.0 | 6.8 / 0.0 |
| 20 | 5000 | 120x40 | true | 194 / 0 | 285 / 0 | 515 / 0 | 514 / 0 | 90.7 / 0.0 | 12.1 / 0.0 |
| 20 | 10000 | 120x40 | true | 194 / 0 | 295 / 0 | 829 / 0 | 828 / 0 | 101.2 / 0.0 | 28.1 / 0.0 |

## WebGL

Of 20 terminals drawing at once, 20 started with WebGL and 16 still had it after a few seconds (4 contexts lost).

