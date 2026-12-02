# Terminal spike results: windows-ssh

- Date: 2026-12-02T07:10:45.379Z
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
| flood-ssh | 3 | 101 | 3.36 / 3.46 / 3.87 | 29.2 | true | webgl | 466 | 180 | 373 / 96 | 6.1 / 6.4 / 12.2 | 0 | 14.0 | 3.7 | 1280 | 1.6 / 2.7 / 2.7 | 3.0 / 12.1 / 12.1 |

## Typing latency: latency-ssh (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 200 | 2.40 | 3.22 | 10.75 | 12.48 |
| Key event in the page -> xterm.js hands the bytes over | 200 | 0.70 | 0.90 | 1.00 | 7.80 |
| Page -> Rust command -> back (IPC round trip) | 253 | 1.80 | 2.10 | 2.40 | 3.10 |
| Page -> Rust -> echo processed by the terminal | 253 | 2.80 | 3.40 | 3.80 | 4.50 |

