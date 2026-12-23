// The workspace to restore (SSH-46, WORK-6), as logic that needs no window: a window's tabs as
// the core saves them, and the tabs a saved window comes back as, each waiting to connect.
// Whether they connect by themselves is the core's to say (`RestoredWindowItem.connect`).
import type {
  ConnectionsMoved_Serialize,
  RestoredWindowItem_Serialize,
  SavedLayoutItem_Deserialize,
  SavedLayoutItem_Serialize,
  SavedWindowItem_Deserialize,
  SavedWindowItem_Serialize,
} from "./bindings";
import type { FilesSizes } from "./filesPanel.ts";
import { type Connection, isLocalShellTab, NO_TABS, opened, sameKey, type Tab, type Tabs, withMovedServers } from "./connections.ts";
import { followers, type Layout, paneIds } from "./panes.ts";

/** A layout the page sends to be saved. */
type SavedLayout = SavedLayoutItem_Deserialize;
/** A layout the core gives back at start. */
type RestoredLayout = SavedLayoutItem_Serialize;

/** `layout` with only the panes `keep` says yes to; a split left with one child becomes that
 *  child, and the shares of those left are made to add up to 1 again. `null`: none is left. */
function pruned<P>(layout: Layout, keep: (id: number) => P | null, pane: (id: number, kept: P) => SavedLayout): SavedLayout | null {
  if (layout.kind === "pane") {
    const kept = keep(layout.id);
    return kept === null ? null : pane(layout.id, kept);
  }
  const children: SavedLayout[] = [];
  const sizes: number[] = [];
  layout.children.forEach((child, index) => {
    const left = pruned(child, keep, pane);
    if (left !== null) {
      children.push(left);
      sizes.push(layout.sizes[index] ?? 0);
    }
  });
  const first = children[0];
  if (first === undefined) return null;
  if (children.length === 1) return first;
  const total = sizes.reduce((sum, size) => sum + size, 0);
  return {
    kind: "split",
    direction: layout.direction,
    children,
    sizes: sizes.map((size) => (total > 0 ? size / total : 1 / sizes.length)),
  };
}

/** The panes of a saved layout, in order. */
function savedPanes(layout: RestoredLayout): Array<Extract<RestoredLayout, { kind: "pane" }>> {
  return layout.kind === "pane" ? [layout] : layout.children.flatMap(savedPanes);
}

/** A window's tabs as the core saves them: each strip tab's panes by connection, the focused
 *  pane, whether it fills the tab, the tab in front, and the sizes of its files panel (SSH-266). A quick connection is not saved (no
 *  file holds it, CONN-5), nor a container's or a pod's session opened from a panel (its
 *  connection would come back as the host's), nor a local shell tab's own shell (SSH-108: it
 *  opens again from the command, never by itself): its pane is left out, and a tab of only such
 *  panes too. */
export function savedOf(tabs: Tabs, files: FilesSizes): SavedWindowItem_Deserialize {
  const others = followers(tabs.groups);
  const byId = new Map(tabs.tabs.map((tab) => [tab.id, tab]));
  const keep = (id: number): Tab | null => {
    const tab = byId.get(id);
    return tab && tab.quick === null && tab.container === null && tab.pod === null && !isLocalShellTab(tab) ? tab : null;
  };
  const pane = (_id: number, tab: Tab): SavedLayout => ({ kind: "pane", key: tab.key, customName: tab.customName });
  const saved: SavedWindowItem_Deserialize["tabs"] = [];
  let active: number | null = null;
  for (const leader of tabs.tabs.filter((tab) => !others.has(tab.id))) {
    const group = tabs.groups.get(leader.id);
    const layout = pruned(group?.layout ?? { kind: "pane", id: leader.id }, keep, pane);
    if (layout === null) continue;
    const kept = paneIds(group?.layout ?? { kind: "pane", id: leader.id }).filter((id) => keep(id) !== null);
    const focused = Math.max(kept.indexOf(group?.focused ?? leader.id), 0);
    if (tabs.active === leader.id) active = saved.length;
    saved.push({ layout, focused, zoomed: group?.zoomed ?? false });
  }
  return { tabs: saved, active, filesWidth: files.width, filesLocalShare: files.localShare };
}

/** The tabs a saved window comes back as, each pane waiting to connect, with ids from
 *  `newId`; A pane whose connection is not in `connections` any more is left out. Each split
 *  tab's leader is its first pane. */
