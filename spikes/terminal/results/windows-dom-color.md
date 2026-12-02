# Terminal spike results: windows-dom-color

- Date: 2026-12-02T07:26:09.253Z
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
| flood-dom-color | 3 | 100 | 7.14 / 7.16 / 7.69 | 14.0 | true | dom | 490 | 207 | 360 / 85 | 6.1 / 6.3 / 42.6 | 0 | 41.2 | 3.4 | 1280 | 1.6 / 2.8 / 2.8 | 2.5 / 11.8 / 12.4 |

