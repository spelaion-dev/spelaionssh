// A terminal's output, from the core's batches to xterm.js (SSH-20, ADR-005), with no window:
// what phase 0 measured, as code that can be tested.
//
// - A batch arrives as raw bytes: its offset in the session's stream (8 bytes, little-endian),
//   then its bytes. Tauri sends a message under 1,024 bytes as an array of numbers instead of
//   an `ArrayBuffer`; both are read the same. The core's drawing of the screen (ADR-020), sent
//   once on attaching after the replayed output, comes the same way with all ones for its
//   offset: it is written like a batch, and is not part of the stream.
// - Nothing is acknowledged until that drawing is drawn: the core lets a view speak to the
//   program only once it has acknowledged where its live stream starts, so what xterm.js
//   answers while drawing its rebuilt screen never reaches the program.
// - Nor until the core has answered with the view's number, which nothing orders with the output:
//   the screen can be drawn first. What is drawn by then is acknowledged with that answer. Taken
//   as acknowledged before it, a session that writes nothing more would leave the view unheard for
//   good (SSH-391).
// - xterm.js gets its input in slices of about 32 KiB, one per task, so the page answers
//   between them (a key typed into another terminal of the window gets through).
// - What is acknowledged is what xterm.js has drawn, never what arrived: that is what holds a
//   flood back in the core. One acknowledgement is in flight at a time; what is drawn meanwhile
//   rides on the next.

/** Bytes handed to xterm.js per task. */
export const SLICE_BYTES = 32 * 1024;

/** A batch of a session's output, or the core's drawing of its screen (`offset` `null`). */
export type Batch = { readonly offset: number | null; readonly bytes: Uint8Array };

/** Reads one message of the output channel. */
export function parseBatch(message: ArrayBuffer | Uint8Array | readonly number[]): Batch {
  const all =
    message instanceof ArrayBuffer
      ? new Uint8Array(message)
      : message instanceof Uint8Array
        ? message
        : Uint8Array.from(message);
  if (all.length < 8) throw new Error("an output message shorter than its offset");
  const view = new DataView(all.buffer, all.byteOffset, 8);
  const low = view.getUint32(0, true);
  const high = view.getUint32(4, true);
  if (low === 0xffffffff && high === 0xffffffff) return { offset: null, bytes: all.subarray(8) };
  return { offset: low + high * 2 ** 32, bytes: all.subarray(8) };
}

/** What a feed needs of its surroundings: xterm.js's `write`, a way to run something in a new
 *  task, and the command that acknowledges, for the view the core named. */
export type FeedPorts = {
  /** Hands bytes to the terminal; `drawn` runs once it has processed them. */
  readonly write: (bytes: Uint8Array, drawn: () => void) => void;
  readonly nextTask: (task: () => void) => void;
  readonly acknowledge: (view: number, offset: number) => Promise<unknown>;
};

/** Feeds one terminal its session's output. */
export class Feed {
  private readonly queue: Batch[] = [];
  private writing = false;
  /** Drawn up to here. */
  private drawn = 0;
  /** Acknowledged up to here, or being acknowledged. */
  private acknowledged = 0;
  private acknowledging = false;
  private stopped = false;
  /** Until the core's drawing of the screen has been drawn, nothing is acknowledged. */
  private rebuilding = true;
  /** The view it feeds, once the core has answered with its number: there is none to acknowledge
   *  for until then. */
  private view: number | null = null;
  private readonly ports: FeedPorts;

  constructor(ports: FeedPorts) {
    this.ports = ports;
  }

  /** A batch or the screen's drawing, in the order the core sent them. */
  push(batch: Batch): void {
    // An empty batch moves nothing; an empty drawing still ends the rebuild.
    if (this.stopped || (batch.bytes.length === 0 && batch.offset !== null)) return;
    this.queue.push(batch);
    if (!this.writing) this.writeSlice();
  }

  /** The core attached the view as `view`: what was drawn before its answer is acknowledged. */
  attached(view: number): void {
    this.view = view;
    this.flushAcknowledgement();
  }

  private rebuilt(): void {
    this.rebuilding = false;
    this.flushAcknowledgement();
  }

  /** Nothing more is written or acknowledged: the view is detached. */
  stop(): void {
    this.stopped = true;
    this.queue.length = 0;
  }

  /** What is being written is the past, drawn again for this view: not new output. */
  get replaying(): boolean {
    return this.rebuilding;
  }

  /** Drawn up to this offset. */
  get drawnTo(): number {
    return this.drawn;
  }

  private writeSlice(): void {
    const head = this.queue[0];
    if (this.stopped || head === undefined) {
      this.writing = false;
      return;
    }
    this.writing = true;
    const slice = head.bytes.subarray(0, SLICE_BYTES);
    // The screen's drawing has no place in the stream: it moves nothing forward.
    const end = head.offset === null ? null : head.offset + slice.length;
    const last = slice.length === head.bytes.length;
    if (last) this.queue.shift();
    else this.queue[0] = { offset: end, bytes: head.bytes.subarray(slice.length) };
    this.ports.write(slice, () => {
      if (end !== null) this.drawn = Math.max(this.drawn, end);
      if (head.offset === null && last) this.rebuilt();
      else this.flushAcknowledgement();
      this.ports.nextTask(() => this.writeSlice());
    });
  }

  private flushAcknowledgement(): void {
    if (this.view === null || this.stopped || this.rebuilding || this.acknowledging || this.drawn <= this.acknowledged) return;
    const offset = this.drawn;
    this.acknowledged = offset;
    this.acknowledging = true;
    void this.ports
      .acknowledge(this.view, offset)
      .catch(() => undefined)
      .finally(() => {
        this.acknowledging = false;
        this.flushAcknowledgement();
      });
  }
}

/** A new task, without the 4 ms floor that nested timers have. */
export function messageChannelTasks(): (task: () => void) => void {
  const tasks: (() => void)[] = [];
  const channel = new MessageChannel();
  channel.port1.onmessage = () => tasks.shift()?.();
  return (task) => {
    tasks.push(task);
    channel.port2.postMessage(0);
  };
}
