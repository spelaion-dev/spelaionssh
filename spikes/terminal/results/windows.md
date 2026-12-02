# Terminal spike results: windows

- Date: 2026-12-01T23:38:01.428Z
- System: Windows 11 Pro (windows/x86_64), kernel 26300
- CPU: AMD Ryzen 9 5900X 12-Core Processor, 24 threads; RAM 32 GB
- Webview: 158.0.4370.45; Tauri 2.13.0; release build: true
- WebGL2: true; renderer: ANGLE (NVIDIA, NVIDIA GeForce RTX 3080 Ti (0x00002208) Direct3D11 vs_5_0 ps_5_0, D3D11)
- Display: device pixel ratio 1; session n/a; GDK_BACKEND unset; WSL no; CI no
- Input reached Rust as raw bytes: yes

`rss` adds up the resident memory of the app and of every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows and the proportional set size on Linux; it is not available on macOS.

## Flood

| Scenario | Runs | MB | Seconds (min / median / max) | MB/s | Complete | Renderer | Peak rss MB | Peak private MB | Before rss / private MB | Frame gap p50 / p99 / max ms | Gaps > 100 ms | Timer late max ms | Native loop max ms | Max unacknowledged KiB | Other session echo p50 / p99 / max ms (idle) | (during flood) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| flood-webgl-plain | 3 | 100 | 3.02 / 3.55 / 4.72 | 28.2 | true | webgl | 475 | 185 | 381 / 96 | 6.1 / 6.3 / 12.1 | 0 | 9.1 | 4.6 | 1280 | 1.9 / 3.2 / 3.2 | 3.4 / 10.7 / 10.7 |
| flood-webgl-color | 3 | 100 | 4.47 / 4.96 / 5.69 | 20.1 | true | webgl | 484 | 193 | 381 / 96 | 6.1 / 12.1 / 79.4 | 0 | 79.1 | 7.1 | 1280 | 2.2 / 3.4 / 3.4 | 3.9 / 17.7 / 17.7 |
| flood-dom-plain | 3 | 100 | 3.95 / 4.28 / 4.66 | 23.3 | true | dom | 484 | 204 | 361 / 85 | 6.1 / 6.3 / 12.2 | 0 | 9.1 | 5.9 | 1280 | 2.0 / 3.0 / 3.0 | 4.1 / 11.7 / 11.7 |
| flood-channel-only | 3 | 100 | 1.31 / 1.61 / 1.75 | 62.2 | true | none | 437 | 149 | 384 / 99 | 6.1 / 6.5 / 13.5 | 0 | 7.9 | 9.7 | 1280 | 2.6 / 5.1 / 5.1 | 5.5 / 15.8 / 15.8 |
| flood-webgl-plain-whole-batches | 1 | 100 | 2.92 / 2.92 / 2.92 | 34.3 | true | webgl | 439 | 152 | 383 / 98 | 6.1 / 12.3 / 30.3 | 0 | 29.7 | 4.1 | 1280 | 2.0 / 3.4 / 3.4 | 7.6 / 19.1 / 19.1 |
| flood-webgl-plain-one-batch-per-frame | 1 | 100 | 4.22 / 4.22 / 4.22 | 23.7 | true | webgl | 437 | 151 | 381 / 96 | 6.1 / 6.3 / 12.2 | 0 | 5.6 | 6.9 | 2816 | 2.4 / 3.5 / 3.5 | 3.9 / 15.6 / 15.6 |

## Typing latency: latency-idle (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 3.17 | 4.71 | 14.76 | 20.92 |
| Key event in the page -> xterm.js hands the bytes over | 200 | 0.80 | 1.20 | 1.50 | 8.50 |
| Page -> Rust command -> back (IPC round trip) | 254 | 3.10 | 4.10 | 4.80 | 5.60 |
| Page -> Rust -> echo processed by the terminal | 254 | 2.00 | 2.70 | 3.20 | 3.70 |

## Typing latency: latency-during-flood (another session in the window showing 31.8 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 3.48 | 10.77 | 13.21 | 14.82 |
| Key event in the page -> xterm.js hands the bytes over | 200 | 0.80 | 1.80 | 5.10 | 8.30 |
| Page -> Rust command -> back (IPC round trip) | 267 | 3.90 | 10.80 | 14.70 | 16.20 |
| Page -> Rust -> echo processed by the terminal | 267 | 2.70 | 8.50 | 10.80 | 12.50 |

## Typing latency: latency-during-flood-whole-batches (another session in the window showing 42.5 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 5.07 | 13.20 | 18.42 | 22.16 |
| Key event in the page -> xterm.js hands the bytes over | 200 | 1.20 | 9.30 | 12.40 | 14.00 |
| Page -> Rust command -> back (IPC round trip) | 242 | 9.10 | 19.60 | 24.40 | 29.50 |
| Page -> Rust -> echo processed by the terminal | 242 | 7.10 | 14.80 | 21.90 | 23.70 |

## Typing latency: latency-during-channel-only-flood (another session in the window receiving and dropping 104.1 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 5.25 | 12.72 | 16.81 | 19.74 |
| Key event in the page -> xterm.js hands the bytes over | 200 | 0.60 | 1.10 | 6.00 | 9.00 |
| Page -> Rust command -> back (IPC round trip) | 268 | 5.70 | 10.60 | 12.10 | 13.70 |
| Page -> Rust -> echo processed by the terminal | 268 | 3.90 | 8.10 | 10.90 | 12.80 |

## Memory with many sessions

| Sessions | Scrollback | Size | Buffers full | Window, no terminal (rss / private MB) | One session | All sessions | All, later | First session costs | Each extra session costs (rss / private MB) |
|---|---|---|---|---|---|---|---|---|---|
| 20 | 1000 | 120x40 | true | 342 / 73 | 382 / 95 | 486 / 196 | 486 / 196 | 40.1 / 22.1 | 5.5 / 5.3 |
| 20 | 5000 | 120x40 | true | 348 / 76 | 397 / 110 | 755 / 466 | 756 / 466 | 49.5 / 34.2 | 18.9 / 18.7 |
| 20 | 10000 | 120x40 | true | 342 / 73 | 413 / 125 | 1006 / 715 | 1015 / 716 | 71.3 / 52.2 | 31.7 / 31.1 |

## WebGL

Of 20 terminals drawing at once, 20 started with WebGL and 16 still had it after a few seconds (4 contexts lost).

