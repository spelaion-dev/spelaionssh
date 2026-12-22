// Split panes (SSH-40, WORK-2), as logic that needs no window. Every pane is a tab of its own
// (`Tab`, one session each); a tab of the strip that is split is a group: its first pane, the
// leader, is the one the strip lists, and the group holds the layout of every pane, which one
// has the focus and whether it fills the tab. Panes that are not leaders come after every
// leader in `Tabs.tabs`, so the strip is the leaders in order.

/** `row`: side by side, a vertical divider; `column`: one above the other. */
export type Direction = "row" | "column";

export type Layout =
  | { readonly kind: "pane"; readonly id: number }
  | {
      readonly kind: "split";
      readonly direction: Direction;
      readonly children: readonly Layout[];
      /** Each child's share, adding up to 1. */
      readonly sizes: readonly number[];
    };

export type Group = {
  readonly layout: Layout;
  /** The pane that takes the keys, and names the tab in the strip. */
  readonly focused: number;
  /** The focused pane fills the tab over the others. */
  readonly zoomed: boolean;
};

/** Each split tab's group, by its leader's id. */
export type Groups = ReadonlyMap<number, Group>;

export type Side = "left" | "right" | "up" | "down";

/** The smallest share a pane keeps when panes are resized. */
export const MIN_SHARE = 0.1;

export function paneIds(layout: Layout): number[] {
  return layout.kind === "pane" ? [layout.id] : layout.children.flatMap(paneIds);
}

/** The leader of the group pane `id` is in; `id` itself when it is in none. */
export function leaderOf(groups: Groups, id: number): number {
  for (const [leader, group] of groups) if (paneIds(group.layout).includes(id)) return leader;
  return id;
}

/** Every pane of the tab whose leader is `leader`, in layout order. */
export function panesOf(groups: Groups, leader: number): number[] {
  const group = groups.get(leader);
  return group ? paneIds(group.layout) : [leader];
}

/** The panes the strip does not list: every pane of a group but its leader. */
export function followers(groups: Groups): Set<number> {
  const ids = new Set<number>();
  for (const [leader, group] of groups) for (const id of paneIds(group.layout)) if (id !== leader) ids.add(id);
  return ids;
}

/** The pane of `leader`'s tab that has the focus. */
export function focusedOf(groups: Groups, leader: number): number {
  return groups.get(leader)?.focused ?? leader;
}

function even(n: number): number[] {
  return Array.from({ length: n }, () => 1 / n);
}

/** `layout` with pane `id` split in `direction`, `added` after it, sharing its room in half. A
 *  split in the direction of its parent becomes one more child of that parent. */
export function splitLayout(layout: Layout, id: number, direction: Direction, added: number): Layout {
  if (layout.kind === "pane") {
    return layout.id === id
      ? { kind: "split", direction, children: [layout, { kind: "pane", id: added }], sizes: [0.5, 0.5] }
      : layout;
  }
  const index = layout.children.findIndex((child) => child.kind === "pane" && child.id === id);
  if (index >= 0 && layout.direction === direction) {
    const half = (layout.sizes[index] ?? 0) / 2;
    const children = [...layout.children];
    children.splice(index + 1, 0, { kind: "pane", id: added });
    const sizes = [...layout.sizes];
    sizes.splice(index, 1, half, half);
    return { ...layout, children, sizes };
  }
  return { ...layout, children: layout.children.map((child) => splitLayout(child, id, direction, added)) };
}

/** `layout` without pane `id`: its room goes to its neighbours; a split left with one child
 *  becomes that child. `null` when nothing is left. */
export function removeFromLayout(layout: Layout, id: number): Layout | null {
  if (layout.kind === "pane") return layout.id === id ? null : layout;
  const kept: Layout[] = [];
  const sizes: number[] = [];
  layout.children.forEach((child, index) => {
    const next = removeFromLayout(child, id);
    if (next) {
      kept.push(next);
      sizes.push(layout.sizes[index] ?? 0);
    }
  });
  if (kept.length === 0) return null;
  if (kept.length === 1) return kept[0] ?? null;
  const total = sizes.reduce((sum, size) => sum + size, 0) || 1;
  return { ...layout, children: kept, sizes: sizes.map((size) => size / total) };
}

