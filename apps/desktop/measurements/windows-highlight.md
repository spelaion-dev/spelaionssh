# PERF-5 and PERF-6 with the highlighting rules on (TERM-14)

- Date: 2026-12-22. Windows 11 Pro, AMD Ryzen 9 5900X, 32 GB, NVIDIA GeForce RTX 3080 Ti, a
  165 Hz screen, WebGL.
- `scripts/measure.mjs --sessions 0 --highlight on|off`: 100 MB of a log's lines, each its own,
  with four matches in each (words and a pattern) and five rules on, `cat` over SSH from
  testing/docker's target.
- Other sessions were using the machine: 32 to 93 % busy before the runs, said for each.

## Flood on screen (PERF-6: never 100 ms without drawing)

The code as merged, in a release build without link-time optimization; the same build with the
rules on and off.

| Run | Rules | MB/s | Longest frame gap, ms |
|---|---|---|---|
| Alternating in one window, four of each | off | 22.1, 20.9, 22.3, 23.4 | 24.4 |
| | on | 15.0, 14.3, 14.2, 14.9 | 24.4 |
| Apart, three of each (48 % and 65 % busy) | off | 19.8, 20.0, 20.9 | 18.5 |
| | on | 13.7, 13.1, 13.4 | 24.5 |

A flood takes about half as long again with the rules on, and the window draws all along.

## Typing latency (real key press to its bytes in `terminal_input`)

| Run | Rules | Looks take at most | Keys | p50 | p95 | p99 |
|---|---|---|---|---|---|---|
| Idle (PERF-5), 37 % busy | off | - | 200 | 2.78 | 4.30 | 10.58 |
| Idle, 43 % busy | on | a fifth of the time | 200 | 2.87 | 4.04 | 8.29 |
| During a flood in a tab behind (PERF-6), 83 % busy | off | - | 200 | 5.85 | 13.07 | 16.44 |
| During a flood, 93 % busy | on | 4 ms of every frame | 200 | 4.30 | 11.63 | 15.56 |

**Not measured whole on the code as merged**: the window kept losing the keyboard's focus to
someone using the computer, and those runs stopped after 8 to 19 keys. The two runs with the
rules on are of earlier versions, which looked for matches more often than the merged one (a
twentieth of the time at most).

**The code as it is now is measured by the release workflow** (`.github/workflows/release.yml`,
its `measure` job), with every key pressed, on every release and on every pull request that
rehearses one: the same two runs, rules off and on, on a Linux runner that draws in software.
Its figures compare with each other, not with the ones here. They are:

- under the table of "Performance budgets", in the run's summary and in the release's notes;
- whole, in the run's artifact `measurements-Linux`: `linux-runner-highlight-off.md` and
  `linux-runner-highlight-on.md`, with the `.json` of each.

## What it found

Looking for matches in every frame, for 4 ms, left a flood 2.8 MB/s of 13: the screen draws
every 6 ms, and xterm.js spends more on the marks (an element each, two searches for each cell
drawn, a listener for each line the scrollback drops) than the matcher on finding them. So
`highlighter.ts` rests after each look for 19 times what it took.
