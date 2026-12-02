# Desktop and terminal

`apps/desktop`: the Tauri app and the React page (ADR-002, ADR-005). Views over the core: it
translates calls and events, and decides nothing.

## State
`apps/desktop/src-tauri` is an empty crate. The app's shell arrives with SSH-18, the generated
bindings with SSH-19, the terminal view with SSH-20, the prompts with SSH-22, tabs with
SSH-23, the smoke test with SSH-26.

## Rules
- A Tauri command is an adapter: it calls the core and returns. No rule about host keys,
  trust, secrets or agents lives in a command or in the page.
- Types that cross from Rust are generated, never written by hand, and the build fails when
  the generated file is stale.
- A session's output never goes into React state. It goes from the core to the terminal over
  a Tauri channel, as raw bytes: never JSON text, never base64.
- A prompt belongs to the window that asked: the `Interaction` it gives the core is its own.
- The interface follows SpelaionDB's `docs/ui-guidelines.md`, adapted here with the shell: its
  tokens in both themes, one blue accent, state written as text and never shown by color
  alone. The brand's lamp amber is the terminal's cursor and nothing else.
- Every text has a key in English and Spanish.
- A Content Security Policy as strict as SpelaionDB's: Tauri's IPC origin, and inline styles
  for xterm.js.

## What phase 0 found (ADR-005's and ADR-002's evidence)
- **The limit is xterm.js, not the path from Rust.** The channel carries 60 to 100 MB/s.
  Messages under 1,024 bytes cross as a JavaScript array, not a raw buffer: it is not a
  problem, and not something to rely on either way.
- **Backpressure as decided holds**: 256 KiB batches and a 1 MiB high-water mark kept at most
  1.25 MiB sent and not drawn. The view acknowledges what it has drawn, not what it received.
- **Hand xterm.js its input in slices of about 32 KiB, one per task**, so the page answers
  between them.
- **A webview keeps 16 WebGL contexts.** Only terminals on screen hold one; the rest give it
  up, and the fallback to the DOM renderer must always work.
- **WebGL being available does not mean it is fast.** In WSL, drawn in software, colored
  output stalled the page for up to 0.45 s and the DOM renderer was three times faster. On a
  Linux laptop with a real GPU WebGL was two to two and a half times faster than the DOM
  renderer. The page cannot tell by asking (WebKitGTK names every renderer "Apple GPU"), so
  WebGL is the default and the renderer is also a setting.
- **One window, one transport.** While one session floods, a key typed into another session
  of the same window takes 6 to 14 ms at p95. It comes from the IPC every session of a
  window shares, not from the emulator, and it is not solved (SSH-112).
- **Memory grows with scrollback lines times columns**: xterm.js keeps every row at full
  width.
- Measured on Windows, in WSL and on one real Linux laptop (Wayland, integrated GPU).
  macOS, NVIDIA on Linux, an X11 session and native Wayland key presses are not measured
  (SSH-113).

## Tests
The page's logic that can be tested without a window is tested with `node --test`. What needs
the window is the smoke test, driving the built app (WebView2 over CDP on Windows, WebDriver
on Linux). On macOS nothing is tried by hand: say so in the pull request.
