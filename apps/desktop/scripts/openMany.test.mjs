// Opening several servers at once, the parts that need no window (src/openMany.ts, SSH-138).
import assert from "node:assert/strict";
import { test } from "node:test";
import { NO_TABS, opened, sessionOf, stripTabs, withSession } from "../src/connections.ts";
import { asksBeforeOpening, columnOf, gathered, inTurns, openable, openedMany, rowOf, serversUnder, spread } from "../src/openMany.ts";
import { splitTab } from "../src/connections.ts";
import { paneIds, tiled } from "../src/panes.ts";

const server = (id) => ({ key: { folder: null, id }, listing: { kind: "server", name: id, description: null, protocol: "ssh", host: id } });
const broken = (id) => ({ key: { folder: null, id }, listing: { kind: "broken", problem: "p" } });
const folder = (path, servers, folders = []) => ({ team: null, path, name: path, description: null, problem: null, servers, folders });

test("a folder opens its servers and those of the folders inside it, in the tree's order", () => {
  const tree = folder("prod", [server("prod/web")], [folder("prod/db", [server("prod/db/a"), server("prod/db/b")]), folder("prod/cache", [server("prod/cache/x")])]);
  assert.deepEqual(
    serversUnder(tree).map((connection) => connection.key.id),
    ["prod/db/a", "prod/db/b", "prod/cache/x", "prod/web"],
  );
  assert.deepEqual(serversUnder(folder("empty", [])), []);
});

test("only servers that open in a terminal are opened, once each", () => {
  const tool = server("rdp");
  const list = [server("a"), broken("b"), tool, server("a"), server("c")];
  assert.deepEqual(
    openable(list, (connection) => connection === tool).map((connection) => connection.key.id),
    ["a", "c"],
  );
});

test("opening asks first only above the number set", () => {
  assert.equal(asksBeforeOpening(10, 10), false);
  assert.equal(asksBeforeOpening(11, 10), true);
  assert.equal(asksBeforeOpening(2, 1), true);
});

test("as tabs, each server is a tab of its own, opening, after the others, the first in front", () => {
  const before = opened(NO_TABS, server("old"), 1);
  const tabs = openedMany(before, [server("a"), server("b"), server("c")], [10, 11, 12], "tabs");
  assert.deepEqual(stripTabs(tabs).map((tab) => tab.id), [1, 10, 11, 12]);
  assert.equal(tabs.active, 10);
  assert.ok(tabs.tabs.filter((tab) => tab.id >= 10).every((tab) => tab.session.kind === "opening"));
  assert.equal(tabs.groups.size, 0);
});

test("as a grid, twelve servers are one tab of an even grid, its first pane in front", () => {
  const servers = Array.from({ length: 12 }, (_, index) => server(`s${index}`));
  const ids = servers.map((_, index) => 100 + index);
  const tabs = openedMany(opened(NO_TABS, server("old"), 1), servers, ids, "grid");
  assert.deepEqual(stripTabs(tabs).map((tab) => tab.id), [1, 100]);
  const group = tabs.groups.get(100);
  assert.deepEqual(paneIds(group.layout), ids);
  assert.equal(group.focused, 100);
  assert.equal(tabs.active, 100);
  // Four columns of three rows.
  assert.equal(group.layout.kind, "split");
  assert.equal(group.layout.direction, "column");
  assert.equal(group.layout.children.length, 3);
  assert.equal(tabs.tabs.length, 13);
  // One server alone is a tab, not a grid.
  const one = openedMany(NO_TABS, [server("a")], [5], "grid");
  assert.equal(one.groups.size, 0);
  assert.equal(openedMany(NO_TABS, [], [], "grid"), NO_TABS);
});