/** A length in a tab: a share of the tab's own, from 0 to 1, and a number of the gaps between
 *  two panes (`--space-sm`). */
export type Length = { readonly share: number; readonly gaps: number };
export type Box = { readonly x: Length; readonly y: Length; readonly w: Length; readonly h: Length };

/** A pane or a divider of a split tab, and where it is drawn (SSH-290). `key` is what React
 *  tells it apart by: a pane's never changes, whatever the layout does around it. */
export type Place =
  | { readonly kind: "pane"; readonly key: string; readonly id: number; readonly box: Box }
  | {
      readonly kind: "divider";
      readonly key: string;
      readonly box: Box;
      readonly direction: Direction;
      /** The split it resizes, by child indexes from the top, and the child it comes after. */
      readonly path: readonly number[];
      readonly index: number;
      readonly sizes: readonly number[];
      /** The split's length on its axis, which its sizes share. */
      readonly along: Length;
    };

const NOTHING: Length = { share: 0, gaps: 0 };
const WHOLE: Length = { share: 1, gaps: 0 };
const GAP: Length = { share: 0, gaps: 1 };
const plus = (a: Length, b: Length): Length => ({ share: a.share + b.share, gaps: a.gaps + b.gaps });
const minus = (a: Length, b: Length): Length => ({ share: a.share - b.share, gaps: a.gaps - b.gaps });
const times = (a: Length, by: number): Length => ({ share: a.share * by, gaps: a.gaps * by });

/** Every pane and divider of `layout` as one flat list, in reading order. Flat, because a pane
 *  drawn inside its split would move in React's tree each time a split around it opened or
 *  closed, and its terminal would be attached and rebuilt again (ADR-020). Each child of a
 *  split takes its share of it, and gives up the gap after it, where its divider is. */
export function placed(layout: Layout, path: readonly number[] = [], area: Box = { x: NOTHING, y: NOTHING, w: WHOLE, h: WHOLE }): Place[] {
  if (layout.kind === "pane") return [{ kind: "pane", key: `pane-${layout.id}`, id: layout.id, box: area }];
  const { direction, sizes } = layout;
  const row = direction === "row";
  const along = row ? area.w : area.h;
  let start = row ? area.x : area.y;
  return layout.children.flatMap((child, index) => {
    const room = times(along, sizes[index] ?? 0);
    const next = layout.children[index + 1];
    const size = next === undefined ? room : minus(room, GAP);
    const on = (from: Length, length: Length): Box => (row ? { ...area, x: from, w: length } : { ...area, y: from, h: length });
    const places = placed(child, [...path, index], on(start, size));
    if (next !== undefined) {
      // Named by the pane it comes before: no other divider comes right before that one.
      const key = `divider-${paneIds(next)[0]}`;
      places.push({ kind: "divider", key, box: on(plus(start, size), GAP), direction, path, index, sizes, along });
    }
    start = plus(start, room);
    return places;
  });
}

/** `length` as CSS. */
export function cssLength(length: Length): string {
  return `calc(${length.share * 100}% + ${length.gaps} * var(--space-sm))`;
}

/** Where each pane is, as shares of the tab: `x`, `y`, `w`, `h` from 0 to 1. */
export type Rect = { readonly x: number; readonly y: number; readonly w: number; readonly h: number };

export function rects(layout: Layout): Map<number, Rect> {
  const out = new Map<number, Rect>();
  for (const place of placed(layout)) {
    if (place.kind !== "pane") continue;
    const { x, y, w, h } = place.box;
    out.set(place.id, { x: x.share, y: y.share, w: w.share, h: h.share });
  }
  return out;
}

/** The pane next to `from` on `side`: the one whose edge touches it and overlaps it most;
 *  `null` at the tab's edge. */
