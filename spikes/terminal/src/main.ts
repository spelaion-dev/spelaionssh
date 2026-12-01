// Phase 0, experiment 1 (SSH-1). Throwaway code.
//
// The page owns the terminals (xterm.js) and drives one scenario, named on the app's command
// line. Output arrives from Rust as raw bytes over a Tauri channel; each batch is
// acknowledged once xterm.js has processed it, and that acknowledgement is what lets Rust
// read more (ADR-005). At the end the figures go to Rust's `finish`, which writes the file.

import { Channel, invoke } from '@tauri-apps/api/core';
import { FitAddon } from '@xterm/addon-fit';
import { WebglAddon } from '@xterm/addon-webgl';
import { Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';
import './style.css';

type Config = Record<string, string>;
type Renderer = 'webgl' | 'dom';

interface FlowConfig {
  batchMax: number;
  frameMs: number;
  flushWhenFull: boolean;
  highWater: number;
  lowWater: number;
}

interface MemSnapshot {
  atMs: number;
  rss: number;
  private: number;
  processes: { pid: number; name: string; rss: number; private: number }[];
}

const encoder = new TextEncoder();
const stage = document.getElementById('stage') as HTMLDivElement;
const statusLine = document.getElementById('status') as HTMLDivElement;

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
const nextFrame = () => new Promise<number>((resolve) => requestAnimationFrame(resolve));
const status = (text: string) => {
  statusLine.textContent = text;
};

function summary(values: number[]) {
  if (values.length === 0) return { n: 0 };
  const sorted = [...values].sort((a, b) => a - b);
  const at = (q: number) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
  const round = (v: number) => Math.round(v * 1000) / 1000;
  return {
    n: sorted.length,
    min: round(sorted[0]),
    mean: round(sorted.reduce((a, b) => a + b, 0) / sorted.length),
    p50: round(at(0.5)),
    p95: round(at(0.95)),
    p99: round(at(0.99)),
    max: round(sorted[sorted.length - 1]),
  };
}

// ---------------------------------------------------------------------------------------
// Terminals

interface View {
  term: Terminal;
  element: HTMLDivElement;
  wanted: Renderer;
  /** What is drawing now: `dom` if WebGL could not start or its context was lost. */
  renderer: Renderer;
  webglError: string | null;
  contextLosses: number;
  fit: FitAddon | null;
}

interface ViewOptions {
  renderer: Renderer;
  scrollback: number;
  cols?: number;
  rows?: number;
  hidden?: boolean;
  className?: string;
}

function createView(parent: HTMLElement, options: ViewOptions): View {
  const element = document.createElement('div');
  element.className = `view ${options.className ?? ''}`;
  if (options.hidden) element.style.display = 'none';
  parent.appendChild(element);

  const term = new Terminal({
    scrollback: options.scrollback,
    cols: options.cols,
    rows: options.rows,
    fontFamily: 'Consolas, "Cascadia Mono", Menlo, "DejaVu Sans Mono", "Liberation Mono", monospace',
    fontSize: 13,
    cursorBlink: false,
    theme: { background: '#10141f', foreground: '#d8dee9', cursor: '#ffb938' },
  });
  term.open(element);

  const view: View = {
    term,
    element,
    wanted: options.renderer,
    renderer: 'dom',
    webglError: null,
    contextLosses: 0,
    fit: null,
  };
  if (options.renderer === 'webgl') {
    try {
      const addon = new WebglAddon();
      addon.onContextLoss(() => {
        // ADR-005: fall back to the DOM renderer when the graphics context is lost.
        view.contextLosses += 1;
        view.renderer = 'dom';
        addon.dispose();
      });
      term.loadAddon(addon);
      view.renderer = 'webgl';
    } catch (error) {
      view.webglError = String(error);
    }
  }
  if (options.cols === undefined && !options.hidden) {
    view.fit = new FitAddon();
    term.loadAddon(view.fit);
    view.fit.fit();
  }
  return view;
}

function describeView(view: View) {
  return {
    wanted: view.wanted,
    renderer: view.renderer,
    webglError: view.webglError,
    contextLosses: view.contextLosses,
    cols: view.term.cols,
    rows: view.term.rows,
    scrollback: view.term.options.scrollback,
    bufferLines: view.term.buffer.active.length,
  };
}

// ---------------------------------------------------------------------------------------
// Sessions

type SourceSpec =
  | { kind: 'synthetic'; bytes: number; pattern: string }
  | { kind: 'lines'; lines: number; cols: number }
  | { kind: 'echo' }
  | { kind: 'ssh'; host: string; port: number; user: string; password: string; command: string | null; cols: number; rows: number };

class Session {
  received = 0;
  drawn = 0;
  messages = 0;
  /** Messages that did not arrive as an ArrayBuffer: the path ADR-005 rules out. */
  nonBinaryMessages = 0;
  largestMessage = 0;
  onDrawn: ((total: number) => void) | null = null;
  onBytes: ((bytes: Uint8Array) => void) | null = null;
  private unacked = 0;
  private acking = false;
  private queue: Uint8Array[] = [];
  private queueOffset = 0;
  private slicing = false;

  /** With no terminal the bytes are counted and dropped: the cost of the channel alone. */
  constructor(readonly id: number, private readonly term: Terminal | null) {
    term?.onData((data) => void this.send(encoder.encode(data)));
    term?.onBinary((data) => void this.send(Uint8Array.from(data, (c) => c.charCodeAt(0))));
  }

  async open(source: SourceSpec, flow?: FlowConfig): Promise<void> {
    const channel = new Channel<ArrayBuffer>();
    channel.onmessage = (message) => this.onMessage(message);
    await invoke('open_session', { id: this.id, source, flow, onData: channel });
  }

  /** Bytes typed into the session, sent as a raw body. */
  send(bytes: Uint8Array): Promise<void> {
    return invoke('input', bytes, { headers: { 'x-session': String(this.id) } });
  }

  private onMessage(message: unknown): void {
    let bytes: Uint8Array;
    if (message instanceof ArrayBuffer) {
      bytes = new Uint8Array(message);
    } else {
      this.nonBinaryMessages += 1;
      bytes = Uint8Array.from(message as number[]);
    }
    const length = bytes.length;
    this.messages += 1;
    this.received += length;
    this.largestMessage = Math.max(this.largestMessage, length);
    this.onBytes?.(bytes);
    if (!this.term) {
      this.acknowledge(length);
    } else if (Session.sliceBytes === 0) {
      // The callback runs once xterm.js has processed the batch: that is the acknowledgement.
      this.term.write(bytes, () => this.acknowledge(length));
    } else {
      this.queue.push(bytes);
      if (!this.slicing) this.writeSlice();
    }
  }

  /**
   * Hands xterm.js one slice and comes back in a new task for the next. xterm.js parses what
   * it is given for up to 12 ms at a stretch, and every terminal of the window shares the
   * page's thread: small slices are what lets a key typed into another session through.
   */
  private writeSlice(): void {
    const head = this.queue[0];
    if (head === undefined) {
      this.slicing = false;
      return;
    }
    this.slicing = true;
    const end = Math.min(head.length, this.queueOffset + Session.sliceBytes);
    const slice = head.subarray(this.queueOffset, end);
    if (end === head.length) {
      this.queue.shift();
      this.queueOffset = 0;
    } else {
      this.queueOffset = end;
    }
    this.term!.write(slice, () => {
      this.acknowledge(slice.length);
      Session.nextTask(() => this.writeSlice());
    });
  }

  /** Bytes given to xterm.js per task; 0 hands it every batch whole. */
  static sliceBytes = 32 * 1024;
  private static readonly tasks: (() => void)[] = [];
  private static port: MessagePort | null = null;

  /** A new task without the 4 ms floor that nested timers have. */
  private static nextTask(task: () => void): void {
    if (Session.port === null) {
      const channel = new MessageChannel();
      channel.port1.onmessage = () => Session.tasks.shift()?.();
      Session.port = channel.port2;
    }
    Session.tasks.push(task);
    Session.port.postMessage(0);
  }

  private acknowledge(length: number): void {
    this.drawn += length;
    this.unacked += length;
    this.flushAck();
    this.onDrawn?.(this.drawn);
  }

  /** One acknowledgement in flight at a time; what is drawn meanwhile rides on the next. */
  private flushAck(): void {
    if (this.acking || this.unacked === 0) return;
    const bytes = this.unacked;
    this.unacked = 0;
    this.acking = true;
    void invoke('ack', { id: this.id, bytes }).finally(() => {
      this.acking = false;
      this.flushAck();
    });
  }

  counters() {
    return {
      received: this.received,
      drawn: this.drawn,
      messages: this.messages,
      nonBinaryMessages: this.nonBinaryMessages,
      largestMessage: this.largestMessage,
    };
  }
}

// ---------------------------------------------------------------------------------------
// Probes

/** Gaps between animation frames: what the eye sees when the page stalls. */
class FrameMonitor {
  private gaps: number[] = [];
  private last = 0;
  private running = false;

  start(): void {
    this.gaps = [];
    this.last = 0;
    this.running = true;
    const tick = (now: number) => {
      if (!this.running) return;
      if (this.last !== 0) this.gaps.push(now - this.last);
      this.last = now;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }

  stop() {
    this.running = false;
    const total = this.gaps.reduce((a, b) => a + b, 0);
    return {
      frames: this.gaps.length,
      fps: total > 0 ? Math.round((this.gaps.length / total) * 10000) / 10 : 0,
      gapMs: summary(this.gaps),
      gapsOver50ms: this.gaps.filter((g) => g > 50).length,
      gapsOver100ms: this.gaps.filter((g) => g > 100).length,
      gapsOver250ms: this.gaps.filter((g) => g > 250).length,
    };
  }
}

/** How late a 10 ms timer fires: how long the page's thread is held at a stretch. */
class TimerMonitor {
  private late: number[] = [];
  private handle = 0;

  start(): void {
    this.late = [];
    let expected = performance.now() + 10;
    this.handle = window.setInterval(() => {
      const now = performance.now();
      this.late.push(Math.max(0, now - expected));
      expected = now + 10;
    }, 10);
  }

  stop() {
    window.clearInterval(this.handle);
    return { lateMs: summary(this.late), over50ms: this.late.filter((l) => l > 50).length, over100ms: this.late.filter((l) => l > 100).length };
  }
}

/**
 * Types one byte into an echo session again and again, and times two things from the moment
 * xterm.js would have handed the key over: the IPC call that carries it to Rust coming back
 * (`invokeMs`, a round trip, so an upper bound of the way there) and its echo having been
 * processed by the terminal (`echoMs`).
 */
class EchoProbe {
  private samples: { invokeMs: number; echoMs: number }[] = [];
  private timeouts = 0;
  private running = false;
  private loop: Promise<void> | null = null;
  private echoed: (() => void) | null = null;

  constructor(private readonly session: Session) {
    session.onDrawn = () => this.echoed?.();
  }

  start(): void {
    this.samples = [];
    this.timeouts = 0;
    this.running = true;
    this.loop = this.run();
  }

  private async run(): Promise<void> {
    const key = encoder.encode('.');
    while (this.running) {
      // The echo can be back before the call that carried the key returns: each end is
      // timed where it happens, not where it is awaited.
      const echo = new Promise<number | null>((resolve) => {
        const timer = window.setTimeout(() => resolve(null), 5000);
        this.echoed = () => {
          window.clearTimeout(timer);
          resolve(performance.now());
        };
      });
      const typed = performance.now();
      const returned = this.session.send(key).then(() => performance.now());
      const [returnedAt, echoedAt] = await Promise.all([returned, echo]);
      this.echoed = null;
      if (echoedAt !== null) this.samples.push({ invokeMs: returnedAt - typed, echoMs: echoedAt - typed });
      else this.timeouts += 1;
      await sleep(30 + Math.random() * 40);
    }
  }

  async stop() {
    this.running = false;
    await this.loop;
    return {
      invokeMs: summary(this.samples.map((s) => s.invokeMs)),
      echoMs: summary(this.samples.map((s) => s.echoMs)),
      timeouts: this.timeouts,
    };
  }

  async collect(durationMs: number) {
    this.start();
    await sleep(durationMs);
    return this.stop();
  }
}

// ---------------------------------------------------------------------------------------
// Environment

function webglInfo() {
  const canvas = document.createElement('canvas');
  const gl2 = canvas.getContext('webgl2');
  const gl = gl2 ?? canvas.getContext('webgl');
  if (!gl) return { webgl2: false, webgl1: false };
  const info = gl.getExtension('WEBGL_debug_renderer_info');
  const result = {
    webgl2: gl2 !== null,
    webgl1: true,
    vendor: String(gl.getParameter(info ? info.UNMASKED_VENDOR_WEBGL : gl.VENDOR)),
    renderer: String(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER)),
    version: String(gl.getParameter(gl.VERSION)),
    maxTextureSize: Number(gl.getParameter(gl.MAX_TEXTURE_SIZE)),
  };
  // Give the context back: webviews allow only so many at once.
  gl.getExtension('WEBGL_lose_context')?.loseContext();
  return result;
}

function environment() {
  const memory = (performance as unknown as { memory?: { usedJSHeapSize: number; totalJSHeapSize: number } }).memory;
  return {
    userAgent: navigator.userAgent,
    devicePixelRatio: window.devicePixelRatio,
    window: { width: window.innerWidth, height: window.innerHeight },
    visibility: document.visibilityState,
    focused: document.hasFocus(),
    hardwareConcurrency: navigator.hardwareConcurrency,
    jsHeap: memory ? { used: memory.usedJSHeapSize, total: memory.totalJSHeapSize } : null,
    webgl: webglInfo(),
  };
}

const megabytes = (bytes: number) => Math.round((bytes / (1024 * 1024)) * 10) / 10;
const memLine = (snapshot: MemSnapshot) => ({
  rssMb: megabytes(snapshot.rss),
  privateMb: megabytes(snapshot.private),
  processes: snapshot.processes.map((p) => ({ name: p.name, rssMb: megabytes(p.rss), privateMb: megabytes(p.private) })),
});

// ---------------------------------------------------------------------------------------
// Scenarios

const number = (config: Config, key: string, fallback: number) => (config[key] !== undefined ? Number(config[key]) : fallback);
const text = (config: Config, key: string, fallback: string) => config[key] ?? fallback;

function flowConfig(config: Config): FlowConfig {
  return {
    batchMax: number(config, 'batch-max', 256 * 1024),
    frameMs: number(config, 'frame-ms', 16),
    flushWhenFull: text(config, 'flush-when-full', '1') === '1',
    highWater: number(config, 'high-water', 1024 * 1024),
    lowWater: number(config, 'low-water', 256 * 1024),
  };
}

function sourceFor(config: Config, bytes: number, view: View | null): SourceSpec {
  if (text(config, 'source', 'synthetic') === 'ssh') {
    return {
      kind: 'ssh',
      host: text(config, 'ssh-host', '127.0.0.1'),
      port: number(config, 'ssh-port', 2222),
      user: text(config, 'ssh-user', 'spike'),
      password: text(config, 'ssh-password', 'spike'),
      command: config['ssh-command'] ?? null,
      cols: view?.term.cols ?? 120,
      rows: view?.term.rows ?? 40,
    };
  }
  return { kind: 'synthetic', bytes, pattern: text(config, 'pattern', 'plain') };
}

/**
 * PERF-6: show `bytes` of output in one session while a second session, in the same window,
 * keeps being typed into.
 */
async function flood(config: Config) {
  const bytes = number(config, 'bytes', 100 * 1024 * 1024);
  const renderer = text(config, 'renderer', 'webgl') as Renderer;
  const sink = text(config, 'sink', 'xterm');
  const fromSsh = text(config, 'source', 'synthetic') === 'ssh';
  const flow = flowConfig(config);

  stage.className = 'split';
  const main = createView(stage, { renderer, scrollback: number(config, 'scrollback', 1000), className: 'main' });
  const side = createView(stage, { renderer, scrollback: 1000, className: 'side' });
  const flooded = new Session(1, sink === 'null' ? null : main.term);
  const other = new Session(2, side.term);
  await other.open({ kind: 'echo' });
  const probe = new EchoProbe(other);

  status('idle baseline');
  await sleep(1500);
  const idle = await probe.collect(3000);
  const env = environment();

  status(`flooding ${megabytes(bytes)} MB`);
  await invoke('mem_reset_peak');
  const before = await invoke<MemSnapshot>('mem_snapshot');
  const frames = new FrameMonitor();
  const timers = new TimerMonitor();
  frames.start();
  timers.start();
  await invoke('loop_probe_start');
  probe.start();

  // With SSH the amount is whatever the command prints: the run ends at a marker instead.
  const marker = encoder.encode(text(config, 'ssh-marker', 'END-OF-FLOOD'));
  let sawMarker = false;
  if (fromSsh) {
    let tail = new Uint8Array(0);
    flooded.onBytes = (chunk) => {
      const joined = new Uint8Array(tail.length + chunk.length);
      joined.set(tail);
      joined.set(chunk, tail.length);
      // The command line itself, echoed by the shell, contains the marker once.
      outer: for (let i = Math.max(0, joined.length - chunk.length - marker.length); i + marker.length <= joined.length; i++) {
        for (let j = 0; j < marker.length; j++) if (joined[i + j] !== marker[j]) continue outer;
        if (i > 0 && joined[i - 1] === 0x0a) sawMarker = true;
      }
      tail = joined.slice(Math.max(0, joined.length - marker.length - 1));
    };
  }

  const started = performance.now();
  let firstByteMs = 0;
  const done = new Promise<void>((resolve) => {
    flooded.onDrawn = (total) => {
      if (firstByteMs === 0) firstByteMs = performance.now() - started;
      if (fromSsh ? sawMarker && flooded.drawn === flooded.received : total >= bytes) resolve();
    };
  });
  await flooded.open(sourceFor(config, bytes, main), flow);
  await done;
  const processedMs = performance.now() - started;
  await nextFrame();
  await nextFrame();
  const paintedMs = performance.now() - started;

  const busy = await probe.stop();
  const frameStats = frames.stop();
  const timerStats = timers.stop();
  const nativeLoop = summary(await invoke<number[]>('loop_probe_stop'));
  const peak = await invoke<{ rss: number; private: number; samples: number; timeline: [number, number, number][] }>('mem_peak');
  const flowStats = await invoke('session_stats', { id: 1 });

  let lastLine: string | null = null;
  if (sink !== 'null') {
    const buffer = main.term.buffer.active;
    lastLine = buffer.getLine(buffer.baseY + buffer.cursorY)?.translateToString(true) ?? null;
  }
  const shown = flooded.drawn;
  status('settling');
  await sleep(3000);
  const after = await invoke<MemSnapshot>('mem_snapshot');

  return {
    bytes: shown,
    megabytes: megabytes(shown),
    sink,
    sliceBytes: Session.sliceBytes,
    source: text(config, 'source', 'synthetic'),
    pattern: text(config, 'pattern', 'plain'),
    flow,
    seconds: Math.round(paintedMs) / 1000,
    processedSeconds: Math.round(processedMs) / 1000,
    firstByteMs: Math.round(firstByteMs * 10) / 10,
    megabytesPerSecond: Math.round((megabytes(shown) / (paintedMs / 1000)) * 10) / 10,
    complete: fromSsh ? sawMarker : sink === 'null' ? shown === bytes : lastLine === `END-OF-FLOOD ${bytes}`,
    lastLine,
    session: flooded.counters(),
    flowStats,
    frames: frameStats,
    timers: timerStats,
    nativeLoopMs: nativeLoop,
    otherSession: { idle, duringFlood: busy },
    memory: {
      beforeMb: memLine(before),
      peakRssMb: megabytes(peak.rss),
      peakPrivateMb: megabytes(peak.private),
      afterMb: memLine(after),
      timelineMb: peak.timeline.map(([ms, rss, priv]) => [ms, megabytes(rss), megabytes(priv)]),
    },
    views: { main: describeView(main), side: describeView(side) },
    env,
  };
}

/**
 * PERF-5: what the app adds between a key press and its byte being ready for the network.
 * With `background-flood`, a second session in the same window shows output without end
 * meanwhile: the "other sessions keep their latency" half of PERF-6.
 */
async function latency(config: Config) {
  const renderer = text(config, 'renderer', 'webgl') as Renderer;
  const flooding = text(config, 'background-flood', '0') === '1';
  stage.className = flooding ? 'split' : 'single';
  let floodView: View | null = null;
  let flooded: Session | null = null;
  if (flooding) {
    floodView = createView(stage, { renderer, scrollback: 1000, className: 'main' });
    flooded = new Session(2, text(config, 'sink', 'xterm') === 'null' ? null : floodView.term);
  }
  // The terminal typed into is the lower one: the probe clicks there to take the keyboard.
  const view = createView(stage, { renderer, scrollback: 1000, className: 'side' });
  const session = new Session(1, view.term);
  // With SSH the echo is the remote terminal's: the key goes to the server and comes back.
  await session.open(text(config, 'source', 'synthetic') === 'ssh' ? sourceFor(config, 0, view) : { kind: 'echo' });
  view.term.focus();
  await sleep(1500);
  const env = environment();
  if (flooded) {
    // More than the probes can outlast: the flood is still running when they end.
    await flooded.open({ kind: 'synthetic', bytes: 64 * 1024 * 1024 * 1024, pattern: text(config, 'pattern', 'plain') }, flowConfig(config));
    await sleep(500);
  }
  const floodedBefore = flooded?.drawn ?? 0;
  const startedAt = performance.now();

  status('typing from the page');
  const fromPage = await new EchoProbe(session).collect(number(config, 'seconds', 15) * 1000);

  // From the key event reaching the page to xterm.js handing the bytes over.
  const inPage: number[] = [];
  let keyDownAt = 0;
  window.addEventListener('keydown', (event) => (keyDownAt = event.timeStamp), true);
  view.term.onData(() => {
    if (keyDownAt !== 0) inPage.push(performance.now() - keyDownAt);
    keyDownAt = 0;
  });

  let keys: unknown = { skipped: 'not asked for' };
  if (text(config, 'os-keys', '1') === '1') {
    status('typing real keys');
    view.term.focus();
    try {
      const probe = await invoke<{ latenciesMs: number[]; lost: number; stopped: string | null }>('key_probe', {
        count: number(config, 'keys', 200),
        minGapMs: 60,
        maxGapMs: 140,
      });
      keys = {
        pressToInputMs: summary(probe.latenciesMs),
        lost: probe.lost,
        stopped: probe.stopped,
        keyEventToOnDataMs: summary(inPage),
        pageHadFocus: document.hasFocus(),
      };
    } catch (error) {
      keys = { failed: String(error) };
    }
  }
  const seconds = (performance.now() - startedAt) / 1000;
  return {
    source: text(config, 'source', 'echo'),
    backgroundFlood: flooded
      ? { sink: text(config, 'sink', 'xterm'), sliceBytes: Session.sliceBytes, megabytesPerSecond: Math.round((megabytes(flooded.drawn - floodedBefore) / seconds) * 10) / 10, megabytes: megabytes(flooded.drawn - floodedBefore), view: describeView(floodView!) }
      : null,
    fromPage,
    osKeys: keys,
    view: describeView(view),
    env,
  };
}

/** PERF-4: memory with `sessions` sessions, each with a full scrollback. */
async function sessions(config: Config) {
  const count = number(config, 'sessions', 20);
  const scrollback = number(config, 'scrollback', 1000);
  const cols = number(config, 'cols', 120);
  const rows = number(config, 'rows', 40);
  const lines = scrollback + rows + 200;
  const renderer = text(config, 'renderer', 'webgl') as Renderer;
  const settle = number(config, 'settle-ms', 5000);
  stage.className = 'single';

  const fill = async (session: Session) => {
    const expected = lines * (cols - 1 + 2);
    const done = new Promise<void>((resolve) => {
      session.onDrawn = (total) => {
        if (total >= expected) resolve();
      };
    });
    await session.open({ kind: 'lines', lines, cols });
    await done;
  };

  status('window with no terminal');
  await sleep(settle);
  const env = environment();
  const empty = await invoke<MemSnapshot>('mem_snapshot');

  status('one session');
  const views: View[] = [createView(stage, { renderer, scrollback, cols, rows })];
  await fill(new Session(1, views[0].term));
  await sleep(settle);
  const one = await invoke<MemSnapshot>('mem_snapshot');

  for (let id = 2; id <= count; id++) {
    status(`session ${id} of ${count}`);
    // Hidden, as a tab that is not in front: it keeps receiving and does not draw.
    const view = createView(stage, { renderer: 'dom', scrollback, cols, rows, hidden: true });
    views.push(view);
    await fill(new Session(id, view.term));
  }
  status('settling');
  await sleep(settle);
  const all = await invoke<MemSnapshot>('mem_snapshot');
  await sleep(settle * 2);
  const later = await invoke<MemSnapshot>('mem_snapshot');

  const per = (a: MemSnapshot, b: MemSnapshot) => ({
    rssMb: megabytes((b.rss - a.rss) / (count - 1)),
    privateMb: megabytes((b.private - a.private) / (count - 1)),
  });
  return {
    sessions: count,
    scrollback,
    cols,
    rows,
    linesFed: lines,
    allBuffersFull: views.every((v) => v.term.buffer.active.length === scrollback + rows),
    bufferLines: views.map((v) => v.term.buffer.active.length),
    memory: { emptyWindow: memLine(empty), oneSession: memLine(one), allSessions: memLine(all), allSessionsLater: memLine(later) },
    firstSessionMb: { rssMb: megabytes(one.rss - empty.rss), privateMb: megabytes(one.private - empty.private) },
    perExtraSessionMb: per(one, all),
    perExtraSessionLaterMb: per(one, later),
    jsHeapAfter: environment().jsHeap,
    firstView: describeView(views[0]),
    env,
  };
}

/** How many terminals can draw with WebGL at once before the webview takes contexts away. */
async function webglMax(config: Config) {
  const count = number(config, 'terminals', 20);
  stage.className = 'grid';
  const env = environment();
  const views: View[] = [];
  for (let i = 0; i < count; i++) {
    const view = createView(stage, { renderer: 'webgl', scrollback: 1000, cols: 40, rows: 8 });
    view.term.write(`terminal ${i + 1}\r\n`);
    views.push(view);
    await nextFrame();
  }
  await sleep(3000);
  for (const view of views) view.term.write('still drawing\r\n');
  await sleep(1000);
  return {
    terminals: count,
    startedWithWebgl: views.filter((v) => v.webglError === null).length,
    stillWebgl: views.filter((v) => v.renderer === 'webgl').length,
    contextLosses: views.reduce((sum, v) => sum + v.contextLosses, 0),
    errors: [...new Set(views.map((v) => v.webglError).filter((e) => e !== null))],
    env,
  };
}

/** No scenario: a terminal that echoes, and a key to see a flood by eye. */
async function demo(config: Config) {
  stage.className = 'single';
  const view = createView(stage, { renderer: text(config, 'renderer', 'webgl') as Renderer, scrollback: number(config, 'scrollback', 1000) });
  const session = new Session(1, view.term);
  await session.open({ kind: 'echo' });
  view.term.write(`SpelaionSSH spike (SSH-1). Renderer: ${view.renderer}. What you type is echoed.\r\nPress F9 for 100 MB of output.\r\n`);
  view.term.focus();
  let next = 2;
  view.term.attachCustomKeyEventHandler((event) => {
    if (event.type === 'keydown' && event.key === 'F9') {
      void new Session(next++, view.term).open({ kind: 'synthetic', bytes: 100 * 1024 * 1024, pattern: 'color' }, flowConfig(config));
      return false;
    }
    return true;
  });
  window.addEventListener('resize', () => view.fit?.fit());
}

async function main() {
  const config = await invoke<Config>('get_config');
  const scenario = config.scenario;
  const report = (result: unknown) => invoke('finish', { result });
  window.addEventListener('error', (event) => void report({ scenario, error: String(event.error ?? event.message) }));
  window.addEventListener('unhandledrejection', (event) => void report({ scenario, error: String(event.reason) }));
  Session.sliceBytes = number(config, 'slice-bytes', 32 * 1024);
  if (!scenario) return demo(config);

  status(scenario);
  const scenarios: Record<string, (config: Config) => Promise<unknown>> = { flood, latency, sessions, 'webgl-max': webglMax };
  const run = scenarios[scenario];
  if (!run) return report({ scenario, error: `unknown scenario ${scenario}` });
  const result = await run(config);
  await report({ scenario, ...(result as object) });
}

void main();
