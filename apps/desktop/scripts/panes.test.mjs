// Split panes (src/panes.ts and the pane-aware tabs of src/connections.ts, SSH-40).
import assert from "node:assert/strict";
import { test } from "node:test";
import { closed, focusedPane, NO_TABS, opened, splitTab, stripTabs, withGroup } from "../src/connections.ts";
import { leaderOf, neighbour, paneIds, rects, removeFromLayout, resized, splitLayout, swapped, tiled, withSizes } from "../src/panes.ts";
import { cycled, duplicated, moved } from "../src/tabs.ts";

const server = (id, name) => ({ key: { folder: null, id }, listing: { kind: "server", name, description: null, protocol: "ssh", host: id } });
const pane = (id, name = `P${id}`) => ({ ...opened(NO_TABS, server(name, name), id).tabs[0] });
const leaf = (id) => ({ kind: "pane", id });

test("a pane splits beside or below; the same direction adds a sibling sharing the pane's room", () => {
  let layout = splitLayout(leaf(1), 1, "row", 2);
  assert.deepEqual(layout, { kind: "split", direction: "row", children: [leaf(1), leaf(2)], sizes: [0.5, 0.5] });
  layout = splitLayout(layout, 2, "row", 3);
  assert.deepEqual(layout.sizes, [0.5, 0.25, 0.25]);
  layout = splitLayout(layout, 1, "column", 4);
  assert.deepEqual(paneIds(layout), [1, 4, 2, 3]);
  const r = rects(layout);
  assert.deepEqual(r.get(4), { x: 0, y: 0.5, w: 0.5, h: 0.5 });
  assert.deepEqual(r.get(3), { x: 0.75, y: 0, w: 0.25, h: 1 });
});

test("a pane removed gives its room to the others, and a split of one becomes that one", () => {
  const layout = splitLayout(splitLayout(leaf(1), 1, "row", 2), 2, "row", 3);
  const without = removeFromLayout(layout, 2);
  assert.deepEqual(without, { kind: "split", direction: "row", children: [leaf(1), leaf(3)], sizes: [2 / 3, 1 / 3] });
  assert.deepEqual(removeFromLayout(removeFromLayout(without, 3), 9), leaf(1));
  assert.equal(removeFromLayout(leaf(1), 1), null);
});

test("the keyboard moves the focus to the pane on that side, and nowhere past the edge", () => {
  // 1 | 2 over 3
  const layout = splitLayout(splitLayout(leaf(1), 1, "row", 2), 2, "column", 3);
  assert.equal(neighbour(layout, 1, "right"), 2);
  assert.equal(neighbour(layout, 3, "left"), 1);
  assert.equal(neighbour(layout, 2, "down"), 3);
  assert.equal(neighbour(layout, 3, "up"), 2);
  assert.equal(neighbour(layout, 1, "left"), null);
  assert.equal(neighbour(layout, 2, "right"), null);
});

test("resizing moves the nearest divider on that axis, never below the smallest share", () => {
  const layout = splitLayout(leaf(1), 1, "row", 2);
  const grown = resized(layout, 1, "right");
  assert.deepEqual(grown.sizes.map((s) => Math.round(s * 100)), [55, 45]);
  assert.deepEqual(resized(layout, 2, "right").sizes.map((s) => Math.round(s * 100)), [55, 45], "the last pane moves the divider before it");
  assert.deepEqual(resized(layout, 1, "down"), layout, "no split on that axis");
  let squeezed = layout;
  for (let i = 0; i < 20; i++) squeezed = resized(squeezed, 1, "left");
  assert.ok(squeezed.sizes[0] >= 0.1 - 1e-9, "a pane keeps its smallest share");
  assert.deepEqual(withSizes(layout, [], [0.7, 0.3]).sizes, [0.7, 0.3]);
  assert.deepEqual(withSizes(layout, [], [0.95, 0.05]), layout, "too small is refused");
});

test("two panes swap places; tiling lays them out as an even grid", () => {
  const layout = splitLayout(splitLayout(leaf(1), 1, "row", 2), 2, "column", 3);
  assert.deepEqual(paneIds(swapped(layout, 1, 3)), [3, 2, 1]);
  const grid = tiled([1, 2, 3, 4]);
  const r = rects(grid);
  assert.deepEqual([...r.values()].map((x) => [x.w, x.h]), [[0.5, 0.5], [0.5, 0.5], [0.5, 0.5], [0.5, 0.5]]);
  assert.deepEqual(paneIds(tiled([1, 2, 3])), [1, 2, 3]);
  assert.deepEqual(tiled([7]), leaf(7));
});

test("a split tab is one tab of the strip, named by its focused pane", () => {
  let tabs = opened(NO_TABS, server("a", "A"), 1);
  tabs = opened(tabs, server("b", "B"), 2);
  tabs = splitTab(tabs, 1, "row", pane(3, "C"));
  assert.equal(tabs.active, 1);
  assert.deepEqual(stripTabs(tabs).map((t) => [t.id, t.name]), [[1, "C"], [2, "B"]], "the focused pane names it");
  tabs = focusedPane(tabs, 1);
  assert.deepEqual(stripTabs(tabs).map((t) => t.name), ["A", "B"]);
  // A tab opened after it goes before the panes that are not leaders.
  tabs = opened(tabs, server("d", "D"), 4);
  assert.deepEqual(tabs.tabs.map((t) => t.id), [1, 2, 4, 3]);
  assert.deepEqual(stripTabs(tabs).map((t) => t.id), [1, 2, 4]);
  // Going round and moving tabs never reach a pane that is not a leader.
  tabs = { ...tabs, active: 4 };
  assert.equal(cycled(tabs, 1).active, 1);
  assert.deepEqual(moved(tabs, 1, 9).tabs.map((t) => t.id), [2, 4, 1, 3]);
  assert.deepEqual(duplicated(tabs, tabs.tabs[3], 5).tabs.map((t) => t.id), [1, 5, 2, 4, 3], "a pane's copy goes after its tab");
  assert.equal(leaderOf(tabs.groups, 3), 1);
});

test("closing panes: the others take the room, a closed leader passes the tab to the next, the last ends it", () => {
  let tabs = opened(NO_TABS, server("a", "A"), 1);
  tabs = opened(tabs, server("b", "B"), 2);
  tabs = splitTab(tabs, 1, "row", pane(3));
  tabs = splitTab(tabs, 3, "column", pane(4));
  tabs = withGroup(tabs, 1, (g) => ({ ...g, zoomed: true }));
  // The leader closes: pane 3 leads now, in the strip's first place, still in front.
  tabs = closed(tabs, 1);
  assert.deepEqual(tabs.tabs.map((t) => t.id), [3, 2, 4]);
  assert.equal(tabs.active, 3);
  assert.deepEqual(paneIds(tabs.groups.get(3).layout), [3, 4]);
  assert.equal(tabs.groups.get(3).focused, 4);
  assert.equal(tabs.groups.get(3).zoomed, true, "the zoomed pane stays zoomed");
  // Closing the focused pane: one is left, the group goes, the tab stays.
  tabs = closed(tabs, 4);
  assert.equal(tabs.groups.size, 0);
  assert.deepEqual(stripTabs(tabs).map((t) => t.id), [3, 2]);
  assert.equal(tabs.active, 3);
  tabs = closed(tabs, 3);
  assert.equal(tabs.active, 2, "a tab with no pane left is closed, its neighbour in front");
});
