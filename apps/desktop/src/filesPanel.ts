// The files panel beside a terminal and its two lists (SSH-266), as logic that needs no window:
// how wide the panel is, how this machine's list and the server's share it, which columns a
// list has room for, and the window's sizes as the person left them. Pixels are the page's;
// the minimums and the default come from `styles.css`'s tokens, read by the components.
import type { SavedWindowItem_Serialize } from "./bindings";

/** The sizes the person gave the files panel, for every tab of the window; `null` where they
 *  kept the default. Saved with the window's layout, so they come back after a restart. */
export type FilesSizes = {
  /** The panel's width beside the terminal. */
  readonly width: number | null;
  /** This machine's list's share of the panel when both lists show. */
  readonly localShare: number | null;
};

export const DEFAULT_SIZES: FilesSizes = { width: null, localShare: null };

/** How far an arrow key moves a splitter: a share of the room it divides, as the panes' keys. */
export const STEP = 0.05;

/** What a width is clamped in: measured on the page, in pixels. */
export type Room = {
  /** The width the terminal, the splitter and the panel share. */
  readonly total: number;
  /** The splitter's own width. */
  readonly splitter: number;
  readonly minTerminal: number;
  readonly minPanel: number;
  /** The panel's width when the person has not chosen one. */
  readonly defaultWidth: number;
};

/** The narrowest the panel gets: one list, or two and the splitter between them. */
export function minPanelWidth(minList: number, splitter: number, twoLists: boolean): number {
  return twoLists ? 2 * minList + splitter : minList;
}

/** `want` as the panel's width in `room`: never under its minimum nor leaving the terminal
 *  under its own. When the room cannot hold both minimums, each gets its share of what there is,
 *  so neither disappears. */
export function clampedWidth(want: number, room: Room): number {
  const free = Math.max(0, room.total - room.splitter);
  const minimums = room.minPanel + room.minTerminal;
  if (minimums <= 0) return Math.min(Math.max(want, 0), free);
  if (free < minimums) return (free * room.minPanel) / minimums;
  return Math.min(Math.max(want, room.minPanel), free - room.minTerminal);
}

/** The panel's width as shown: the person's, or the default, clamped in `room`. The width kept
 *  is not changed by a window that shrinks, so it comes back when the window grows again. */
export function panelWidth(sizes: FilesSizes, room: Room): number {
  return clampedWidth(sizes.width ?? room.defaultWidth, room);
}

/** The panel's width once its splitter, pressed at `start`, has moved by `moved` pixels: the
 *  panel is on the right, so moving left widens it. */
export function draggedWidth(start: number, moved: number, room: Room): number {
  return clampedWidth(start - moved, room);
}

/** The panel's width after an arrow key: `-1` (left) widens it, `1` (right) narrows it. */
export function steppedWidth(width: number, step: -1 | 1, room: Room): number {
  const free = Math.max(0, room.total - room.splitter);
  return clampedWidth(width - step * STEP * free, room);
}

/** A separator's value for assistive technology, in percent of the room: where it stands, from
 *  the left, and how far it can go each way. */
export type SeparatorValue = { readonly now: number; readonly min: number; readonly max: number };

/** The terminal/panel splitter's value: the terminal's share of the room. */
export function widthSeparator(width: number, room: Room): SeparatorValue {
  const free = Math.max(0, room.total - room.splitter);
  if (free <= 0) return { now: 0, min: 0, max: 0 };
  const percent = (pixels: number) => Math.round((100 * pixels) / free);
  const least = clampedWidth(0, room);
  const most = clampedWidth(free, room);
  return { now: percent(free - width), min: percent(free - most), max: percent(free - least) };
}

/** This machine's list's share of `sides` pixels (its list, the splitter and the server's
 *  list): the person's, or half, kept so that neither list is under `minList`. With no room for
 *  both minimums, half each. */
export function localShare(want: number | null, sides: number, splitter: number, minList: number): number {
  const free = sides - splitter;
  const share = want ?? 0.5;
  if (free <= 0 || free <= 2 * minList) return 0.5;
  const least = minList / free;
  return Math.min(Math.max(share, least), 1 - least);
}

/** The share once the lists' splitter, pressed at share `start`, has moved by `moved` pixels:
 *  moving right widens this machine's list, on the left. */
