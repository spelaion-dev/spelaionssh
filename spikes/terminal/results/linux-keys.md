# Terminal spike results: linux-keys

- Date: 2026-12-02T17:01:49.486Z
- System: Linux (Arch Linux rolling) (linux/x86_64), kernel 7.2.14-arch1-1
- CPU: AMD Ryzen 7 4800H with Radeon Graphics, 16 threads; RAM 15 GB
- Webview: 2.54.2; Tauri 2.13.0; release build: true
- WebGL2: true; renderer: Apple GPU
- Display: device pixel ratio 1; session wayland; GDK_BACKEND x11; WSL no; CI no
- Input reached Rust as raw bytes: yes

`rss` adds up the resident memory of the app and of every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows and the proportional set size on Linux; it is not available on macOS.

## Typing latency: latency-idle (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 1.48 | 1.88 | 3.07 | 3.23 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 293 | 2.00 | 2.00 | 2.00 | 3.00 |
| Page -> Rust -> echo processed by the terminal | 293 | 2.00 | 3.00 | 3.00 | 4.00 |

## Typing latency: latency-during-flood (another session in the window showing 19.7 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 1.41 | 5.88 | 9.88 | 12.53 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 285 | 2.00 | 6.00 | 9.00 | 12.00 |
| Page -> Rust -> echo processed by the terminal | 285 | 2.00 | 7.00 | 9.00 | 12.00 |

## Typing latency: latency-during-flood-whole-batches (another session in the window showing 32.9 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 6.17 | 14.94 | 18.14 | 18.88 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 248 | 4.00 | 16.00 | 20.00 | 26.00 |
| Page -> Rust -> echo processed by the terminal | 248 | 5.00 | 19.00 | 24.00 | 27.00 |

## Typing latency: latency-during-channel-only-flood (another session in the window receiving and dropping 143.5 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 1.14 | 4.67 | 7.73 | 8.95 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 291 | 1.00 | 3.00 | 9.00 | 10.00 |
| Page -> Rust -> echo processed by the terminal | 291 | 1.00 | 3.00 | 9.00 | 10.00 |

## Typing latency: latency-ssh (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 1.50 | 1.94 | 2.49 | 6.45 |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 293 | 1.00 | 2.00 | 2.00 | 3.00 |
| Page -> Rust -> echo processed by the terminal | 293 | 2.00 | 3.00 | 3.00 | 3.00 |