export function neighbour(layout: Layout, from: number, side: Side): number | null {
  const all = rects(layout);
  const here = all.get(from);
  if (!here) return null;
  const near = (a: number, b: number) => Math.abs(a - b) < 1e-6;
  let best: { id: number; overlap: number } | null = null;
  for (const [id, rect] of all) {
    if (id === from) continue;
    const touches =
      side === "left"
        ? near(rect.x + rect.w, here.x)
        : side === "right"
          ? near(rect.x, here.x + here.w)
          : side === "up"
            ? near(rect.y + rect.h, here.y)
            : near(rect.y, here.y + here.h);
    if (!touches) continue;
    const overlap =
      side === "left" || side === "right"
        ? Math.min(rect.y + rect.h, here.y + here.h) - Math.max(rect.y, here.y)
        : Math.min(rect.x + rect.w, here.x + here.w) - Math.max(rect.x, here.x);
    if (overlap > 1e-6 && (!best || overlap > best.overlap)) best = { id, overlap };
  }
  return best?.id ?? null;
}

/** `layout` with panes `a` and `b` in each other's place. */
export function swapped(layout: Layout, a: number, b: number): Layout {
  if (layout.kind === "pane") {
    if (layout.id === a) return { kind: "pane", id: b };
    if (layout.id === b) return { kind: "pane", id: a };
    return layout;
  }
  return { ...layout, children: layout.children.map((child) => swapped(child, a, b)) };
}

/** `layout` with the split closest to pane `id` along `side`'s axis moved by `step` toward
 *  `side`: right or down grows the pane, left or up shrinks it. No pane gets less than
 *  `MIN_SHARE` of its split. */
export function resized(layout: Layout, id: number, side: Side, step = 0.05): Layout {
  const direction: Direction = side === "left" || side === "right" ? "row" : "column";
  const grow = side === "right" || side === "down" ? step : -step;
  const walk = (node: Layout): { layout: Layout; done: boolean } => {
    if (node.kind === "pane") return { layout: node, done: false };
    for (const [index, child] of node.children.entries()) {
      if (!paneIds(child).includes(id)) continue;
      const inner = walk(child);
      if (inner.done) {
        const children = [...node.children];
        children[index] = inner.layout;
        return { layout: { ...node, children }, done: true };
      }
      if (node.direction !== direction) return { layout: node, done: false };
      // The divider after this child, or before it when it is the last.
      const other = index + 1 < node.children.length ? index + 1 : index - 1;
      const sizes = [...node.sizes];
      const mine = (sizes[index] ?? 0) + (other > index ? grow : -grow);
      const theirs = (sizes[other] ?? 0) - (other > index ? grow : -grow);
      if (mine < MIN_SHARE || theirs < MIN_SHARE) return { layout: node, done: true };
      sizes[index] = mine;
      sizes[other] = theirs;
      return { layout: { ...node, sizes }, done: true };
    }
    return { layout: node, done: false };
  };
  return walk(layout).layout;
}

/** The split at `path` (child indexes from the top) with these sizes, kept above `MIN_SHARE`. */
export function withSizes(layout: Layout, path: readonly number[], sizes: readonly number[]): Layout {
  if (layout.kind === "pane") return layout;
  const [first, ...rest] = path;
  if (first === undefined) {
    if (sizes.length !== layout.children.length || sizes.some((size) => size < MIN_SHARE)) return layout;
    const total = sizes.reduce((sum, size) => sum + size, 0);
    return { ...layout, sizes: sizes.map((size) => size / total) };
  }
  const children = layout.children.map((child, index) => (index === first ? withSizes(child, rest, sizes) : child));
  return { ...layout, children };
}

/** `ids` as an even grid: rows of as many columns as the square root says, the last row taking
 *  what is left. */
export function tiled(ids: readonly number[]): Layout {
  const first = ids[0];
  if (first === undefined) throw new Error("a grid needs a pane");
  if (ids.length === 1) return { kind: "pane", id: first };
  const columns = Math.ceil(Math.sqrt(ids.length));
  const rows: Layout[] = [];
  for (let start = 0; start < ids.length; start += columns) {
    const row = ids.slice(start, start + columns).map((id): Layout => ({ kind: "pane", id }));
    rows.push(row.length === 1 && row[0] ? row[0] : { kind: "split", direction: "row", children: row, sizes: even(row.length) });
  }
  return rows.length === 1 && rows[0] ? rows[0] : { kind: "split", direction: "column", children: rows, sizes: even(rows.length) };
}
