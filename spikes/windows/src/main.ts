// Phase 0, experiment 3 (SSH-3). Throwaway code.
//
// Every window loads this page. It is a view and nothing else: one xterm.js terminal (WebGL)
// that attaches to the session the core owns, receives the rebuilt screen and then the live
// stream as raw bytes over a Tauri channel, and detaches. The core drives the experiment and
// asks the page for things through the `op` event; the page answers with `reply`.
//
// The page keeps no session state it could not get again from the core (ADR-004).

import { Channel, invoke } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import { WebglAddon } from '@xterm/addon-webgl';
import { Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';
import './style.css';

const COLS = 120;
const ROWS = 40;

const label = getCurrentWebviewWindow().label;
const stage = document.getElementById('stage') as HTMLDivElement;
const statusLine = document.getElementById('status') as HTMLDivElement;
const encoder = new TextEncoder();
const nextFrame = () => new Promise<number>((resolve) => requestAnimationFrame(resolve));

interface Attached {
  rebuildBytes: number;
  liveFrom: number;
  ringWrapped: boolean;
}

/** One terminal and, while attached, where its bytes stand in the session's stream. */
class View {
  readonly term: Terminal;
  readonly renderer: 'webgl' | 'dom';
  readonly webglError: string | null;
  /** Bytes xterm.js has processed since this view was made. */
  drawn = 0;
  attached: Attached | null = null;
  /** True while the rebuilt screen is being drawn: what the terminal answers then is marked. */
  rebuilding = false;
  private waiters: { bytes: number; resolve: () => void }[] = [];

  constructor() {
    stage.replaceChildren();
    const element = document.createElement('div');
    stage.appendChild(element);
    this.term = new Terminal({
      cols: COLS,
      rows: ROWS,
      scrollback: 2000,
      fontFamily: 'Consolas, "Cascadia Mono", Menlo, "DejaVu Sans Mono", "Liberation Mono", monospace',
      fontSize: 13,
      cursorBlink: false,
      theme: { background: '#10141f', foreground: '#d8dee9', cursor: '#ffb938' },
    });
    this.term.open(element);
    let renderer: 'webgl' | 'dom' = 'dom';
    let webglError: string | null = null;
    try {
      const addon = new WebglAddon();
      addon.onContextLoss(() => addon.dispose());
      this.term.loadAddon(addon);
      renderer = 'webgl';
    } catch (error) {
      webglError = String(error);
    }
    this.renderer = renderer;
    this.webglError = webglError;
    // What a person types, and what the terminal answers to a program's query, goes to the
    // session through the core, which decides whether it reaches the program.
    this.term.onData((data) =>
      void invoke('input', encoder.encode(data), { headers: { 'x-rebuild': this.rebuilding ? '1' : '0' } }),
    );
    // By hand: F2 moves the session to a new window and closes this one.
    this.term.attachCustomKeyEventHandler((event) => {
      if (event.key !== 'F2') return true;
      if (event.type === 'keydown') void invoke('move_to_new_window');
      return false;
    });
  }

  write(bytes: Uint8Array): void {
    this.term.write(bytes, () => {
      this.drawn += bytes.length;
      this.waiters = this.waiters.filter((w) => {
        if (this.drawn >= w.bytes) w.resolve();
        return this.drawn < w.bytes;
      });
    });
  }

  drawnAtLeast(bytes: number): Promise<void> {
    if (this.drawn >= bytes) return Promise.resolve();
    return new Promise((resolve) => this.waiters.push({ bytes, resolve }));
  }

  /** Offset in the session's stream of the last byte drawn; -1 when not attached. */
  offset(): number {
    if (!this.attached) return -1;
    return this.attached.liveFrom + this.drawn - this.attached.rebuildBytes;
  }

  dispose(): void {
    this.term.dispose();
  }
}

let view = new View();

function fnv(text: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash;
}

/** The visible screen as text, one signature of the cells' attributes per row, and the rest. */
function dump() {
  const term = view.term;
  const buffer = term.buffer.active;
  const top = buffer.type === 'normal' ? buffer.baseY : 0;
  const rows: string[] = [];
  const attrs: number[] = [];
  const cell = buffer.getNullCell();
  for (let y = 0; y < term.rows; y++) {
    const line = buffer.getLine(top + y);
    rows.push(line?.translateToString(true) ?? '');
    let signature = '';
    for (let x = 0; line && x < term.cols; x++) {
      line.getCell(x, cell);
      signature += `${cell.getFgColorMode()}.${cell.getFgColor()}.${cell.getBgColorMode()}.${cell.getBgColor()}.${cell.isBold()}${cell.isInverse()}${cell.isUnderline()}${cell.isDim()}${cell.isItalic()},`;
    }
    attrs.push(fnv(signature));
  }
  const normal = term.buffer.normal;
  let history = '';
  for (let y = 0; y < normal.baseY; y++) history += `${normal.getLine(y)?.translateToString(true) ?? ''}\n`;
  return {
    offset: view.offset(),
    drawn: view.drawn,
    bufferType: buffer.type,
    cursorX: buffer.cursorX,
    cursorY: buffer.cursorY,
    rows,
    attrs,
    scrollbackLines: normal.baseY,
    scrollbackHash: fnv(history),
  };
}

type Op =
  | { op: 'reset' }
  | { op: 'attach'; strategy: string }
  | { op: 'dump' }
  | { op: 'describe' };

async function handle(message: Op): Promise<unknown> {
  switch (message.op) {
    case 'reset': {
      // A fresh terminal, as a new window or a new pane would have.
      view.dispose();
      view = new View();
      await nextFrame();
      return { renderer: view.renderer };
    }
    case 'attach': {
      const target = view;
      const channel = new Channel<ArrayBuffer>();
      channel.onmessage = (message) => {
        target.write(message instanceof ArrayBuffer ? new Uint8Array(message) : Uint8Array.from(message as unknown as number[]));
      };
      const started = performance.now();
      target.rebuilding = true;
      const attached = await invoke<Attached>('attach', { strategy: message.strategy, onData: channel });
      const invokeMs = performance.now() - started;
      target.attached = attached;
      await target.drawnAtLeast(attached.rebuildBytes);
      target.rebuilding = false;
      await nextFrame();
      const rebuiltMs = performance.now() - started;
      statusLine.textContent = `${label}: attached (${message.strategy}, ${attached.rebuildBytes} bytes rebuilt)`;
      return { ...attached, invokeMs, rebuiltMs };
    }
    case 'dump':
      return dump();
    case 'describe':
      return {
        renderer: view.renderer,
        webglError: view.webglError,
        userAgent: navigator.userAgent,
        devicePixelRatio: window.devicePixelRatio,
      };
  }
}

async function main(): Promise<void> {
  statusLine.textContent = `${label}: a view, not attached`;
  await getCurrentWebviewWindow().listen<{ id: number; message: Op }>('op', async (event) => {
    let value: unknown;
    try {
      value = await handle(event.payload.message);
    } catch (error) {
      value = { error: String(error) };
    }
    await invoke('reply', { id: event.payload.id, value });
  });
  // Usable: the terminal is open and has drawn twice.
  await nextFrame();
  await nextFrame();
  await invoke('view_ready', { info: { pageMs: performance.now(), renderer: view.renderer, webglError: view.webglError } });
}

void main();
