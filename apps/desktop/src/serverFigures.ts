// A server's CPU, memory and disk in the status line (ADR-041, TERM-13): what the line says of
// what the core read, and where the tree's menus say it is on. No window needed, so it is tested
// in scripts/.
import type { FiguresItem, FiguresShownItem, FiguresTargetItem, NoFiguresItem, ServerFiguresItem } from "./bindings";
import type { StateText } from "./sessionState";

/** The figures as the line shows them: each part whole or not at all, and what is said when
 *  they are pointed at. */
export type FiguresLine = {
  readonly parts: readonly StateText[];
  readonly title: StateText;
  /** They are not the server's figures now: paused, or it has none to give. */
  readonly muted: boolean;
};

/** `null` where there is nothing to show: they are off, or nothing is read yet. */
export function figuresLine(shown: ServerFiguresItem | null | undefined, locale: string): FiguresLine | null {
  if (shown == null) return null;
  switch (shown.state) {
    case "starting":
      return null;
    case "reading":
      return withParts(shown.figures, locale, { key: "figures.reported", values: {} }, false);
    case "paused": {
      const time = new Intl.DateTimeFormat(locale, { timeStyle: "short" }).format(new Date(shown.at * 1000));
      return withParts(shown.figures, locale, { key: "figures.paused", values: { time } }, true);
    }
    case "notAvailable":
      return { parts: [{ key: "figures.none", values: {} }], title: { key: whyNone(shown.why), values: {} }, muted: true };
    default: {
      const unknown: never = shown;
      return unknown;
    }
  }
}

function withParts(figures: FiguresItem, locale: string, title: StateText, muted: boolean): FiguresLine | null {
  const parts: StateText[] = [];
  const { cpuPercent, memory, diskPercent } = figures;
  if (cpuPercent != null) parts.push({ key: "figures.cpu", values: { percent: String(cpuPercent) } });
  if (memory != null) {
    parts.push({ key: "figures.memory", values: { used: gigabytes(memory.usedMib, locale), total: gigabytes(memory.totalMib, locale) } });
  }
  if (diskPercent != null) parts.push({ key: "figures.disk", values: { percent: String(diskPercent) } });
  return parts.length === 0 ? null : { parts, title, muted };
}

function gigabytes(mib: number, locale: string): string {
  return new Intl.NumberFormat(locale, { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(mib / 1024);
}

function whyNone(why: NoFiguresItem): string {
  switch (why) {
    case "noSftp":
      return "figures.noSftp";
    case "noProc":
      return "figures.noProc";
    case "noFreeSession":
      return "figures.noFreeSession";
    case "noAnswer":
      return "figures.noAnswer";
    default: {
      const unknown: never = why;
      return unknown;
    }
  }
}

/** `current` with what a session shows now; `null`, when it shows none. */
export function withFigures(
  current: ReadonlyMap<number, ServerFiguresItem>,
  session: number,
  shown: ServerFiguresItem | null,
): ReadonlyMap<number, ServerFiguresItem> {
  if (shown === null && !current.has(session)) return current;
  const next = new Map(current);
  if (shown === null) next.delete(session);
  else next.set(session, shown);
  return next;
}

/** Whether the figures are on for `target`, as the core found the nearest entry. */
export function showsFigures(shown: FiguresShownItem, target: FiguresTargetItem): boolean {
  switch (target.kind) {
    case "server":
      return shown.servers.some((key) => key.id === target.key.id && key.folder === target.key.folder);
    case "folder":
      return shown.folders.some((folder) => folder.path === target.folder.path && folder.team === target.folder.team);
    default: {
      const unknown: never = target;
      return unknown;
    }
  }
}
