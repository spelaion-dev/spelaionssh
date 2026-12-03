# PERF-5 and PERF-6 in the app: windows

> Measured before SSH-161, which found the flood's low rate (one batch per SSH packet) and fixed it: with the fix, 100 MB on screen took 4.07–4.29 s (23.3–24.6 MB/s) and the longest frame gap was 18.2 ms, so PERF-6 is met. Those figures are in `windows-batched.md`; this file keeps the run as it was.

- Date: 2026-12-03T03:12:32.412Z
- System: Windows 11 Pro (10.0.26300, win32/x64)
- CPU: AMD Ryzen 9 5900X 12-Core Processor, 24 threads; RAM 32 GB; GPU: NVIDIA GeForce RTX 3080 Ti
- Webview: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36 Edg/158.0.0.0; device pixel ratio 1
- Renderer: the settings default (WebGL while on screen)
- Before the run: no cargo, rustc, linker, vite or node process of another session (the other sessions paused for it); per-process CPU under 10 %, Windows' overall load reading 45–55 % (most likely the Docker/WSL VM, with two idle testing/docker projects besides the one measured against); in the background Docker Desktop, NVIDIA Broadcast, NZXT CAM, Voicemod and Battle.net. (The script's own CPU reading said 0.0 % here: it read a counter whose name Windows translates, and is fixed since.)
- Flood: 100 MB of plain lines, `cat` on testing/docker's target over SSH

## Typing latency (real key press -> its bytes in `terminal_input`)

| Run | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Idle: nothing else in the window (PERF-5) | 200 | 3.01 | 4.45 | 17.72 | 187.48 |
| Another session of the window flooding, in a tab behind (PERF-6) | 200 | 5.36 | 10.38 | 14.10 | 37.73 |

Lost keys: idle 0, during the flood 0. The flood was still running at the end of the keys: true.

## Flood on screen (PERF-6)

| Run | Seconds | MB/s | Frame gap p50 / p99 / max ms | Gaps > 100 ms |
|---|---|---|---|---|
| 1 | 26.37 | 3.8 | 6.1 / 10.1 / 67.0 | 0 |
| 2 | 26.07 | 3.8 | 6.1 / 12.1 / 103.6 | 1 |
| 3 | 27.81 | 3.6 | 6.1 / 12.1 / 97.5 | 0 |

Frame gaps while typing during the flood (the typing session on screen): p50 / p99 / max 6.1 / 12.2 / 48.6 ms, 0 over 100 ms.

## Against the budgets

- PERF-5 (median and 95th percentile under 5 ms, 99th under 20 ms, nothing else running): met, 3.01 / 4.45 / 17.72 ms. One press of 200 took 187 ms (the maximum, an outlier).
- PERF-6, typing in another session during the flood (95th percentile under 20 ms): met, 10.38 ms. The flooding session was in a tab behind (split panes are SSH-40), so its terminal parsed without drawing.
- PERF-6, the window never 100 ms without drawing while a session shows 100 MB: **missed once, by 3.6 ms**: a gap of 103.6 ms in the second of three runs; the longest in the others 67.0 and 97.5 ms. The budget is the owner's to keep or change; it is not changed here.
- The flood went at 3.6–3.8 MB/s, about 26 s per 100 MB, against about 29 MB/s in phase 0's spike on the same machine: a regression, found but not explained (SSH-161). The frame gaps above were measured at that low rate; at the spike's rate the page would draw about eight times more per second, so they do not show that PERF-6 holds once the rate is fixed.
