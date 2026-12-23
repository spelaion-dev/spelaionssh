// Opening several servers at once (SSH-138, WORK-10), the parts that need no window: which
// servers a folder or the filter opens, when that asks first, the tabs or the grid they open
// in, starting their sessions a few at a time, a grid's rows and columns, and gathering tabs
// into a grid or spreading a grid into tabs with every session kept. The core opens each
// session and holds the input groups; nothing here connects anything.
import type { SessionStateItem } from "./bindings";
import { addedTab, type Connection, keyText, NO_TABS, opened, type Tab, type Tabs } from "./connections.ts";
import { focusedOf, followers, type Layout, paneIds, panesOf, rects, tiled } from "./panes.ts";
import type { Folder } from "./tree.ts";

/** How many sessions are started at the same time: the rest wait for one of them to end its
 *  connecting, so a host that fails or a question waiting holds only its own pane. */
export const OPEN_AT_ONCE = 4;

/** As tabs, one each, or as a grid of panes in one tab. */
export type OpenAs = "tabs" | "grid";

/** What "open these" was asked for: the servers, how, and whether they type together. */
export type OpenMany = { readonly servers: readonly Connection[]; readonly as: OpenAs; readonly group: boolean };

/** Every server of `folder` and of the folders inside it, in the order the tree shows them:
 *  each folder's folders first, then its servers. */
export function serversUnder(folder: Folder): Connection[] {
  return [...folder.folders.flatMap(serversUnder), ...folder.servers];
}

/** The servers that open in a terminal, once each: one whose file does not load, or that opens
 *  in its own tool instead of a terminal, is left out. */
export function openable(connections: readonly Connection[], opensInTool: (connection: Connection) => boolean): Connection[] {
  const seen = new Set<string>();
  return connections.filter((connection) => {
    const key = keyText(connection.key);
    if (seen.has(key) || connection.listing.kind !== "server" || opensInTool(connection)) return false;
    seen.add(key);
    return true;
  });
}

/** Whether opening `count` servers asks first: above the number the settings say. */
export function asksBeforeOpening(count: number, askAbove: number): boolean {
  return count > askAbove;
}

/** The tab a connection opens in, as tab `id`, its session still opening. */
function openingTab(connection: Connection, id: number): Tab {
  const tab = opened(NO_TABS, connection, id).tabs[0];
  if (!tab) throw new Error("a connection opens a tab");
  return tab;
}

/** `connections` opened at once, each as tab `ids[i]`, their sessions still opening: as tabs
 *  after the others, or as one tab whose panes are an even grid. The first of them comes to the
 *  front with the focus. */
export function openedMany(tabs: Tabs, connections: readonly Connection[], ids: readonly number[], as: OpenAs): Tabs {
  const panes = connections.map((connection, index) => openingTab(connection, ids[index] ?? -1));
  const [first, ...rest] = panes;
  if (!first) return tabs;
  switch (as) {
    case "tabs": {
      const added = panes.reduce((acc, pane) => addedTab(acc, pane), tabs);
      return { ...added, active: first.id };
    }
    case "grid": {
      const added = addedTab(tabs, first);
      if (rest.length === 0) return added;
      const groups = new Map(added.groups).set(first.id, { layout: tiled(panes.map((pane) => pane.id)), focused: first.id, zoomed: false });
      return { ...added, tabs: [...added.tabs, ...rest], groups };
    }
    default: {
      const unknown: never = as;
      return unknown;
    }
  }
}

/** Whether a session's connecting is over, as the core says: connected, or failed, ended or
 *  closed. One still connecting (or waiting for a question's answer) holds its turn. */
export function settled(state: SessionStateItem): boolean {
  return state.state !== "connecting";
}

/** Runs `run` on every item, at most `atOnce` at a time, in order: each one that ends lets the
 *  next start. One that fails does not stop the others. */
export async function inTurns<T>(items: readonly T[], atOnce: number, run: (item: T) => Promise<void>): Promise<void> {
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const item = items[next] as T;
      next += 1;
      try {
        await run(item);
      } catch {
        // The item says why itself (its pane); the others go on.
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(Math.max(1, atOnce), items.length) }, worker));
}

/** The panes of pane `id`'s row: every pane level with its middle, from left to right. */
export function rowOf(layout: Layout, id: number): number[] {
  return lineOf(layout, id, "row");
}

/** The panes of pane `id`'s column: every pane level with its middle, from top to bottom. */
export function columnOf(layout: Layout, id: number): number[] {
  return lineOf(layout, id, "column");
}

function lineOf(layout: Layout, id: number, line: "row" | "column"): number[] {
  const all = rects(layout);
  const here = all.get(id);
  if (!here) return [];
  const middle = line === "row" ? here.y + here.h / 2 : here.x + here.w / 2;
  const across = (rect: { x: number; y: number; w: number; h: number }) => (line === "row" ? rect.x : rect.y);
  return paneIds(layout)
    .filter((pane) => {
      const rect = all.get(pane);
      if (!rect) return false;
      const [start, size] = line === "row" ? [rect.y, rect.h] : [rect.x, rect.w];
      return start <= middle && middle < start + size;
    })
    .sort((a, b) => across(all.get(a) ?? here) - across(all.get(b) ?? here));
}

/** Every tab of the strip gathered into tab `leader`, as an even grid: its own panes first,
 *  then the others' in the strip's order. Sessions are kept; only where they show changes. */
export function gathered(tabs: Tabs, leader: number): Tabs {
  const others = followers(tabs.groups);
  const strip = tabs.tabs.filter((tab) => !others.has(tab.id)).map((tab) => tab.id);
  if (strip.length < 2 || !strip.includes(leader)) return tabs;
  const order = [leader, ...strip.filter((id) => id !== leader)];
  const ids = order.flatMap((id) => panesOf(tabs.groups, id));
  const byId = new Map(tabs.tabs.map((tab) => [tab.id, tab]));
  const leaderTab = byId.get(leader);
  if (!leaderTab) return tabs;
  const rest = ids.filter((id) => id !== leader).flatMap((id) => byId.get(id) ?? []);
  const groups = new Map([[leader, { layout: tiled(ids), focused: focusedOf(tabs.groups, leader), zoomed: false }]]);
  return { ...tabs, tabs: [leaderTab, ...rest], active: leader, groups };
}

/** Tab `leader`'s panes spread into tabs of their own, in the grid's order, where the tab was;
 *  the pane that had the focus comes to the front. Sessions are kept. */
export function spread(tabs: Tabs, leader: number): Tabs {
  const group = tabs.groups.get(leader);
  if (!group) return tabs;
  const ids = paneIds(group.layout);
  const others = followers(tabs.groups);
  const byId = new Map(tabs.tabs.map((tab) => [tab.id, tab]));
  const strip = tabs.tabs
    .filter((tab) => !others.has(tab.id))
    .flatMap((tab) => (tab.id === leader ? ids.flatMap((id) => byId.get(id) ?? []) : [tab]));
  const rest = tabs.tabs.filter((tab) => others.has(tab.id) && !ids.includes(tab.id));
  const groups = new Map(tabs.groups);
  groups.delete(leader);
  return { ...tabs, tabs: [...strip, ...rest], active: group.focused, groups };
}
