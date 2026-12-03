# PERF-5 and PERF-6 in the app: windows, with the flood in batches (SSH-161)

- Date: 2026-12-03T04:24:10.534Z
- System: Windows 11 Pro (10.0.26300, win32/x64)
- CPU: AMD Ryzen 9 5900X 12-Core Processor, 24 threads; RAM 32 GB; GPU: NVIDIA GeForce RTX 3080 Ti
- Webview: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36 Edg/158.0.0.0; device pixel ratio 1
- Renderer: the settings default (WebGL while on screen)
- Before the run: CPU 39.0 % busy; 2 build processes (cargo, rustc, node, link, cl); 43 containers running; the other agent sessions paused for it (one `gh` watch left); in the background Docker Desktop, NVIDIA Broadcast, NZXT CAM, Voicemod and Battle.net, as for `windows.md`
- Flood: 100 MB of plain lines, `cat` on testing/docker's target over SSH

## Typing latency (real key press -> its bytes in `terminal_input`)

| Run | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Idle: nothing else in the window (PERF-5) | 200 | 2.80 | 3.83 | 11.73 | 149.36 |
| Another session of the window flooding, in a tab behind (PERF-6) | 200 | 4.38 | 8.54 | 13.75 | 18.66 |

Lost keys: idle 0, during the flood 0. The flood was still running at the end of the keys: true.

## Flood on screen (PERF-6)

| Run | Seconds | MB/s | Frame gap p50 / p99 / max ms | Gaps > 100 ms |
|---|---|---|---|---|
| 1 | 4.29 | 23.3 | 6.1 / 6.3 / 12.3 | 0 |
| 2 | 4.07 | 24.6 | 6.1 / 6.3 / 18.2 | 0 |
| 3 | 4.29 | 23.3 | 6.1 / 6.3 / 6.5 | 0 |

Frame gaps while typing during the flood (the typing session on screen): p50 / p99 / max 6.1 / 6.3 / 12.4 ms, 0 over 100 ms.

## Against `windows.md` (the same machine and harness, before SSH-161)

| | Before | After |
|---|---|---|
| 100 MB on screen | 26.07–27.81 s, 3.6–3.8 MB/s | 4.07–4.29 s, 23.3–24.6 MB/s |
| Longest frame gap with the flood on screen (PERF-6: never 100 ms) | 67.0 / 103.6 / 97.5 ms | 12.3 / 18.2 / 6.5 ms |
| Key during another session's flood, p95 (PERF-6: < 20 ms) | 10.38 ms | 8.54 ms |
| Idle key, p50 / p95 / p99 (PERF-5) | 3.01 / 4.45 / 17.72 ms | 2.80 / 3.83 / 11.73 ms |

The cause: the session sent its output to the views one SSH packet at a time (about 2.2 KB on average, 47,711 batches per 100 MB measured in the core), each a message over the app's channel and an acknowledgement back. It now sends whatever the server has already sent with each read, up to a batch (256 KiB). The rest of the gap to phase 0's spike (~29 MB/s) was not looked into: the spike's flood did not come over SSH.
