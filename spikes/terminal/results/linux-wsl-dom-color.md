# Terminal spike results: linux-wsl-dom-color

- Date: 2026-12-02T07:26:57.727Z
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
| flood-dom-color | 3 | 100 | 4.97 / 5.00 / 5.13 | 20.0 | true | dom | 635 | 489 | 541 / 395 | 46.0 / 60.0 / 74.0 | 0 | 44.0 | 7.2 | 1280 | 2.0 / 7.0 / 7.0 | 2.0 / 14.0 / 14.0 |

