// Draws on a terminal what stands out by the person's rules (TERM-14, SSH-306). `highlight.ts`
// finds it.
//
// xterm.js's decorations change the colors some cells are drawn in and nothing else: the text
// that is copied, searched and kept is the buffer's, and the core, its log, its copy of the
// screen and an agent never hear of this.
//
// - Only the rows in view and a few beyond are looked at, at most once a frame, for at most
//   FRAME_MS and one rule more; what is left waits for a later frame. After a look, nothing is
//   looked at for RESTS times what it took, so a flood of output keeps the time it needs.
// - A cell with colors of the program's own is left as the program drew it, and so is all of the
//   alternate screen (a full-screen program's).
// - A terminal that is not on screen is not looked at.
import type { IBufferLine, IDecoration, IMarker, Terminal } from "@xterm/xterm";
import type { HighlightRuleItem, ToneItem } from "./bindings";
import { type CompiledRule, compileRules, LineScan, type Run } from "./highlight.ts";

/** The time a frame gives to looking for matches. */
const FRAME_MS = 4;
/** How long it waits after a look, in times what the look took: a twentieth of the time at most.
 *  xterm.js then spends a few times as much on the marks (an element each, moved as it scrolls). */
const RESTS = 19;
/** The rows looked at beyond each edge of the view, so a small scroll shows them marked. */
const BEYOND = 5;
/** The most rows of one line joined on each side of the view: a longer line is cut there. */
const MAX_JOINED = 50;
/** The most parts marked in one row. */
const MAX_IN_ROW = 64;
/** The lines whose matches are kept, by their text. */
const MAX_KEPT = 512;

/** What it uses of a terminal. */
export type HighlightedTerminal = Pick<
  Terminal,
  "buffer" | "rows" | "cols" | "registerMarker" | "registerDecoration" | "onWriteParsed" | "onScroll" | "onResize"
>;

/** The colors of each tone, as `#rrggbb`. */
export type ToneColors = Readonly<Record<ToneItem, { readonly background: string; readonly foreground: string }>>;

/** The time in milliseconds, and the next frame: `frame` answers how to call it off. */
export type Clock = { readonly now: () => number; readonly frame: (run: () => void) => () => void };

/** The cells of a row that stand out together. */
type Part = { readonly x: number; readonly width: number; readonly tone: ToneItem };

/** A row as it is marked now. Its marker follows the row as the buffer moves. */
type Painted = { readonly marker: IMarker; readonly text: string; readonly key: string; readonly decorations: readonly IDecoration[] };

/** The rows of one line of output, which wraps over them. */
type Line = { readonly text: string; readonly rows: readonly { readonly y: number; readonly line: IBufferLine; readonly from: number; readonly text: string }[] };

export class Highlighter {
  private readonly term: HighlightedTerminal;
  private readonly clock: Clock;
  private rules: readonly CompiledRule[] = [];
  private colors: ToneColors | null = null;
  private visible = false;
  private painted: Painted[] = [];
  private readonly scans = new Map<string, LineScan>();
  /** Something changed since the last look, or the last look had no time for all of it. */
  private stale = false;
  /** It already looked in this frame: the next look waits for the next one. */
  private looked = false;
  /** When it may look again. */
  private restsUntil = 0;
  private cancelFrame: (() => void) | null = null;
  private readonly subscriptions: readonly { dispose: () => void }[];

  constructor(term: HighlightedTerminal, clock: Clock) {
    this.term = term;
    this.clock = clock;
    this.subscriptions = [
      // Before the output is drawn, so it is never seen unmarked first.
      term.onWriteParsed(() => this.changed(true)),
      term.onScroll(() => this.changed(false)),
      term.onResize(() => {
        // The rows were cut again: what was marked is somewhere else in them.
        this.clear();
        this.changed(true);
      }),
      term.buffer.onBufferChange(() => {
        this.clear();
        this.changed(false);
      }),
    ];
  }

  setRules(rules: readonly HighlightRuleItem[]): void {
    this.rules = compileRules(rules);
    this.scans.clear();
    this.clear();
    this.changed(true);
  }

  setColors(colors: ToneColors): void {
    this.colors = colors;
    this.clear();
    this.changed(true);
  }

  setVisible(visible: boolean): void {
    if (visible === this.visible) return;
    this.visible = visible;
    if (visible) this.changed(true);
    else this.clear();
  }

  dispose(): void {
    this.visible = false;
    this.clear();
    for (const subscription of this.subscriptions) subscription.dispose();
  }

  private get active(): boolean {
    return this.visible && this.rules.length > 0 && this.colors !== null;
  }

  /** Something to look at changed: looks now when it may, else in the next frame. */
  private changed(now: boolean): void {
    if (!this.active) return;
    if (now && !this.looked && this.clock.now() >= this.restsUntil) {
      this.look();
      return;
    }
    this.stale = true;
    this.askFrame();
  }

  private askFrame(): void {
    this.cancelFrame ??= this.clock.frame(() => {
      this.cancelFrame = null;
      this.looked = false;
      if (!this.stale || !this.active) return;
      if (this.clock.now() >= this.restsUntil) this.look();
      else this.askFrame();
    });
  }

  /** Takes every mark away. */
  private clear(): void {
    this.cancelFrame?.();
    this.cancelFrame = null;
    this.stale = false;
    this.looked = false;
    this.restsUntil = 0;
    for (const row of this.painted) unpaint(row);
    this.painted = [];
  }

  private look(): void {
    const start = this.clock.now();
    this.looked = true;
    this.stale = false;
    this.askFrame();
    this.mark(start + FRAME_MS);
    const end = this.clock.now();
    this.restsUntil = end + RESTS * (end - start);
  }

