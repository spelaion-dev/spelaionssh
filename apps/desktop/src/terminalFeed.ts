// A terminal's output, from the core's batches to xterm.js (SSH-20, ADR-005), with no window:
// what phase 0 measured, as code that can be tested.
//
// - A batch arrives as raw bytes: its offset in the session's stream (8 bytes, little-endian),
//   then its bytes. Tauri sends a message under 1,024 bytes as an array of numbers instead of
//   an `ArrayBuffer`; both are read the same.
// - Once, when the view attaches, the core's copy of the screen comes between the replayed
//   batches and the live stream (ADR-020), marked with the offset 2^64 - 1. It is written like
//   a batch, but is not part of the stream: drawing it acknowledges nothing.
// - xterm.js gets its input in slices of about 32 KiB, one per task, so the page answers
//   between them (a key typed into another terminal of the window gets through).
// - What is acknowledged is what xterm.js has drawn, never what arrived: that is what holds a
//   flood back in the core. One acknowledgement is in flight at a time; what is drawn meanwhile
//   rides on the next.

/** Bytes handed to xterm.js per task. */
export const SLICE_BYTES = 32 * 1024;

/** A message of the output channel: a batch of the session's stream, or the core's copy of
 *  its screen, which has no offset. */
export type Output =
  | { readonly kind: "batch"; readonly offset: number; readonly bytes: Uint8Array }
  | { readonly kind: "screen"; readonly bytes: Uint8Array };

/** Reads one message of the output channel. */
export function parseOutput(message: ArrayBuffer | Uint8Array | readonly number[]): Output {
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
  const bytes = all.subarray(8);
  if (low === 0xffffffff && high === 0xffffffff) return { kind: "screen", bytes };
  return { kind: "batch", offset: low + high * 2 ** 32, bytes };
}

/** What a feed needs of its surroundings: xterm.js's `write`, a way to run something in a new
 *  task, and the command that acknowledges. */
export type FeedPorts = {
  /** Hands bytes to the terminal; `drawn` runs once it has processed them. */
  readonly write: (bytes: Uint8Array, drawn: () => void) => void;
  readonly nextTask: (task: () => void) => void;
  readonly acknowledge: (offset: number) => Promise<unknown>;
};

/** Feeds one terminal its session's output. */
export class Feed {
  private readonly queue: Output[] = [];
  private writing = false;
  /** Drawn up to here. */
  private drawn = 0;
  /** Acknowledged up to here, or being acknowledged. */
  private acknowledged = 0;
  private acknowledging = false;
  private stopped = false;
  private readonly ports: FeedPorts;

  constructor(ports: FeedPorts) {
    this.ports = ports;
  }

  /** A message of the output channel, in the order the core sent them. */
  push(output: Output): void {
    if (this.stopped || output.bytes.length === 0) return;
    this.queue.push(output);
    if (!this.writing) this.writeSlice();
  }

  /** Nothing more is written or acknowledged: the view is detached. */
  stop(): void {
    this.stopped = true;
    this.queue.length = 0;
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
    const rest = head.bytes.subarray(slice.length);
    // How far in the stream this slice draws: the copy of the screen draws nothing of it.
    let end: number | null;
    switch (head.kind) {
      case "batch":
        end = head.offset + slice.length;
        if (rest.length === 0) this.queue.shift();
        else this.queue[0] = { kind: "batch", offset: end, bytes: rest };
        break;
      case "screen":
        end = null;
        if (rest.length === 0) this.queue.shift();
        else this.queue[0] = { kind: "screen", bytes: rest };
        break;
      default: {
        const never: never = head;
        throw new Error(`an output message of no kind: ${String(never)}`);
      }
    }
    this.ports.write(slice, () => {
      if (end !== null) this.drawn = Math.max(this.drawn, end);
      this.flushAcknowledgement();
      this.ports.nextTask(() => this.writeSlice());
    });
  }

  private flushAcknowledgement(): void {
    if (this.stopped || this.acknowledging || this.drawn <= this.acknowledged) return;
    const offset = this.drawn;
    this.acknowledged = offset;
    this.acknowledging = true;
    void this.ports
      .acknowledge(offset)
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