export function restoredTabs(saved: SavedWindowItem_Serialize, connections: readonly Connection[], newId: () => number): Tabs {
  let result: Tabs = NO_TABS;
  const leaders: Tab[] = [];
  const panes: Tab[] = [];
  const groups = new Map(NO_TABS.groups);
  let active: number | null = null;
  saved.tabs.forEach((tab, index) => {
    // Panes whose connection is gone are left out first; the rest get their tabs.
    const made = new Map<Extract<RestoredLayout, { kind: "pane" }>, Tab>();
    for (const pane of savedPanes(tab.layout)) {
      const connection = connections.find((candidate) => sameKey(candidate.key, pane.key));
      if (!connection) continue;
      const opening = opened(NO_TABS, connection, newId()).tabs[0];
      if (opening) made.set(pane, { ...opening, session: { kind: "waiting" }, customName: pane.customName ?? null });
    }
    const layout = toLayout(tab.layout, made);
    if (layout === null) return;
    const ids = paneIds(layout);
    const tabsOfLayout = ids.map((id) => [...made.values()].find((candidate) => candidate.id === id)).filter((t): t is Tab => t !== undefined);
    const [leader, ...rest] = tabsOfLayout;
    if (!leader) return;
    leaders.push(leader);
    panes.push(...rest);
    if (layout.kind === "split") {
      const focused = ids[Math.min(tab.focused, ids.length - 1)] ?? leader.id;
      groups.set(leader.id, { layout, focused, zoomed: tab.zoomed });
    }
    if (saved.active === index) active = leader.id;
  });
  result = { ...NO_TABS, tabs: [...leaders, ...panes], active: active ?? leaders[0]?.id ?? null, groups };
  return result;
}

/** A saved layout as the page's, with each pane's tab id; `null` when no pane is left. */
function toLayout(layout: RestoredLayout, made: ReadonlyMap<Extract<RestoredLayout, { kind: "pane" }>, Tab>): Layout | null {
  if (layout.kind === "pane") {
    const tab = made.get(layout);
    return tab ? { kind: "pane", id: tab.id } : null;
  }
  const children: Layout[] = [];
  const sizes: number[] = [];
  layout.children.forEach((child, index) => {
    const left = toLayout(child, made);
    if (left !== null) {
      children.push(left);
      sizes.push(layout.sizes[index] ?? 0);
    }
  });
  const first = children[0];
  if (first === undefined) return null;
  if (children.length === 1) return first;
  const total = sizes.reduce((sum, size) => sum + size, 0);
  return {
    kind: "split",
    direction: layout.direction,
    children,
    sizes: sizes.map((size) => (total > 0 ? size / total : 1 / sizes.length)),
  };
}

/** The panes of `tabs` that wait to connect, in order. */
export function waitingPanes(tabs: Tabs): Tab[] {
  return tabs.tabs.filter((tab) => tab.session.kind === "waiting");
}

/** The moves of servers a window hears, and which of them its restored tabs have already. */
export class WindowMoves {
  /** The registration of the listener that hears them. */
  listening: Promise<unknown> = Promise.resolve();
  private readonly heard: ConnectionsMoved_Serialize[] = [];
  /** The tabs that came back, and the last move they had then. */
  private back: { readonly ids: ReadonlySet<number>; readonly last: number } = { ids: new Set(), last: 0 };

  /** A move was heard: what it does to the window's tabs. One the restored tabs had already, whose
   *  news came later than they did, is for the others alone. */
  hear(moved: ConnectionsMoved_Serialize): (tabs: Tabs) => Tabs {
    this.heard.push(moved);
    const { ids, last } = this.back;
    return (tabs) => withMovedServers(tabs, moved.moves, moved.number > last ? undefined : ids);
  }

  /** The restored `tabs`, which have the moves up to `last`: with the later ones heard so far. */
  restored(tabs: Tabs, last: number): Tabs {
    this.back = { ids: new Set(tabs.tabs.map((tab) => tab.id)), last };
    return this.heard.filter((moved) => moved.number > last).reduce((now, moved) => withMovedServers(now, moved.moves), tabs);
  }
}

/**
 * Brings back a window's saved tabs while servers may be moving. The core answers the layout and
 * its servers as they are at one moment, with the last move they have; the window's own listener
 * tells the later ones (`WindowMoves`). It asks once that listener has registered, so every move
 * is in the answer or heard, and each is applied once: a tab never comes back on another server
 * that took its old path.
 *
 * `read` gives `null` when the core refuses or has nothing, which brings back nothing. `put` gets
 * the tabs with no wait after the last look at the moves: the next one heard finds them there.
 */
export async function restoreWindow(
  moves: WindowMoves,
  read: () => Promise<RestoredWindowItem_Serialize | null>,
  newId: () => number,
  put: (tabs: Tabs, restored: RestoredWindowItem_Serialize) => void,
): Promise<void> {
  await moves.listening;
  const restored = await read();
  if (restored === null || restored.window.tabs.length === 0) return;
  put(moves.restored(restoredTabs(restored.window, restored.connections, newId), restored.moves), restored);
}