  /** Marks the rows in view, looking for matches until `until`. */
  private mark(until: number): void {
    const buffer = this.term.buffer.active;
    if (buffer.type === "alternate") return;
    const before = new Map<number, Painted>();
    for (const row of this.painted) {
      if (row.marker.isDisposed || before.has(row.marker.line)) unpaint(row);
      else before.set(row.marker.line, row);
    }
    this.painted = [];
    const top = Math.max(buffer.viewportY - BEYOND, 0);
    const bottom = Math.min(buffer.viewportY + this.term.rows + BEYOND, buffer.length) - 1;
    let late = false;
    for (let y = top; y <= bottom; ) {
      const line = this.lineAt(y);
      const last = line.rows[line.rows.length - 1];
      const scan = this.scanOf(line.text);
      while (!scan.done && !late) {
        scan.step();
        late = this.clock.now() >= until;
      }
      if (!scan.done) this.stale = true;
      for (const row of line.rows) {
        if (row.y < top || row.y > bottom) continue;
        const old = before.get(row.y);
        // Not looked at yet: what is marked stays while the line says the same.
        const keep = scan.done ? null : old?.text === line.text;
        if (keep === false) continue;
        const parts = keep === null ? this.partsOf(row, scan.runs) : [];
        const key = parts.map((part) => `${part.x}+${part.width}${part.tone}`).join(" ");
        if (old && (keep === true || old.key === key)) {
          before.delete(row.y);
          this.painted.push(old);
        } else if (parts.length > 0) {
          if (old) unpaint(old);
          before.delete(row.y);
          this.paint(row.y, line.text, key, parts);
        }
      }
      y = Math.max(last?.y ?? y, y) + 1;
    }
    for (const row of before.values()) unpaint(row);
  }

  /** What is known of the matches of a line that says `text`. */
  private scanOf(text: string): LineScan {
    const known = this.scans.get(text);
    if (known) return known;
    if (this.scans.size >= MAX_KEPT) this.scans.clear();
    const scan = new LineScan(this.rules, text);
    this.scans.set(text, scan);
    return scan;
  }

  /** The whole line that row `y` is part of: a match may go on from a row to the next. */
  private lineAt(y: number): Line {
    const buffer = this.term.buffer.active;
    let first = y;
    while (first > 0 && y - first < MAX_JOINED && buffer.getLine(first)?.isWrapped) first -= 1;
    const rows: Line["rows"][number][] = [];
    let text = "";
    for (let at = first; at < buffer.length && at - y <= this.term.rows + MAX_JOINED; at++) {
      const line = buffer.getLine(at);
      if (!line || (at > first && !line.isWrapped)) break;
      const goesOn = buffer.getLine(at + 1)?.isWrapped === true;
      const rowText = line.translateToString(!goesOn, 0, this.term.cols);
      rows.push({ y: at, line, from: text.length, text: rowText });
      text += rowText;
    }
    return { text, rows };
  }

  /** The cells of `row` that `runs` mark, but for the ones with colors of the program's own. */
  private partsOf(row: Line["rows"][number], runs: readonly Run[]): Part[] {
    const parts: { x: number; width: number; tone: ToneItem }[] = [];
    const to = row.from + row.text.length;
    let cells: Cells | null = null;
    const cell = this.term.buffer.active.getNullCell();
    for (const run of runs) {
      if (run.end <= row.from) continue;
      if (run.start >= to) break;
      cells ??= cellsOf(row.line, row.text);
      for (let at = Math.max(run.start - row.from, 0); at < Math.min(run.end - row.from, row.text.length); at++) {
        const x = cells.x(at);
        const last = parts[parts.length - 1];
        // The rest of a character of several code units.
        if (last && x < last.x + last.width) continue;
        const found = row.line.getCell(x, cell);
        if (!found?.isFgDefault() || !found.isBgDefault() || found.isInverse() || found.isInvisible()) continue;
        const width = Math.max(found.getWidth(), 1);
        if (last && last.tone === run.tone && last.x + last.width === x) last.width += width;
        else if (parts.length < MAX_IN_ROW) parts.push({ x, width, tone: run.tone });
        else return parts;
      }
    }
    return parts;
  }

  private paint(y: number, text: string, key: string, parts: readonly Part[]): void {
    const buffer = this.term.buffer.active;
    const { colors } = this;
    if (colors === null) return;
    const marker = this.term.registerMarker(y - buffer.baseY - buffer.cursorY);
    const decorations = parts.flatMap(({ x, width, tone }) => {
      const { background, foreground } = colors[tone];
      const decoration = this.term.registerDecoration({
        marker,
        x,
        width,
        backgroundColor: background,
        foregroundColor: foreground,
        // Under the selection, which is seen over it.
        layer: "bottom",
      });
      return decoration ? [decoration] : [];
    });
    this.painted.push({ marker, text, key, decorations });
  }
}

function unpaint(row: Painted): void {
  for (const decoration of row.decorations) decoration.dispose();
  row.marker.dispose();
}

/** The cell each code unit of a row's text is in. */
type Cells = { readonly x: (at: number) => number };

function cellsOf(line: IBufferLine, text: string): Cells {
  // Latin text with no combining marks: a cell for each.
  if (!/[^\u0000-\u02ff]/.test(text)) return { x: (at) => at };
  const columns: number[] = [];
  for (let x = 0; columns.length < text.length && x < line.length; ) {
    const cell = line.getCell(x);
    const units = Math.max(cell?.getChars().length ?? 0, 1);
    for (let n = 0; n < units; n++) columns.push(x);
    x += Math.max(cell?.getWidth() ?? 1, 1);
  }
  return { x: (at) => columns[at] ?? line.length };
}
