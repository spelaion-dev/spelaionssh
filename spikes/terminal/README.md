# Spike: the terminal in the three webviews

Phase 0, experiment 1 (SSH-1). **Throwaway code**: it exists to put figures in ADR-002 and
ADR-005, not to be built upon. It is its own Cargo workspace and its own npm package, outside
the repository's.

A Tauri 2 window whose page runs xterm.js with its WebGL renderer (DOM renderer when WebGL is
missing or its context is lost). Rust feeds it raw bytes over a `tauri::ipc::Channel`
(`InvokeResponseBody::Raw`, never JSON or base64); the page acknowledges each batch once
xterm.js has processed it, and past a high-water mark Rust stops reading its source until
the page catches up. Typed bytes go to Rust as a raw request body.

## Measure

Needs Rust (stable), Node 22 or later, and on Linux the WebKitGTK 4.1 development packages.

```sh
cd spikes/terminal
node scripts/measure.mjs --label <name>
```

It builds in release mode, runs each scenario in a fresh process (a window opens and closes
about thirty times; the whole suite takes around ten minutes) and writes
`results/<name>.json` (every figure) and `results/<name>.md` (the summary). Leave the machine
alone meanwhile: the real key presses go to whatever window is in front, and the probe stops
if that is not the spike's window. It moves the mouse once to click on its own window.

Options are listed at the top of `scripts/measure.mjs`. The useful ones: `--only a,b` to run
some scenarios, `--no-os-keys` to skip the real key presses, `--env KEY=VALUE` to set a
variable for the app.

### On a real Linux machine

This is the run that decides ADR-002 and ADR-005 for Linux: WSL measures WebKitGTK through
WSLg's virtual GPU and remote display, which is not what a Linux desktop does.

```sh
# Debian or Ubuntu; other distributions have the same packages under other names.
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev

cd spikes/terminal
node scripts/measure.mjs --label linux
```

Then send back `results/linux.json` and `results/linux.md` (commit them, or attach them to
SSH-1). Things worth a second run, each with its own label:

- On Wayland the real key presses are injected through X11, so the latency scenarios run
  with `GDK_BACKEND=x11` and the rest with the session's own backend. To see everything
  under X11: `--label linux-x11 --env GDK_BACKEND=x11`.
- If the window is blank or WebGL is reported missing, WebKitGTK's DMA-BUF renderer is the
  usual cause on NVIDIA's driver: `--label linux-nodmabuf --env WEBKIT_DISABLE_DMABUF_RENDERER=1`.
  A run that only works with that variable set is a finding, not a fix.
- With a second GPU or another driver, one run per driver.

### On macOS

There is no Mac to measure on (ADR-016). `.github/workflows/spike-terminal.yml` runs the same
script on a GitHub runner when started by hand (Actions, "Spike - terminal in the webviews",
Run workflow), and keeps the result files as an artifact and in the run's summary. What a
runner **cannot** show:

- **A real GPU and a real display.** The runner is a virtual machine with a paravirtual GPU
  and a virtual display at a device pixel ratio of 1. WebGL may be missing or drawn in
  software; frame pacing means nothing; a Retina display draws four times the pixels.
- **Real key presses.** Injecting keys needs the Accessibility permission, which a runner
  does not grant. The latency a key adds is then only measured from the page (an IPC round
  trip), not from the press.
- **Timing one can trust.** Three or four shared virtual cores: throughput and latency there
  are a floor for "works at all", not a figure for a Mac.
- **Private memory.** Only resident memory is read, and WKWebView's processes are matched by
  name because they are not children of the app.
- **Anything a person would notice**: font rendering, scrolling with a trackpad, resizing,
  an input method, the window losing or taking focus.

## Scenarios

| Name | What it measures |
|---|---|
| `flood-webgl-plain`, `-color`, `flood-dom-plain`, `-color` | Time and peak memory to show 100 MB (plain ASCII lines; lines with colors and text outside ASCII; both again with the DOM renderer). Meanwhile: gaps between frames, how late a 10 ms timer fires, how long the native event loop takes to answer, and the echo time of a second session in the same window. Checks that the last line arrived. |
| `flood-channel-only` | The same bytes over the channel with no terminal: what the channel alone can carry. |
| `flood-webgl-plain-whole-batches` | Batches given to xterm.js whole instead of in 32 KiB slices. |
| `flood-webgl-plain-one-batch-per-frame` | ADR-005's batching taken literally: never two batches in one frame. |
| `latency-idle` | From a real key press (injected into the system's input queue) to its byte in the Rust command that would hand it to the network; and the same path measured from the page. |
| `latency-during-flood`, `-whole-batches`, `-channel-only-flood` | The same while another session of the window floods. |
| `latency-during-flood-typing-ceiling`, `latency-during-channel-only-flood-typing-ceiling`, `-typing-ceiling-64k`, `-32k` | The same, with the flooding session held to one batch of at most 128 KiB (64, 32) per frame for 250 ms after each key typed into another session (SSH-112; `SPIKE_TYPING_CEILING` and `SPIKE_TYPING_WINDOW_MS` set it by hand). What the app does since. |
| `sessions-scrollback-N` | Memory of the window with no terminal, with one session and with 20, each with a full scrollback of N lines at 120x40. 19 of the 20 are hidden, as tabs. |
| `webgl-max` | How many terminals keep a WebGL context when 20 draw at once. |
| `flood-ssh`, `latency-ssh` (with `--ssh`) | The flood from `cat` of a 100 MB file in a real SSH shell (russh, a PTY) against the container in `ssh-server/`, and typing into that shell, where the echo is the server's. Needs Docker; the script builds the image, publishes it on 127.0.0.1 only and removes the container when done. |

Run by hand, with no scenario, the app is a terminal that echoes what is typed; F9 floods it:

```sh
npm run build && cargo run --release --manifest-path src-tauri/Cargo.toml
```

## How it is measured

- **Memory** is read by the app itself every 200 ms, over its own process and every process
  of the webview. `rss` adds up resident memory (shared pages counted once per process: an
  upper bound). `private` is the private working set on Windows (Task Manager's figure) and
  the proportional set size on Linux; it is not read on macOS.
- **Real key presses** are injected by the app (`enigo`) and timed in the app, from just
  before the press to the first line of the `input` command: one clock, no page timers. The
  figure includes the system and the webview delivering the key, so it is an upper bound of
  what the app adds.
- **"The byte is ready for the network"** is the Rust command receiving it. Encrypting it and
  writing it to a socket is not in these figures.
- **A flood ends** when xterm.js has processed the last byte and two frames have been drawn.

## Results

`results/` holds the runs behind the figures in ADR-005: one `.json` and one `.md` per
system. `windows-typing-ceiling.*` and `linux-runner-typing-ceiling-1.*`, `-2.*` are SSH-112's
(the typing ceiling): Windows measured from the page only (no key injected, the machine being
in use), the Linux ones on GitHub's Ubuntu runners under Xvfb, with no GPU.
