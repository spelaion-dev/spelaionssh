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
import type { HighlightRuleItem, ToneItem } from "./bindings";
import { tinted } from "./environment";
import { isAppKeyInTerminal } from "./keymap";
import { paneKey } from "./shortcuts";
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { type ITheme, Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import type { SessionStateItem } from "./bindings";
import { commands } from "./bindings";
import type { Settings } from "./settings";
import { asksBeforePasting, copiesOnKey, platformOf, searchesOnKey } from "./paste";
import { type Finish, FinishWatch } from "./finish";
import { Feed, messageChannelTasks } from "./terminalFeed";
import { attachView, terminalInput } from "./terminalIpc";
import { reportedDirectory } from "./terminalPath";
import { Highlighter, type ToneColors } from "./highlighter";

const nextTask = messageChannelTasks();
const encoder = new TextEncoder();
const platform = platformOf(navigator.userAgent);

/** The terminal's look from the theme's tokens (`--terminal-*` in `styles.css`), its background
 *  tinted with an environment type's tone (`--tone-*`) when there is one (SSH-131). */
function themeFromTokens(tint: ToneItem | null = null): ITheme {
  const style = getComputedStyle(document.documentElement);
  const token = (name: string) => style.getPropertyValue(name).trim();
  const background = token("--terminal-bg");
  return {
    background: tint === null ? background : tinted(background, token(`--tone-${tint}`)),
    foreground: token("--terminal-fg"),
    cursor: token("--terminal-cursor"),
    cursorAccent: token("--terminal-bg"),
    selectionBackground: token("--terminal-selection"),
  };
}

/** A scheme's colors with an environment type's tone mixed into its background (SSH-131). */
function withTint(scheme: ITheme, tint: ToneItem | null): ITheme {
  if (tint === null || scheme.background === undefined) return scheme;
  const tone = getComputedStyle(document.documentElement).getPropertyValue(`--tone-${tint}`).trim();
  return { ...scheme, background: tinted(scheme.background, tone) };
}

/** What a highlighting rule's tone is drawn in (TERM-14): a badge's colors, readable on each
 *  other in both themes whatever the terminal's scheme is. */
function toneColors(): ToneColors {
  const style = getComputedStyle(document.documentElement);
  const colors = (tone: ToneItem) => ({
    background: style.getPropertyValue(`--tone-${tone}-soft`).trim(),
    foreground: style.getPropertyValue(`--tone-${tone}-fg`).trim(),
  });
  return { neutral: colors("neutral"), green: colors("green"), blue: colors("blue"), amber: colors("amber"), red: colors("red") };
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
  /** A paste of several lines waits for the person: `paste` sends it, else nothing is sent. */
  readonly onPasteQuestion: (text: string, paste: () => void) => void;
  /** The right button, set to open the terminal's menu, was pressed here. */
  readonly onMenu: (x: number, y: number) => void;
  /** The search key (Ctrl+Shift+F, ⌘F) was pressed in this terminal (SSH-49). */
  readonly onSearch: () => void;
  /** The shell reported the directory it is in (OSC 7, SSH-58): text from the server, only
   *  ever a path for the file explorer. */
  readonly onDirectory: (directory: string) => void;
  /** What runs in the session was seen to end, once after each `setWatching(true)` (SSH-307). */
  readonly onFinished: (how: Finish) => void;
};

export class TerminalController {
  private readonly term: Terminal;
  private readonly fit = new FitAddon();
  /** Search in the scrollback (SSH-49, TERM-2). */
  private readonly search = new SearchAddon();
  private webgl: WebglAddon | null = null;
  /** Marks what the person's rules find (TERM-14). */
  private readonly highlighter: Highlighter;
  /** The rules it has, as text: the same again changes nothing. */
  private highlighted = "[]";
  private readonly feed: Feed;
  /** Whether what runs in the session ended, when the person asked to be told (SSH-307). */
  private readonly finish: FinishWatch;
  private view: number | null = null;
  private visible = false;
  private renderer: Settings["renderer"];
  private mouse: Pick<Settings, "rightButton" | "middleButton" | "selectToCopy">;
  private readonly resizeObserver: ResizeObserver;
  private readonly themeObserver: MutationObserver;
  /** The environment type's tone its background takes, if any (SSH-131). */
  private tint: ToneItem | null = null;
  /** The colors of the session's scheme; `null` for the app's own of its theme. */
  private scheme: ITheme | null = null;
  private lastSize = { cols: 0, rows: 0 };
  /** Removes every listener this terminal put on the page when it is disposed: the host
   *  element outlives it (React mounts a component twice in development). */
  private readonly listeners = new AbortController();
  private disposed = false;

  /** The settings this terminal applies itself, beside xterm.js's options (SSH-149). */
  private bell: Settings["bell"];
  private onOutput: Settings["onOutput"];

  constructor(
    private readonly host: HTMLElement,
    private readonly session: number,
    settings: Settings,
    private readonly events: TerminalEvents,
  ) {
    this.renderer = settings.renderer;
    this.bell = settings.bell;
    this.onOutput = settings.onOutput;
    this.showScrollbar(settings.scrollbar);
    this.mouse = { rightButton: settings.rightButton, middleButton: settings.middleButton, selectToCopy: settings.selectToCopy };
    this.term = new Terminal({
      // For the decorations that highlight words (TERM-14); nothing else proposed is used.
      allowProposedApi: true,
      fontFamily: fontFamily(settings),
      fontSize: settings.fontSize,
      scrollback: settings.scrollback,
      cursorStyle: settings.cursorShape,
      cursorBlink: settings.cursorBlink,
      theme: themeFromTokens(),
    });
    this.term.loadAddon(this.fit);
    this.term.loadAddon(this.search);
    // A link opens on Ctrl+click (⌘ on macOS), never on a plain click that may only select;
    // the core's side opens only http and https links (SSH-49).
    this.term.loadAddon(
      new WebLinksAddon((event, uri) => {
        if (event.ctrlKey || event.metaKey) void commands.openLink(uri);
      }),
    );
    this.term.open(host);
    this.highlighter = new Highlighter(this.term, {
      now: () => performance.now(),
      frame: (run) => {
        const frame = requestAnimationFrame(run);
        return () => cancelAnimationFrame(frame);
      },
    });
    this.highlighter.setColors(toneColors());
    this.finish = new FinishWatch({
      now: () => performance.now(),
      after: (ms, run) => {
        const timer = setTimeout(run, ms);
        return () => clearTimeout(timer);
      },
      finished: (how) => this.events.onFinished(how),
    });
    this.feed = new Feed({
      // Output that arrives while scrolled up stays where the person is, or brings the view to
      // the end, as the settings say (SSH-149).
      write: (bytes, drawn) => {
        if (!this.feed.replaying) this.finish.output();
        this.term.write(bytes, () => {
          if (this.onOutput === "end") this.term.scrollToBottom();
          drawn();
        });
      },
      nextTask,
      acknowledge: (offset) => (this.view === null ? Promise.resolve() : commands.acknowledgeView(this.view, offset)),
    });
    this.term.onData((data) => this.send(encoder.encode(data)));
    this.term.onBinary((data) => this.send(Uint8Array.from(data, (c) => c.charCodeAt(0))));
    this.term.onTitleChange((title) => this.events.onTitle(title));
    // The directory the shell reports (OSC 7, FILE-7): `true` either way, as xterm.js has no
    // handler of its own for it. A report that names no directory is left.
    this.term.parser.registerOscHandler(7, (data) => {
      const directory = reportedDirectory(data);
      if (directory !== null) this.events.onDirectory(directory);
      return true;
    });
    // The shell's marks of a command's start and end (OSC 133): text from the server, of which
    // only the kind of mark is read.
    this.term.parser.registerOscHandler(133, (data) => {
      this.finish.mark(data, this.feed.replaying);
      return true;
    });
    this.term.onBell(() => this.ring());
    this.wireClipboard();
    this.term.textarea?.addEventListener(
      "focus",
      () => {
        if (this.view !== null) void commands.focusView(this.view);
      },
      { signal: this.listeners.signal },
    );
    this.resizeObserver = new ResizeObserver(() => this.refit());
    this.resizeObserver.observe(host);
    this.themeObserver = new MutationObserver(() => {
      // A scheme of its own keeps its colors whatever the app's theme (SSH-49).
      this.applyTheme();
      this.highlighter.setColors(toneColors());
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
  /** The next match of `term` going up through the scrollback (`backwards`) or down: whether
   *  there is one. It is selected and scrolled into view. */
  find(term: string, backwards: boolean, caseSensitive: boolean): boolean {
    if (term === "") {
      this.search.clearDecorations();
      return false;
    }
    const options = { caseSensitive };
    return backwards ? this.search.findPrevious(term, options) : this.search.findNext(term, options);
  }

  /** The search is over: its selection goes, and the keys go back to the terminal. */
  endSearch(): void {
    this.search.clearDecorations();
    this.term.clearSelection();
    this.term.focus();
  }

  /** The session's color scheme (SSH-49): its colors, or `null` for the app's own of its
   *  theme. Applied at once, to what is on screen too. */
  setScheme(colors: ITheme | null): void {
    this.scheme = colors;
    this.applyTheme();
  }

  /** The highlighting rules this session uses (TERM-14), the first that matches winning. */
  setHighlight(rules: readonly HighlightRuleItem[]): void {
    const text = JSON.stringify(rules);
    if (text === this.highlighted) return;
    this.highlighted = text;
    this.highlighter.setRules(rules);
  }

  /** The scheme's colors, or the theme's, with the environment type's tint on its background. */
  private applyTheme(): void {
    const theme = this.scheme === null ? themeFromTokens(this.tint) : withTint(this.scheme, this.tint);
    this.term.options.theme = theme;
    // The room around the rows (the host's padding, and what is left under the last row when
    // the pane's height is not a whole number of rows) shows the rows' own background.
    this.host.style.backgroundColor = theme.background ?? "";
  }

  setVisible(visible: boolean, focus = true): void {
    this.visible = visible;
    if (visible) {
      this.useWebgl(this.renderer === "webgl");
      this.refit();
      this.highlighter.setVisible(true);
      // Of a split tab's panes, only the focused one takes the keys (SSH-40): one that is no
      // longer it lets them go at once, or what is typed while the pane beside it still
      // connects would go to this session (SSH-290).
      if (focus) this.term.focus();
      else this.term.blur();
    } else {
      this.highlighter.setVisible(false);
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
  /** The system's keys, the mouse's buttons and select-to-copy (SSH-24). Every paste, from the
   *  keys or the mouse, goes through `paste`: several lines wait for the person's answer. */
  private wireClipboard(): void {
    this.term.attachCustomKeyEventHandler((event) => {
      if (event.type === "keydown" && copiesOnKey(event, platform, this.term.hasSelection())) {
        event.preventDefault();
        void this.copy();
        return false;
      }
      // The split panes' keys are the window's, not the program's (SSH-40): not sent; nor a
      // command's keys that are not the shell's (SSH-47).
      if (paneKey(event) !== null) return false;
      if (event.type === "keydown" && isAppKeyInTerminal(event)) return false;
      if (event.type === "keydown" && searchesOnKey(event, platform)) {
        event.preventDefault();
        this.events.onSearch();
        return false;
      }
      return true;
    });
    // The system's paste (Ctrl+V, Ctrl+Shift+V, ⌘V, the middle button on Linux) arrives as a
    // paste event: taken before xterm.js sees it, and asked about when it holds several lines.
    this.host.addEventListener(
      "paste",
      (event) => {
        event.preventDefault();
        event.stopImmediatePropagation();
        const text = event.clipboardData?.getData("text/plain") ?? "";
        this.paste(text);
      },
      { capture: true, signal: this.listeners.signal },
    );
    this.host.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      if (this.mouse.rightButton === "paste") void this.pasteFromClipboard();
      else this.events.onMenu(event.clientX, event.clientY);
    }, { signal: this.listeners.signal });
    // The middle button pastes or does nothing, as the settings say; never the system's own
    // primary-selection paste behind their back.
    this.host.addEventListener(
      "mousedown",
      (event) => {
        if (event.button === 1) event.preventDefault();
      },
      { capture: true, signal: this.listeners.signal },
    );
    this.host.addEventListener("auxclick", (event) => {
      if (event.button !== 1) return;
      event.preventDefault();
      if (this.mouse.middleButton === "paste") void this.pasteFromClipboard();
    }, { signal: this.listeners.signal });
    this.term.onSelectionChange(() => {
      if (this.mouse.selectToCopy && this.term.hasSelection()) void this.copy();
    });
  }

  /** Sends `text` as a paste (bracketed when the program asked for it), asking first when it
   *  holds several lines. */
  paste(text: string): void {
    if (text === "") return;
    if (asksBeforePasting(text)) this.events.onPasteQuestion(text, () => this.term.paste(text));
    else this.term.paste(text);
  }

  /** Pastes the clipboard's text: the menu's Paste, and the mouse's buttons. The window has
   *  access to the clipboard (`open_main_window` in `src-tauri/src/lib.rs`): no prompt. */
  async pasteFromClipboard(): Promise<void> {
    try {
      this.paste(await navigator.clipboard.readText());
    } catch {
      // The clipboard could not be read: nothing is pasted.
    }
    this.term.focus();
  }

  /** Copies the selection, if there is one. */
  async copy(): Promise<void> {
    const text = this.term.getSelection();
    if (text === "") return;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // The clipboard could not be written: the selection stays, to try again.
    }
  }

  hasSelection(): boolean {
    return this.term.hasSelection();
  }

  /** The text selected, `""` when there is none. */
  selection(): string {
    return this.term.getSelection();
  }

  selectAll(): void {
    this.term.selectAll();
    this.term.focus();
  }

  /** Clears the screen and the scrollback on this view; the program is not told. */
  clear(): void {
    this.term.clear();
    this.term.focus();
  }

  /** Tints the background with an environment type's tone, or takes the tint away (`null`). */
  setTint(tint: ToneItem | null): void {
    if (tint === this.tint) return;
    this.tint = tint;
    this.applyTheme();
  }

  /** Tells, once, when what runs in the session ends; or no longer (SSH-307). */
  setWatching(on: boolean): void {
    this.finish.watch(on);
  }

  /** The person has this session in front of them, or not: more than `setVisible`, which does
   *  not know of a window behind another program's. */
  setInView(inView: boolean): void {
    this.finish.look(inView);
  }

  /** The program rang the bell: a flash of the terminal, a short tone, or nothing. */
  private ring(): void {
    switch (this.bell) {
      case "visual":
        // Restarted on every bell: the class is taken away first, then put back.
        this.host.classList.remove("terminal-bell");
        void this.host.offsetWidth;
        this.host.classList.add("terminal-bell");
        return;
      case "sound":
        tone();
        return;
      case "none":
        return;
      default: {
        const unknown: never = this.bell;
        return unknown;
      }
    }
  }

  /** Shows the terminal's scrollbar, or hides it: the scrollback is kept either way. */
  private showScrollbar(shown: boolean): void {
    if (shown) delete this.host.dataset.scrollbar;
    else this.host.dataset.scrollbar = "hidden";
  }

  /** The settings changed (SSH-149): every one that concerns a terminal applies at once, to the
   *  session that is open, which is never reopened. */
  applySettings(settings: Settings): void {
    this.bell = settings.bell;
    this.onOutput = settings.onOutput;
    this.showScrollbar(settings.scrollbar);
    this.mouse = { rightButton: settings.rightButton, middleButton: settings.middleButton, selectToCopy: settings.selectToCopy };
    this.term.options.fontFamily = fontFamily(settings);
    this.term.options.fontSize = settings.fontSize;
    this.term.options.scrollback = settings.scrollback;
    this.term.options.cursorStyle = settings.cursorShape;
    this.term.options.cursorBlink = settings.cursorBlink;
    this.renderer = settings.renderer;
    this.mouse = { rightButton: settings.rightButton, middleButton: settings.middleButton, selectToCopy: settings.selectToCopy };
    if (this.visible) this.useWebgl(this.renderer === "webgl");
    this.refit();
  }

  focus(): void {
    this.term.focus();
  }

  /** Detaches the view and frees the terminal. The session goes on. */
  dispose(): void {
    this.disposed = true;
    this.listeners.abort();
    this.feed.stop();
    this.finish.stop();
    this.resizeObserver.disconnect();
    this.themeObserver.disconnect();
    if (this.view !== null) void commands.detachView(this.view);
    this.highlighter.dispose();
    this.webgl?.dispose();
    this.term.dispose();
  }
}

/** A short tone for the bell, made here: the page has no sound file. */
function tone(): void {
  try {
    const audio = new AudioContext();
    const oscillator = audio.createOscillator();
    const gain = audio.createGain();
    oscillator.frequency.value = 880;
    gain.gain.value = 0.08;
    oscillator.connect(gain).connect(audio.destination);
    oscillator.start();
    oscillator.stop(audio.currentTime + 0.12);
    oscillator.onended = () => void audio.close();
  } catch {
    // No audio: a bell that cannot sound is a bell not heard.
  }
}
