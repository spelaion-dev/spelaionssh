// Split panes (src/panes.ts and the pane-aware tabs of src/connections.ts, SSH-40).
import assert from "node:assert/strict";
import { test } from "node:test";
import { closed, focusedPane, NO_TABS, opened, panelOf, splitTab, stripTabs, withFilesToggled, withGroup, withSession } from "../src/connections.ts";
import { gathered, spread } from "../src/openMany.ts";
import { cssLength, leaderOf, neighbour, paneIds, placed, rects, removeFromLayout, resized, splitLayout, swapped, tiled, withSizes } from "../src/panes.ts";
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

/** What React tells a tab's drawn parts apart by (`components/Panes.tsx`): its panel's key and,
 *  one flat list under it, each place's. A pane whose pair does not change keeps its terminal's
 *  view (SSH-290). */
const drawn = (tabs, leader) =>
  placed(tabs.groups.get(leader)?.layout ?? leaf(leader))
    .filter((place) => place.kind === "pane")
    .map((place) => [place.id, `${panelOf(tabs, leader)}/${place.key}`]);
/** The panes of `before` that are still drawn, each where it was in React's tree. */
const kept = (before, after) => before.filter(([id, key]) => after.some(([other, now]) => other === id && now === key)).map(([id]) => id);

test("splitting and closing, at any depth, leave the panes that stay where they were drawn", () => {
  let tabs = opened(NO_TABS, server("a", "A"), 1);
  const lone = drawn(tabs, 1);
  tabs = splitTab(tabs, 1, "row", pane(2));
  const two = drawn(tabs, 1);
  assert.deepEqual(kept(lone, two), [1], "the first split");
  tabs = splitTab(tabs, 2, "column", pane(3));
  const three = drawn(tabs, 1);
  assert.deepEqual(kept(two, three), [1, 2], "a split inside a split");
  assert.deepEqual(kept(three, drawn(closed(tabs, 3), 1)), [1, 2], "closing it");
  // The leader closes: the tab passes to pane 2, its panel the same.
  const led = closed(tabs, 1);
  assert.equal(led.active, 2);
  assert.deepEqual(kept(three, drawn(led, 2)), [2, 3], "closing the pane that names the tab");
  assert.deepEqual(kept(three, drawn(closed(led, 2), 3)), [3], "closing the last split, twice led on");
  // Swapped and tiled, every pane is the same one somewhere else.
  const layout = tabs.groups.get(1).layout;
  assert.deepEqual(kept(three, drawn(withGroup(tabs, 1, (g) => ({ ...g, layout: swapped(layout, 1, 3) })), 1)), [1, 2, 3]);
  assert.deepEqual(kept(three, drawn(withGroup(tabs, 1, (g) => ({ ...g, layout: tiled([1, 2, 3]) })), 1)), [1, 2, 3]);
});

test("no two tabs ever share a panel, whatever passed from one pane to another", () => {
  const panels = (tabs) => stripTabs(tabs).map((tab) => panelOf(tabs, tab.id));
  let tabs = opened(NO_TABS, server("a", "A"), 1);
  tabs = opened(tabs, server("b", "B"), 2);
  tabs = splitTab(tabs, 1, "row", pane(3));
  tabs = closed(tabs, 1);
  assert.deepEqual(panels(tabs), [1, 2], "pane 3 leads the tab pane 1 did, in its panel");
  // Split again and copied, the copy has a panel of its own.
  tabs = splitTab(tabs, 3, "row", pane(4));
  tabs = duplicated(tabs, tabs.tabs.find((tab) => tab.id === 3), 5);
  assert.equal(new Set(panels(tabs)).size, 3);
  // Gathered into one tab, that one's leader closed, and spread again.
  tabs = closed(gathered(tabs, 2), 2);
  assert.equal(stripTabs(tabs).length, 1);
  tabs = spread(tabs, tabs.active);
  assert.equal(stripTabs(tabs).length, 3);
  assert.equal(new Set(panels(tabs)).size, 3);
  for (const id of [3, 4, 5]) tabs = closed(tabs, id);
  assert.equal(tabs.panels.size, 0, "a closed tab leaves nothing behind");
});

