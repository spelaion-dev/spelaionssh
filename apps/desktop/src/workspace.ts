// The workspace to restore (SSH-46, WORK-6), as logic that needs no window: a window's tabs as
// the core saves them, and the tabs a saved window comes back as, each waiting to connect.
// Whether they connect by themselves is the core's to say (`RestoredWindowItem.connect`).
import type { SavedLayoutItem_Deserialize, SavedLayoutItem_Serialize, SavedWindowItem_Deserialize, SavedWindowItem_Serialize } from "./bindings";
import type { FilesSizes } from "./filesPanel.ts";
import { type Connection, type ConnectionKey, isLocalShellTab, NO_TABS, opened, sameKey, type Tab, type Tabs } from "./connections.ts";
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

/** Servers at other paths now, as one announcement of the core says them. */
export type Moves = readonly { readonly from: ConnectionKey; readonly to: ConnectionKey }[];

/** The moves a window has heard since it started, in order, and the registration of the listener
 *  that hears them. */
export type MovesHeard = { readonly listening: Promise<unknown>; readonly moves: readonly Moves[] };

/** Where the server that was at `key` is after `moves`. */
function movedKey(key: ConnectionKey, moves: readonly Moves[]): ConnectionKey {
  return moves.reduce((now, batch) => batch.find((move) => sameKey(move.from, now))?.to ?? now, key);
}

/** The tabs a saved window comes back as, each pane waiting to connect, with ids from
 *  `newId`; its servers are looked for where `moves` left them. A pane whose connection is not in `connections` any more is left out. Each split
 *  tab's leader is its first pane. */
export function restoredTabs(saved: SavedWindowItem_Serialize, connections: readonly Connection[], newId: () => number, moves: readonly Moves[] = []): Tabs {
  let result: Tabs = NO_TABS;
  const leaders: Tab[] = [];
  const panes: Tab[] = [];
  const groups = new Map(NO_TABS.groups);
  let active: number | null = null;
  saved.tabs.forEach((tab, index) => {
    // Panes whose connection is gone are left out first; the rest get their tabs.
    const made = new Map<Extract<RestoredLayout, { kind: "pane" }>, Tab>();
    for (const pane of savedPanes(tab.layout)) {
      const key = movedKey(pane.key, moves);
      const connection = connections.find((candidate) => sameKey(candidate.key, key));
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

/**
 * Brings back a window's saved tabs while servers may be moving. The saved layout has the paths it
 * was saved with, so every move heard since (`heard.moves`, in order) is applied to it before its
 * servers are looked for: one looked for at its old path would be left out, or would be another
 * server that took that path.
 *
 * The layout is asked for once `heard.listening` has registered, and the servers are listed again
 * when one moved while the list was on its way. `put` gets the tabs with no wait after the last
 * look at the moves: the next one heard finds them there. `read` and `list` give `null` when the
 * core refuses or has nothing, which brings back nothing.
 */
export async function restoreWindow<R extends { readonly window: SavedWindowItem_Serialize }>(
  heard: MovesHeard,
  read: () => Promise<R | null>,
  list: () => Promise<readonly Connection[] | null>,
  newId: () => number,
  put: (tabs: Tabs, restored: R) => void,
): Promise<void> {
  await heard.listening;
  const restored = await read();
  if (restored === null || restored.window.tabs.length === 0) return;
  for (;;) {
    const known = heard.moves.length;
    const connections = await list();
    if (connections === null) return;
    if (heard.moves.length !== known) continue;
    put(restoredTabs(restored.window, connections, newId, heard.moves), restored);
    return;
  }
}