export function draggedShare(start: number, moved: number, sides: number, splitter: number, minList: number): number {
  const free = sides - splitter;
  return localShare(free > 0 ? start + moved / free : start, sides, splitter, minList);
}

/** The share after an arrow key: `-1` (left) narrows this machine's list, `1` widens it. */
export function steppedShare(share: number, step: -1 | 1, sides: number, splitter: number, minList: number): number {
  return localShare(share + step * STEP, sides, splitter, minList);
}

/** The lists' splitter's value: this machine's list's share, and how far it can go. */
export function shareSeparator(share: number, sides: number, splitter: number, minList: number): SeparatorValue {
  const percent = (part: number) => Math.round(100 * part);
  return {
    now: percent(share),
    min: percent(localShare(0, sides, splitter, minList)),
    max: percent(localShare(1, sides, splitter, minList)),
  };
}

/** How many of a list's columns after the name it has room for, `columns` being their widths
 *  in order (size, modified, permissions): the name keeps `nameMin`, each column takes its
 *  width and a `gap` before it, and `chrome` is the row's padding. Columns go from the right,
 *  so Name is the last one left. */
export function fittingColumns(width: number, columns: readonly number[], nameMin: number, gap: number, chrome: number): number {
  let used = nameMin + chrome;
  let fitting = 0;
  for (const column of columns) {
    used += gap + column;
    if (used > width) break;
    fitting += 1;
  }
  return fitting;
}

/** What a path bar has room for: its tick boxes with their texts, all its controls as icon buttons
 *  (SSH-380), or as many of them as `stay` beside a button whose menu holds the others (SSH-385). */
export type BarForm = { readonly kind: "texts" } | { readonly kind: "icons" } | { readonly kind: "menu"; readonly stay: number };

/** A path bar's room, in pixels: its `width` inside its padding, each tick box with its text
 *  (`texts`), how many other controls it has (`buttons`), an icon button's width (`icon`), the `gap`
 *  between two controls, the path field's own padding and border (`chrome`), past which it has room
 *  for the path, and the width it keeps beside a menu (`path`). */
export type BarRoom = {
  readonly width: number;
  readonly texts: readonly number[];
  readonly buttons: number;
  readonly icon: number;
  readonly gap: number;
  readonly chrome: number;
  readonly path: number;
};

/** Each form of a path bar only where the one before does not fit. */
export function barForm({ width, texts, buttons, icon, gap, chrome, path }: BarRoom): BarForm {
  const all = texts.length + buttons;
  const buttonsTake = buttons * (gap + icon);
  if (texts.reduce((used, text) => used + gap + text, chrome + buttonsTake) < width) return { kind: "texts" };
  if (chrome + all * (gap + icon) < width) return { kind: "icons" };
  // One place is the menu's button's, and at least one control is in its menu.
  const places = Math.floor((width - path) / (gap + icon)) - 1;
  return { kind: "menu", stay: Math.max(0, Math.min(places, all - 1)) };
}

/** A length as a token's computed value gives it (`"520px"`), in pixels; 0 when it is none. */
export function pixels(value: string): number {
  const parsed = Number.parseFloat(value);
  return Number.isFinite(parsed) ? parsed : 0;
}

/** The sizes a saved window comes back with. */
export function restoredSizes(saved: Pick<SavedWindowItem_Serialize, "filesWidth" | "filesLocalShare">): FilesSizes {
  const width = saved.filesWidth;
  const share = saved.filesLocalShare;
  return {
    width: width !== null && Number.isFinite(width) && width > 0 ? width : null,
    localShare: share !== null && Number.isFinite(share) && share > 0 && share < 1 ? share : null,
  };
}

/** The window's sizes, which every files panel of the window reads and the layout saves. */
export type SizesStore = {
  readonly get: () => FilesSizes;
  readonly set: (sizes: FilesSizes) => void;
  /** Calls `listener` on every change; returns what stops it. */
  readonly subscribe: (listener: () => void) => () => void;
};

export function sizesStore(initial: FilesSizes = DEFAULT_SIZES): SizesStore {
  let current = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => current,
    set: (sizes) => {
      if (sizes.width === current.width && sizes.localShare === current.localShare) return;
      current = sizes;
      for (const listener of [...listeners]) listener();
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

/** This window's: each window is a page of its own. */
export const filesSizes = sizesStore();
