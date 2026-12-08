# Terminal spike results: windows-typing-ceiling

- Date: 2026-12-03T12:33:29.218Z
- System: Windows 11 Pro (windows/x86_64), kernel 26300
- CPU: AMD Ryzen 9 5900X 12-Core Processor, 24 threads; RAM 32 GB
- Webview: 158.0.4370.45; Tauri 2.13.0; release build: true
- WebGL2: true; renderer: ANGLE (NVIDIA, NVIDIA GeForce RTX 3080 Ti (0x00002208) Direct3D11 vs_5_0 ps_5_0, D3D11)
- Display: device pixel ratio 1; session n/a; GDK_BACKEND unset; WSL no; CI no
- Input reached Rust as raw bytes: yes

`rss` adds up the resident memory of the app and of every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows and the proportional set size on Linux; it is not available on macOS.

## Typing latency: latency-idle (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | 0 | n/a | n/a | n/a | n/a |
| Page -> Rust command -> back (IPC round trip) | 253 | 3.20 | 4.60 | 5.70 | 21.60 |
| Page -> Rust -> echo processed by the terminal | 253 | 2.10 | 3.40 | 4.20 | 19.70 |

Real key presses: not asked for (lost: n/a).

## Typing latency: latency-during-flood (another session in the window showing 27.1 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | 0 | n/a | n/a | n/a | n/a |
| Page -> Rust command -> back (IPC round trip) | 268 | 5.10 | 13.10 | 17.70 | 22.00 |
| Page -> Rust -> echo processed by the terminal | 268 | 3.30 | 10.20 | 13.00 | 18.70 |

Real key presses: not asked for (lost: n/a).

## Typing latency: latency-during-channel-only-flood (another session in the window receiving and dropping 85.1 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | 0 | n/a | n/a | n/a | n/a |
| Page -> Rust command -> back (IPC round trip) | 262 | 6.70 | 13.00 | 18.20 | 18.50 |
| Page -> Rust -> echo processed by the terminal | 262 | 4.70 | 10.30 | 14.80 | 16.20 |

Real key presses: not asked for (lost: n/a).

## Typing latency: latency-during-flood-typing-ceiling (another session in the window showing 4.5 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | 0 | n/a | n/a | n/a | n/a |
| Page -> Rust command -> back (IPC round trip) | 273 | 2.90 | 5.60 | 7.80 | 10.00 |
| Page -> Rust -> echo processed by the terminal | 273 | 2.00 | 3.60 | 5.10 | 7.00 |

Real key presses: not asked for (lost: n/a).

## Typing latency: latency-during-channel-only-flood-typing-ceiling (another session in the window receiving and dropping 4.3 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | 0 | n/a | n/a | n/a | n/a |
| Page -> Rust command -> back (IPC round trip) | 259 | 3.00 | 4.40 | 5.50 | 6.20 |
| Page -> Rust -> echo processed by the terminal | 259 | 1.90 | 2.80 | 3.70 | 4.40 |

Real key presses: not asked for (lost: n/a).

