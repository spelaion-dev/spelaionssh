# Spike: a live session moved between windows

Phase 0, experiment 3 (SSH-3). **Throwaway code**: it exists to put figures in ADR-004, not
to be built upon. It is its own Cargo workspace and its own npm package, outside the
repository's. It starts from the terminal spike (`spikes/terminal`, SSH-1): the same Tauri 2
and xterm.js with WebGL, raw bytes over a `tauri::ipc::Channel`, the same memory readings.

The session is an actor in Rust (`src-tauri/src/session.rs`) that owns one SSH connection
(russh, a PTY) and knows nothing about windows. Every window loads the same page, a view: an
xterm.js terminal that attaches to the session, receives a rebuilt screen and then the live
stream, and detaches. The session keeps two things for a view that attaches late:

- a ring of the last 1 MiB of output (`--ring-bytes`), which it can replay as it was;
- its own copy of the screen, kept by a terminal emulator without a window (the `vt100`
  crate), which it can write out as the escape codes that draw that screen.

Four ways of rebuilding a view's screen are compared:

| Way | What the new view receives before the live stream |
|---|---|
| `replay` | The ring, as it was. What ADR-004 says. |
| `replay-redraw` | The ring; then the PTY is made one row shorter and back, so a full-screen program draws itself again. |
| `snapshot` | The core's copy of the screen as escape codes (plus the switch to the alternate screen when the program is on it). No history. |
| `replay-snapshot` | The ring (for the history), attributes reset, then the core's copy of the screen on top. |

## Measure

Needs Rust (stable), Node 22 or later, Docker, and on Linux the WebKitGTK 4.1 development
packages.

```sh
cd spikes/windows
node scripts/measure.mjs --label <name> --note "what else the machine is doing"
```

It builds in release mode, builds and starts the SSH server of `ssh-server/` (Alpine with
OpenSSH, vim and htop; published on 127.0.0.1:2223 only, removed when done), runs `launch`
ten times and `move` three times, each in a fresh process, and writes `results/<name>.json`
(every figure) and `results/<name>.md` (the summary). Windows open and close by themselves
for about fifteen minutes; nothing is typed into them from outside, so the machine can be
used meanwhile, but timing is only meaningful on a quiet machine. Set `CARGO_TARGET_DIR` to
build elsewhere.

Options are listed at the top of `scripts/measure.mjs`. The useful ones: `--only launch` or
`--only move`, `--launch-runs n`, `--move-runs n`, `--env KEY=VALUE`, and
`--ssh-host`/`--ssh-port` for an SSH server already running (user and password `spike`, with
vim and htop) instead of the container.

The test environment of `testing/docker` is not used: its target has neither vim nor htop,
and adding them for a throwaway experiment would change what every test runs against.

### On a real Linux machine

This is the run that decides ADR-004 for Linux: WSL draws through WSLg's virtual GPU and
remote display.

```sh
# Arch: sudo pacman -S --needed base-devel webkit2gtk-4.1 nodejs npm docker rustup
# Debian or Ubuntu: sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev
cd spikes/windows
node scripts/measure.mjs --label linux --note "Hyprland on Wayland; nothing else open"
```

Then commit `results/linux.json` and `results/linux.md` (or attach them to the follow-up
item). Notes:

- Nothing is typed with real key presses here (the input goes to the session through the
  core), so the `GDK_BACKEND=x11` workaround the terminal spike needed for Hyprland does not
  apply: the run uses the session's own backend. To see XWayland as well:
  `--label linux-x11 --env GDK_BACKEND=x11`.
- A tiling compositor sizes the windows itself. The terminals have a fixed size (120x40), so
  the comparison does not depend on the window's size; a window smaller than the terminal
  only hides part of it.
- If the window is blank or WebGL is reported missing:
  `--label linux-nodmabuf --env WEBKIT_DISABLE_DMABUF_RENDERER=1`. A run that only works
  with it is a finding, not a fix.
