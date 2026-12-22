// Knowing that what runs in a session ended (SSH-307, TERM-15), with no window. Nothing is ever
// typed into the shell to find out. There are two ways, and what is said names which one it was:
//
// - The shell's own marks (OSC 133, "shell integration"): `C` when a command starts, `D` when it
//   ends, `A` before each prompt. Where a shell gives them they are the only thing listened to.
// - Otherwise, output that goes quiet: nothing more for `QUIET_MS`. That is not an end (a long
//   step can say nothing for a while), so it is said as quiet, never as finished.
//
// Both are text from the server. All they can do is end a watch the person started, once: a
// session nobody asked about tells nothing, whatever it sends. Only the mark's first letter is
// read, so the command line and the exit status some shells put after it go nowhere.

/** How long a session says nothing before it counts as quiet. */
export const QUIET_MS = 30_000;

/** How a watched session's work was seen to end. */
export type Finish = "finished" | "quiet";

/** The mark an OSC 133 report holds; `null` for one that is not used here. */
export type ShellMark = "prompt" | "started" | "ended";

export function shellMark(data: string): ShellMark | null {
  // `C`, or `C;` and options after it.
  if (data.length > 1 && data[1] !== ";") return null;
  switch (data[0]) {
    case "A":
      return "prompt";
    case "C":
      return "started";
    case "D":
      return "ended";
    default:
      return null;
  }
}

/** What a watch needs of its surroundings. `after` runs something later, and returns what stops
 *  it. */
export type FinishPorts = {
  readonly now: () => number;
  readonly after: (ms: number, run: () => void) => () => void;
  readonly finished: (how: Finish) => void;
};

/** Follows one terminal's session, and tells once when what runs in it ends, if asked to. */
export class FinishWatch {
  /** What the marks last said. `unknown` until one comes, as for a shell that gives none. */
  private shell: "unknown" | "prompt" | "running" = "unknown";
  /** The shell says when a command starts or ends, so silence means nothing. */
  private marks = false;
  private watching = false;
  /** The person has the session in front of them: its silence is not news. */
  private inView = false;
  /** When output last came since the watch started; `null` when none has. */
  private lastOutput: number | null = null;
  private stopTimer: (() => void) | null = null;
  private readonly ports: FinishPorts;

  constructor(ports: FinishPorts) {
    this.ports = ports;
  }

  /** An OSC 133 report. A `replayed` one is from the past (a view being rebuilt): it says where
   *  the shell is, and ends nothing. */
  mark(data: string, replayed: boolean): void {
    const mark = shellMark(data);
    if (mark === null) return;
    const was = this.shell;
    this.shell = mark === "started" ? "running" : "prompt";
    if (mark !== "prompt") {
      this.marks = true;
      this.cancelTimer();
    }
    // A shell marks an end again at each empty line entered: with its prompt already there,
    // nothing ended. A prompt alone ends a command only when one was seen to start.
    const ended = mark === "ended" ? was !== "prompt" : mark === "prompt" && was === "running";
    if (ended && !replayed) this.finish("finished");
  }

  /** New output came from the session; never the replay of a view being rebuilt. */
  output(): void {
    if (!this.watching || this.marks) return;
    this.lastOutput = this.ports.now();
    this.arm();
  }

  /** Starts watching, or stops. */
  watch(on: boolean): void {
    if (on === this.watching) return;
    this.watching = on;
    this.lastOutput = null;
    this.cancelTimer();
  }

  /** The session came in front of the person, or left. */
  look(inView: boolean): void {
    if (inView === this.inView) return;
    this.inView = inView;
    if (inView) {
      this.cancelTimer();
      return;
    }
    // Silence the person already saw is no news; what is left of a shorter one counts.
    if (this.lastOutput !== null && this.ports.now() - this.lastOutput < QUIET_MS) this.arm();
    else this.lastOutput = null;
  }

  /** The terminal is gone. */
  stop(): void {
    this.watch(false);
  }

  /** One timer at a time, however much output comes: it looks at the clock when it ends. */
  private arm(): void {
    if (!this.watching || this.inView || this.marks || this.lastOutput === null || this.stopTimer !== null) return;
    const left = Math.max(0, this.lastOutput + QUIET_MS - this.ports.now());
    this.stopTimer = this.ports.after(left, () => {
      this.stopTimer = null;
      if (this.lastOutput !== null && this.ports.now() - this.lastOutput >= QUIET_MS) this.finish("quiet");
      else this.arm();
    });
  }

  private cancelTimer(): void {
    this.stopTimer?.();
    this.stopTimer = null;
  }

  private finish(how: Finish): void {
    if (!this.watching) return;
    this.watch(false);
    this.ports.finished(how);
  }
}
