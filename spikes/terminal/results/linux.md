# Terminal spike results: linux

- Date: 2026-12-02T16:57:32.113Z
- System: Linux (Arch Linux rolling) (linux/x86_64), kernel 7.2.14-arch1-1
- CPU: AMD Ryzen 7 4800H with Radeon Graphics, 16 threads; RAM 15 GB
- Webview: 2.54.2; Tauri 2.13.0; release build: true
- WebGL2: true; renderer: Apple GPU
- Display: device pixel ratio 1; session wayland; GDK_BACKEND wayland,x11,*; WSL no; CI no
- Input reached Rust as raw bytes: yes

`rss` adds up the resident memory of the app and of every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows and the proportional set size on Linux; it is not available on macOS.

## Flood

| Scenario | Runs | MB | Seconds (min / median / max) | MB/s | Complete | Renderer | Peak rss MB | Peak private MB | Before rss / private MB | Frame gap p50 / p99 / max ms | Gaps > 100 ms | Timer late max ms | Native loop max ms | Max unacknowledged KiB | Other session echo p50 / p99 / max ms (idle) | (during flood) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| flood-webgl-plain | 3 | 100 | 4.51 / 4.75 / 4.89 | 21.1 | true | webgl | 744 | 396 | 691 / 344 | 17.0 / 24.0 / 27.0 | 0 | 15.0 | 2.2 | 1280 | 2.0 / 3.0 / 3.0 | 2.0 / 17.0 / 17.0 |
| flood-webgl-color | 3 | 100 | 6.52 / 6.71 / 6.82 | 14.9 | true | webgl | 750 | 403 | 688 / 341 | 17.0 / 33.0 / 82.0 | 0 | 70.0 | 2.4 | 1280 | 2.0 / 3.0 / 3.0 | 2.0 / 24.0 / 40.0 |
| flood-dom-plain | 3 | 100 | 9.48 / 9.55 / 9.68 | 10.5 | true | dom | 785 | 439 | 667 / 322 | 17.0 / 26.0 / 31.0 | 0 | 18.0 | 2.1 | 1280 | 2.0 / 4.0 / 4.0 | 2.0 / 15.0 / 15.0 |
| flood-dom-color | 3 | 100 | 16.84 / 17.06 / 17.48 | 5.9 | true | dom | 820 | 474 | 671 / 325 | 17.0 / 29.0 / 79.0 | 0 | 53.0 | 2.8 | 1280 | 2.0 / 4.0 / 4.0 | 2.0 / 21.0 / 24.0 |
| flood-channel-only | 3 | 100 | 0.72 / 0.74 / 0.76 | 135.0 | true | none | 786 | 439 | 690 / 343 | 17.0 / 22.0 / 22.0 | 0 | 4.0 | 1.1 | 1280 | 2.0 / 4.0 / 4.0 | 2.0 / 11.0 / 11.0 |
| flood-webgl-plain-whole-batches | 1 | 100 | 2.89 / 2.89 / 2.89 | 34.6 | true | webgl | 745 | 398 | 688 / 342 | 19.0 / 35.0 / 50.0 | 0 | 23.0 | 2.1 | 1280 | 2.0 / 4.0 / 4.0 | 5.0 / 26.0 / 26.0 |
| flood-webgl-plain-one-batch-per-frame | 1 | 100 | 4.84 / 4.84 / 4.84 | 20.6 | true | webgl | 740 | 393 | 691 / 343 | 17.0 / 39.0 / 40.0 | 0 | 7.0 | 1.7 | 3040 | 2.0 / 4.0 / 4.0 | 2.0 / 15.0 / 15.0 |
| flood-ssh | 3 | 101 | 4.57 / 4.68 / 4.88 | 21.6 | true | webgl | 751 | 404 | 694 / 346 | 17.0 / 28.0 / 37.0 | 0 | 23.0 | 2.4 | 1280 | 2.0 / 4.0 / 4.0 | 2.0 / 16.0 / 16.0 |

## Typing latency: latency-idle (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 299 | 2.00 | 2.00 | 2.00 | 3.00 |
| Page -> Rust -> echo processed by the terminal | 299 | 2.00 | 2.00 | 3.00 | 4.00 |

Real key presses: no injected key reached the page (lost: 5).

## Typing latency: latency-during-flood (another session in the window showing 22.4 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 281 | 2.00 | 4.00 | 7.00 | 10.00 |
| Page -> Rust -> echo processed by the terminal | 281 | 2.00 | 5.00 | 8.00 | 10.00 |

Real key presses: no injected key reached the page (lost: 5).

## Typing latency: latency-during-flood-whole-batches (another session in the window showing 37.4 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 253 | 3.00 | 12.00 | 16.00 | 24.00 |
| Page -> Rust -> echo processed by the terminal | 253 | 4.00 | 11.00 | 17.00 | 25.00 |

Real key presses: no injected key reached the page (lost: 5).

## Typing latency: latency-during-channel-only-flood (another session in the window receiving and dropping 148.3 MB/s)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 293 | 1.00 | 4.00 | 9.00 | 10.00 |
| Page -> Rust -> echo processed by the terminal | 293 | 2.00 | 4.00 | 9.00 | 10.00 |

Real key presses: no injected key reached the page (lost: 5).

## Typing latency: latency-ssh (nothing else running)

| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |
|---|---|---|---|---|---|
| Real key press -> byte in the Rust command (one way, includes the system delivering the key) | 0 | n/a | n/a | n/a | n/a |
| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page's clock | | | | |
| Page -> Rust command -> back (IPC round trip) | 289 | 1.00 | 2.00 | 2.00 | 4.00 |
| Page -> Rust -> echo processed by the terminal | 289 | 2.00 | 3.00 | 3.00 | 5.00 |

Real key presses: no injected key reached the page (lost: 5).

## Memory with many sessions

| Sessions | Scrollback | Size | Buffers full | Window, no terminal (rss / private MB) | One session | All sessions | All, later | First session costs | Each extra session costs (rss / private MB) |
|---|---|---|---|---|---|---|---|---|---|
| 20 | 1000 | 120x40 | true | 639 / 305 | 698 / 351 | 766 / 418 | 758 / 410 | 59.4 / 46.4 | 3.1 / 3.1 |
| 20 | 2000 | 120x40 | true | 637 / 303 | 714 / 367 | 799 / 452 | 792 / 445 | 77.7 / 64.7 | 4.1 / 4.1 |
| 20 | 5000 | 120x40 | true | 639 / 305 | 724 / 377 | 923 / 576 | 918 / 571 | 84.6 / 71.6 | 10.2 / 10.2 |
| 20 | 10000 | 120x40 | true | 638 / 304 | 737 / 390 | 1151 / 804 | 1145 / 798 | 99.1 / 86.1 | 21.5 / 21.5 |

## WebGL

Of 20 terminals drawing at once, 20 started with WebGL and 16 still had it after a few seconds (4 contexts lost).