- Docker must run without `sudo` (the user in the `docker` group), or start the server
  yourself and pass `--ssh-port`.

### On macOS

There is no Mac to measure on (ADR-016). `.github/workflows/spike-windows.yml` runs the same
script on a GitHub runner when started by hand (Actions, "Spike - session moved between
windows", Run workflow). GitHub only offers a manual workflow once its file is on the default
branch, so it waits for `dev` to reach `main`. What a runner cannot show is what
`spikes/terminal/README.md` lists: no real GPU or display, timing that cannot be trusted, and
only resident memory (WKWebView's processes are matched by name, not as children of the
app). GitHub's macOS runners have no Docker, so there the session runs on the runner's own
`sshd`, started on 127.0.0.1:2223 with a key made for the run (`--ssh-user`, `--ssh-key`),
with macOS's own vim and htop from Homebrew. The workflow has never run: GitHub offers it
only once it is on `main`. The follow-up item is SSH-141.

### By hand

```sh
docker build -t spelaionssh-spike-windows-sshd ssh-server
docker run -d --rm --name spelaionssh-spike-windows-sshd -p 127.0.0.1:2223:22 spelaionssh-spike-windows-sshd
npm ci && npm run build && cargo run --release --manifest-path src-tauri/Cargo.toml -- --strategy replay
```

A window opens on a shell of the container. F2 moves the session to a new window and closes
the old one; `--strategy` chooses how the new window's screen is rebuilt.

## Scenarios

| Name | What it measures |
|---|---|
| `launch` | From spawning the process to the first window being usable (an xterm.js terminal open, two frames drawn), no session. Memory of that window after it settles; then four more windows one at a time, how long each takes to be usable and what each adds; then the four close and memory is read again. |
| `move` | One SSH connection. A first window (`w1`) watches the session from the start and is the reference. The session moves between two other windows, once in each of the four ways, for each case: a shell with 300 lines of history, vim with unsaved text, htop just started, and htop after the ring has wrapped (more than 1 MiB of output since htop started). After each move the moved view is compared with the reference at the same offset of the stream. At the end `w1` detaches and closes, and the session is shown to go on. |

## How it is measured

- **No reconnect.** The app counts every TCP connection it opens to an SSH server. Before the
  moves and after them (with the first window closed) the shell prints its own pid,
  `$SSH_CONNECTION` (the connection as the server sees it, including the client's port) and
  how many SSH sessions of the user the server has (`ps`). vim's unsaved text is checked on
  the last view, and more text typed there after the moves appears.
- **The screen.** Each view reports its 40 rows as text, a signature of each row's colors and
  attributes, the cursor and the active buffer (normal or alternate), plus how many lines of
  history it has and a hash of them, with the offset of the stream it has drawn up to. Two
  views are compared only at the same offset.
- **What the terminals answer.** Nobody types into a view during `move`: the scenario types
  through the core. So every input a view sends is its terminal answering a query (cursor
  position, device attributes, colors, modes) or reporting focus. The session records each
  one with its view, whether that view was the owner (the one attached last) and whether it
  came while the view was drawing its rebuilt screen. By default only the owner's input,
  and nothing sent while drawing a rebuilt screen, reaches the program;
  `--view-answers all` lets everything through, as a naive implementation would
  (`results/windows-naive-answers.*` is that run: vim loses what was typed into it).
- **Memory** is read by the app over its own process and every process of the webview, as in
  the terminal spike: `rss` (resident, shared pages counted once per process), `private` (the
  private working set on Windows, PSS on Linux) and `exclusive` (the commit charge on
  Windows, USS on Linux). Each figure is the median of five readings after the window has
  settled for 3 s. On macOS only `rss`.
- **Launch** is timed by the script, from spawning the process to the app printing that the
  first window is usable, and by the app from the first line of `main`.

## Results

`results/` holds the runs behind the figures in ADR-004: one `.json` and one `.md` per
system (`windows`, `linux-wsl`), and `windows-naive-answers` with every view's answers let
through.