test("a few start at a time, the next when one ends, and one that fails does not stop the others", async () => {
  let running = 0;
  let most = 0;
  const done = [];
  await inTurns([1, 2, 3, 4, 5, 6, 7, 8, 9], 4, async (item) => {
    running += 1;
    most = Math.max(most, running);
    await new Promise((resolve) => setTimeout(resolve, 10 - item));
    running -= 1;
    if (item === 3) throw new Error("unreachable");
    done.push(item);
  });
  assert.equal(most, 4);
  assert.deepEqual(done.sort((a, b) => a - b), [1, 2, 4, 5, 6, 7, 8, 9]);
  await inTurns([], 4, async () => assert.fail("nothing to run"));
});

test("a grid's row and column are the panes level with a pane's middle", () => {
  // 1 2 3 / 4 5 6 / 7 8
  const layout = tiled([1, 2, 3, 4, 5, 6, 7, 8]);
  assert.deepEqual(rowOf(layout, 5), [4, 5, 6]);
  assert.deepEqual(rowOf(layout, 8), [7, 8]);
  // The last row's two panes are half the width each: the second starts at the middle.
  assert.deepEqual(columnOf(layout, 2), [2, 5, 8]);
  assert.deepEqual(columnOf(layout, 1), [1, 4, 7]);
  assert.deepEqual(columnOf(layout, 9), []);
  // A pane alone is its own row and column.
  assert.deepEqual(rowOf({ kind: "pane", id: 3 }, 3), [3]);
});

const fourTabs = () => {
  let tabs = NO_TABS;
  for (const id of [1, 2, 3, 4]) tabs = withSession(opened(tabs, server(`s${id}`), id), id, { kind: "open", session: 40 + id });
  return tabs;
};

test("four open tabs gather into a grid and spread into tabs again, their sessions kept", () => {
  const tabs = fourTabs();
  const grid = gathered(tabs, 2);
  assert.deepEqual(stripTabs(grid).map((tab) => tab.id), [2]);
  assert.deepEqual(paneIds(grid.groups.get(2).layout), [2, 1, 3, 4]);
  assert.deepEqual(grid.tabs.map(sessionOf).sort(), [41, 42, 43, 44]);
  const back = spread(grid, 2);
  assert.deepEqual(stripTabs(back).map((tab) => tab.id), [2, 1, 3, 4]);
  assert.equal(back.groups.size, 0);
  assert.deepEqual(back.tabs.map(sessionOf), [42, 41, 43, 44]);
  assert.equal(back.active, 2);
});

test("gathering takes split tabs' panes too, and one tab alone is left as it is", () => {
  const tabs = fourTabs();
  const split = splitTab(tabs, 3, "row", { ...tabs.tabs[0], id: 9, session: { kind: "open", session: 49 } });
  const grid = gathered(split, 1);
  assert.deepEqual(paneIds(grid.groups.get(1).layout), [1, 2, 3, 9, 4]);
  assert.equal(grid.groups.size, 1);
  const one = opened(NO_TABS, server("a"), 1);
  assert.equal(gathered(one, 1), one);
  assert.equal(spread(one, 1), one);
});

test("spreading a grid keeps the other tabs where they are and their splits", () => {
  let tabs = fourTabs();
  tabs = splitTab(tabs, 1, "row", { ...tabs.tabs[0], id: 7, session: { kind: "open", session: 47 } });
  tabs = splitTab(tabs, 3, "column", { ...tabs.tabs[0], id: 8, session: { kind: "open", session: 48 } });
  const back = spread(tabs, 3);
  assert.deepEqual(stripTabs(back).map((tab) => tab.id), [1, 2, 3, 8, 4]);
  assert.deepEqual(paneIds(back.groups.get(1).layout), [1, 7]);
  assert.equal(back.groups.has(3), false);
  assert.equal(back.active, 8);
});

test("a session holds its turn while it connects, and lets it go connected, failed or closed", async () => {
  const { settled } = await import("../src/openMany.ts");
  assert.equal(settled({ state: "connecting", stage: { kind: "transport" } }), false);
  assert.equal(settled({ state: "connected" }), true);
  assert.equal(settled({ state: "failed", failure: {} }), true);
  assert.equal(settled({ state: "disconnected", reason: {} }), true);
  assert.equal(settled({ state: "closed" }), true);
});