test("panes and dividers are placed in reading order, each divider in the gap after its pane", () => {
  // 1 | 2 over 3
  const layout = splitLayout(splitLayout(leaf(1), 1, "row", 2), 2, "column", 3);
  const places = placed(layout);
  assert.deepEqual(places.map((place) => place.key), ["pane-1", "divider-2", "pane-2", "divider-3", "pane-3"]);
  const at = (key) => {
    const { box } = places.find((place) => place.key === key);
    return [box.x, box.y, box.w, box.h].map((length) => [length.share, length.gaps]);
  };
  // Pane 1 gives up the gap at its right; the split beside it reaches the tab's edge.
  assert.deepEqual(at("pane-1"), [[0, 0], [0, 0], [0.5, -1], [1, 0]]);
  assert.deepEqual(at("divider-2"), [[0.5, -1], [0, 0], [0, 1], [1, 0]]);
  assert.deepEqual(at("pane-2"), [[0.5, 0], [0, 0], [0.5, 0], [0.5, -1]]);
  assert.deepEqual(at("divider-3"), [[0.5, 0], [0.5, -1], [0.5, 0], [0, 1]]);
  assert.deepEqual(at("pane-3"), [[0.5, 0], [0.5, 0], [0.5, 0], [0.5, 0]]);
  // A split inside a place shares what the gap leaves of it.
  const inner = placed(splitLayout(splitLayout(leaf(1), 1, "row", 2), 1, "column", 3)).find((place) => place.key === "pane-3");
  assert.deepEqual([inner.box.w.share, inner.box.w.gaps], [0.5, -1]);
  // Each divider names the split it resizes, and that split's length along it.
  const dividers = places.filter((place) => place.kind === "divider");
  assert.deepEqual(dividers.map((d) => [d.direction, d.path, d.index, d.sizes, d.along.share]), [
    ["row", [], 0, [0.5, 0.5], 1],
    ["column", [1], 0, [0.5, 0.5], 1],
  ]);
  assert.equal(cssLength({ share: 0.5, gaps: -1 }), "calc(50% + -1 * var(--space-sm))");
});

test("a tab's files are shown and hidden in its focused pane, each pane's on their own (SSH-389)", () => {
  const shown = (tabs) => tabs.tabs.map((t) => [t.id, t.filesPanel]);
  let tabs = opened(NO_TABS, server("a", "A"), 1);
  tabs = opened(tabs, server("b", "B"), 2);
  tabs = splitTab(tabs, 1, "row", pane(3));
  // The new pane has the focus, and the strip lists the other.
  tabs = withFilesToggled(tabs, 1);
  assert.deepEqual(shown(tabs), [[1, false], [2, false], [3, true]]);
  assert.equal(stripTabs(tabs)[0].filesPanel, true, "what the tab's menu offers is that pane's");
  tabs = withFilesToggled(focusedPane(tabs, 1), 1);
  assert.deepEqual(shown(tabs), [[1, true], [2, false], [3, true]]);
  tabs = withFilesToggled(focusedPane(tabs, 3), 1);
  assert.deepEqual(shown(tabs), [[1, true], [2, false], [3, false]]);
  assert.equal(stripTabs(tabs)[0].filesPanel, false);
  // A tab that is not split, and one there is not.
  assert.deepEqual(shown(withFilesToggled(tabs, 2)), [[1, true], [2, true], [3, false]]);
  assert.equal(withFilesToggled(tabs, 9), tabs);
});

test("a focused pane with no files beside a terminal changes nothing, in it or in the others (SSH-389)", () => {
  const split = splitTab(opened(NO_TABS, server("a", "A"), 1), 1, "row", pane(2));
  const with2 = (change) => ({ ...split, tabs: split.tabs.map((t) => (t.id === 2 ? { ...t, ...change } : t)) });
  for (const none of [with2({ protocol: "telnet" }), with2({ quick: { text: "x", legacyAlgorithms: false } }), withSession(split, 2, { kind: "noTerminal" })]) {
    assert.equal(withFilesToggled(none, 1), none);
  }
});
