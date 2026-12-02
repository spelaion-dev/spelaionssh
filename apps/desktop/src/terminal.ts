// One terminal on the page (SSH-20, ADR-005, ADR-020): xterm.js, a view of a core session. A
// session's output never goes into React state: it goes from the channel to xterm.js here.
//
// - WebGL while on screen, given up when not (a webview keeps 16 WebGL contexts), and the DOM
//   renderer when WebGL is off in the settings, cannot start, or loses its context.
// - A terminal that is not on screen goes on parsing and acknowledging, without drawing, so its
//   tab shows its latest screen at once.
// - It fits its pane, and tells the core its size in cells.
// - Every byte it sends (typed, pasted, or its answers to the program) goes to the core marked
//   with its view, and so does the focus: the core decides what reaches the program.
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { type ITheme, Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import type { SessionStateItem } from "./bindings";
import { commands } from "./bindings";
import type { Settings } from "./settings";
import { Feed, messageChannelTasks } from "./terminalFeed";
import { attachView, terminalInput } from "./terminalIpc";

const nextTask = messageChannelTasks();
const encoder = new TextEncoder();

/** The terminal's look from the theme's tokens (`--terminal-*` in `styles.css`). */
function themeFromTokens(): ITheme {
  const style = getComputedStyle(document.documentElement);
  const token = (name: string) => style.getPropertyValue(name).trim();
  return {
    background: token("--terminal-bg"),
    foreground: token("--terminal-fg"),
    cursor: token("--terminal-cursor"),
    cursorAccent: token("--terminal-bg"),
    selectionBackground: token("--terminal-selection"),
  };
}

function fontFamily(settings: Settings): string {
  const stack = getComputedStyle(document.documentElement).getPropertyValue("--font-code").trim();
  return settings.fontFamily ? `"${settings.fontFamily.replaceAll('"', "")}", ${stack}` : stack;
}

export type TerminalEvents = {
  /** The session's state, as the core sent it to this view. */
  readonly onState: (state: SessionStateItem) => void;
  /** Attaching failed: the session is not there any more. */
  readonly onGone: () => void;
  /** The program set the terminal's title (OSC 0 or 2): text from the server, as it came. */
  readonly onTitle: (title: string) => void;
};

export class TerminalController {
  private readonly term: Terminal;
  private readonly fit = new FitAddon();
  private webgl: WebglAddon | null = null;
  private readonly feed: Feed;
  private view: number | null = null;
  private visible = false;
  private renderer: Settings["renderer"];
  private readonly resizeObserver: ResizeObserver;
  private readonly themeObserver: MutationObserver;
  private lastSize = { cols: 0, rows: 0 };
  private disposed = false;

  constructor(
    private readonly host: HTMLElement,
    private readonly session: number,
    settings: Settings,
    private readonly events: TerminalEvents,
  ) {
    this.renderer = settings.renderer;
    this.term = new Terminal({
      allowProposedApi: false,
      fontFamily: fontFamily(settings),
      fontSize: settings.fontSize,
      scrollback: settings.scrollback,
      cursorStyle: settings.cursorShape,
      cursorBlink: settings.cursorBlink,
      theme: themeFromTokens(),
    });
    this.term.loadAddon(this.fit);
    this.term.open(host);
    this.feed = new Feed({
      write: (bytes, drawn) => this.term.write(bytes, drawn),
      nextTask,
      acknowledge: (offset) => (this.view === null ? Promise.resolve() : commands.acknowledgeView(this.view, offset)),
    });
    this.term.onData((data) => this.send(encoder.encode(data)));
    this.term.onBinary((data) => this.send(Uint8Array.from(data, (c) => c.charCodeAt(0))));
    this.term.onTitleChange((title) => this.events.onTitle(title));
    this.term.textarea?.addEventListener("focus", () => {
      if (this.view !== null) void commands.focusView(this.view);
    });
    this.resizeObserver = new ResizeObserver(() => this.refit());
    this.resizeObserver.observe(host);
    this.themeObserver = new MutationObserver(() => {
      this.term.options.theme = themeFromTokens();
    });
    this.themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    void this.attach();
  }

  private async attach(): Promise<void> {
    const result = await attachView(
      this.session,
      (batch) => this.feed.push(batch),
      (state) => this.events.onState(state),
    );
    if (this.disposed) {
      if (result.status === "ok") void commands.detachView(result.view);
      return;
    }
    if (result.status === "error") {
      this.events.onGone();
      return;
    }
    this.view = result.view;
    this.lastSize = { cols: 0, rows: 0 };
    this.refit();
    if (this.visible) void commands.focusView(this.view);
  }

  private send(bytes: Uint8Array): void {
    if (this.view !== null && bytes.length > 0) void terminalInput(this.session, this.view, bytes);
  }

  /** Fits the pane, and tells the core when the size in cells changed. Only on screen: a hidden
   *  pane has no size. */
  private refit(): void {
    if (!this.visible || this.host.clientWidth === 0 || this.host.clientHeight === 0) return;
    this.fit.fit();
    const size = { cols: this.term.cols, rows: this.term.rows };
    if (this.view !== null && (size.cols !== this.lastSize.cols || size.rows !== this.lastSize.rows)) {
      this.lastSize = size;
      void commands.resizeView(this.view, size);
    }
  }

  /** On screen or not. On screen it holds WebGL (when allowed), fits and takes the focus. */
  setVisible(visible: boolean): void {
    this.visible = visible;
    if (visible) {
      this.useWebgl(this.renderer === "webgl");
      this.refit();
      this.term.focus();
    } else {
      this.useWebgl(false);
    }
  }

  private useWebgl(wanted: boolean): void {
    if (!wanted) {
      this.webgl?.dispose();
      this.webgl = null;
      return;
    }
    if (this.webgl !== null) return;
    try {
      const addon = new WebglAddon();
      addon.onContextLoss(() => {
        // The DOM renderer takes over; WebGL is tried again the next time it comes on screen.
        addon.dispose();
        if (this.webgl === addon) this.webgl = null;
      });
      this.term.loadAddon(addon);
      this.webgl = addon;
    } catch {
      // No WebGL here: the DOM renderer draws.
      this.webgl = null;
    }
  }

  /** The renderer that draws now, for the page's own checks. */
  get drawingWith(): "webgl" | "dom" {
    return this.webgl === null ? "dom" : "webgl";
  }

  /** The settings changed: the new font, cursor, scrollback and renderer apply at once. */
  applySettings(settings: Settings): void {
    this.term.options.fontFamily = fontFamily(settings);
    this.term.options.fontSize = settings.fontSize;
    this.term.options.scrollback = settings.scrollback;
    this.term.options.cursorStyle = settings.cursorShape;
    this.term.options.cursorBlink = settings.cursorBlink;
    this.renderer = settings.renderer;
    if (this.visible) this.useWebgl(this.renderer === "webgl");
    this.refit();
  }

  focus(): void {
    this.term.focus();
  }

  /** Detaches the view and frees the terminal. The session goes on. */
  dispose(): void {
    this.disposed = true;
    this.feed.stop();
    this.resizeObserver.disconnect();
    this.themeObserver.disconnect();
    if (this.view !== null) void commands.detachView(this.view);
    this.webgl?.dispose();
    this.term.dispose();
  }
}
