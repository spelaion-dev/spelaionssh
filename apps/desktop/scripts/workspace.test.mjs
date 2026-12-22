// The workspace to restore (src/workspace.ts, SSH-46): a window's tabs as the core saves
// them, and what a saved window comes back as.
import assert from "node:assert/strict";
import { test } from "node:test";
import { NO_TABS, opened, openedQuick, splitTab, withMovedServers } from "../src/connections.ts";
import { DEFAULT_SIZES, restoredSizes } from "../src/filesPanel.ts";
import { restoredTabs, restoreWindow, savedOf, waitingPanes } from "../src/workspace.ts";

const server = (id) => ({ key: { folder: null, id }, listing: { kind: "server", name: id.toUpperCase(), description: null, protocol: "ssh", host: `${id}.example` } });
const tabOf = (id, connection) => ({ ...opened(NO_TABS, connection, id).tabs[0], session: { kind: "open", session: id } });

/** Two strip tabs: `web` alone, renamed; and `db` split with `cache` below, `cache` focused. */
function window() {
  let tabs = opened(NO_TABS, server("web"), 1);
  tabs = { ...tabs, tabs: tabs.tabs.map((tab) => ({ ...tab, customName: "deploy" })) };
  tabs = opened(tabs, server("db"), 2);
  tabs = splitTab(tabs, 2, "column", tabOf(3, server("cache")));
  return tabs;
}

test("a window is saved as its strip's tabs, each pane by its connection, with the focus and the tab in front", () => {
  const saved = savedOf(window(), DEFAULT_SIZES);
  assert.equal(saved.tabs.length, 2);
  assert.deepEqual(saved.tabs[0], { layout: { kind: "pane", key: { folder: null, id: "web" }, customName: "deploy" }, focused: 0, zoomed: false });
  assert.deepEqual(saved.tabs[1].layout, {
    kind: "split",
    direction: "column",
    children: [
      { kind: "pane", key: { folder: null, id: "db" }, customName: null },
      { kind: "pane", key: { folder: null, id: "cache" }, customName: null },
    ],
    sizes: [0.5, 0.5],
  });
  assert.equal(saved.tabs[1].focused, 1);
  assert.equal(saved.active, 1);
});

test("a quick connection is not saved: its pane is left out, and a tab of only that pane too", () => {
  let tabs = openedQuick(NO_TABS, { text: "root@10.0.0.9", host: "10.0.0.9", port: 22, user: "root", protocol: "ssh" }, 7, 1);
  assert.deepEqual(savedOf(tabs, DEFAULT_SIZES), { tabs: [], active: null, filesWidth: null, filesLocalShare: null });
  tabs = opened(NO_TABS, server("web"), 2);
  tabs = splitTab(tabs, 2, "row", { ...openedQuick(NO_TABS, { text: "x", host: "x", port: 22, user: null, protocol: "ssh" }, 8, 3).tabs[0] });
  const saved = savedOf(tabs, DEFAULT_SIZES);
  assert.deepEqual(saved.tabs[0], { layout: { kind: "pane", key: { folder: null, id: "web" }, customName: null }, focused: 0, zoomed: false });
});

test("a container's session is not saved: its pane is left out, and a tab of only that pane too", () => {
  const container = { engine: "docker", name: "app", session: "shell" };
  let tabs = opened(NO_TABS, server("web"), 1);
  tabs = { ...tabs, tabs: tabs.tabs.map((tab) => ({ ...tab, container })) };
  assert.deepEqual(savedOf(tabs, DEFAULT_SIZES), { tabs: [], active: null, filesWidth: null, filesLocalShare: null });
  tabs = opened(NO_TABS, server("web"), 2);
  tabs = splitTab(tabs, 2, "row", { ...tabOf(3, server("web")), container });
  assert.deepEqual(savedOf(tabs, DEFAULT_SIZES).tabs[0], { layout: { kind: "pane", key: { folder: null, id: "web" }, customName: null }, focused: 0, zoomed: false });
});

test("a saved window comes back with the same layout, every pane waiting to connect", () => {
  const saved = savedOf(window(), DEFAULT_SIZES);
  let next = 100;
  const back = restoredTabs(saved, [server("web"), server("db"), server("cache")], () => next++);
  assert.equal(back.tabs.length, 3);
  assert.ok(back.tabs.every((tab) => tab.session.kind === "waiting"));
  assert.equal(waitingPanes(back).length, 3);
  // Saved again, it is what was saved.
  assert.deepEqual(savedOf(back, DEFAULT_SIZES), saved);
  const db = back.tabs.find((tab) => tab.key.id === "db");
  assert.equal(back.active, db.id);
  assert.equal(back.tabs.find((tab) => tab.key.id === "web").customName, "deploy");
});

test("a pane whose connection is gone is left out; a split of one becomes that pane", () => {
  const saved = savedOf(window(), DEFAULT_SIZES);
  let next = 1;
  const back = restoredTabs(saved, [server("web"), server("db")], () => next++);
  assert.equal(back.tabs.length, 2);
  assert.equal(back.groups.size, 0);
  assert.deepEqual(
    back.tabs.map((tab) => tab.key.id),
    ["web", "db"],
  );
  // None left: nothing comes back.
  const none = restoredTabs(saved, [], () => next++);
  assert.deepEqual(none.tabs, []);
  assert.equal(none.active, null);
});

test("the files panel's sizes are saved with the window, and come back with it (SSH-266)", () => {
  const sizes = { width: 612, localShare: 0.35 };
  const saved = savedOf(window(), sizes);
  assert.equal(saved.filesWidth, 612);
  assert.equal(saved.filesLocalShare, 0.35);
  assert.deepEqual(restoredSizes({ filesWidth: saved.filesWidth, filesLocalShare: saved.filesLocalShare }), sizes);
  // The defaults are saved as none, and come back as the defaults.
  const plain = savedOf(window(), DEFAULT_SIZES);
  assert.deepEqual([plain.filesWidth, plain.filesLocalShare], [null, null]);
  assert.deepEqual(restoredSizes({ filesWidth: null, filesLocalShare: null }), DEFAULT_SIZES);
});

const settled = () => new Promise((done) => setImmediate(done));
const at = (id) => ({ folder: null, id });

/** A window that starts while servers move: the core's servers by their path, each with its name,
 *  and the window's saved tab of the one at `a`. The saved layout keeps the paths it was saved
 *  with; a listing is taken when it is asked; each answer, and the listener's registration, is let
 *  through by hand. The window hears a move, once it listens, as App.tsx does. */
function startingWindow(servers = { a: "ana" }) {
  const core = { servers, tabs: NO_TABS, register: null, layout: null, listings: [] };
  const moves = [];
  let hears = false;
  const listening = new Promise((registered) => {
    core.register = () => {
      hears = true;
      registered(() => {});
    };
  });
  let id = 0;
  core.move = (from, to) => {
    const { [from]: name, ...others } = core.servers;
    core.servers = { ...others, [to]: name };
    if (!hears) return;
    const batch = [{ from: at(from), to: at(to) }];
    moves.push(batch);
    core.tabs = withMovedServers(core.tabs, batch);
  };
  const saved = { tabs: [{ layout: { kind: "pane", key: at("a"), customName: null }, focused: 0, zoomed: false }], active: 0, filesWidth: null, filesLocalShare: null };
  void restoreWindow(
    { listening, moves },
    () => new Promise((answered) => (core.layout = () => answered({ window: saved }))),
    () => {
      const listed = Object.entries(core.servers).map(([path, name]) => ({ key: at(path), listing: { ...server(path).listing, name } }));
      return new Promise((answered) => core.listings.push(() => answered(listed)));
    },
    () => (id += 1),
    (tabs) => (core.tabs = tabs),
  );
  core.answerListings = async () => {
    await settled();
    while (core.listings.length > 0) {
      core.listings.shift()();
      await settled();
    }
  };
  return core;
}

test("a server moved while its window was reading the list keeps its tab, at its new path", async () => {
  const core = startingWindow();
  core.register();
  await settled();
  core.layout();
  await settled();
  core.move("a", "b");
  await core.answerListings();
  assert.equal(core.tabs.tabs.length, 1);
  assert.equal(core.tabs.tabs[0].key.id, "b");
});

test("a server moved between the saved layout and the list does not lose its tab", async () => {
  const core = startingWindow();
  core.register();
  await settled();
  core.move("a", "b");
  core.layout();
  await core.answerListings();
  assert.deepEqual(core.tabs.tabs.map((tab) => tab.key.id), ["b"]);
});

test("another server moved to the old path meanwhile never gets the tab", async () => {
  const core = startingWindow({ a: "ana", c: "carlos" });
  core.register();
  await settled();
  core.move("a", "b");
  core.move("c", "a");
  core.layout();
  await core.answerListings();
  assert.deepEqual(core.tabs.tabs.map((tab) => core.servers[tab.key.id]), ["ana"]);
});

test("a window asks for its saved tabs only once it hears moves", async () => {
  const core = startingWindow();
  await settled();
  assert.equal(core.layout, null);
  core.register();
  await settled();
  assert.notEqual(core.layout, null);
});

test("a move after the tabs came back is applied once, and one of another server changes nothing", async () => {
  const core = startingWindow({ a: "ana", c: "carlos" });
  core.register();
  await settled();
  core.layout();
  await core.answerListings();
  core.move("a", "b");
  core.move("c", "d");
  assert.deepEqual(core.tabs.tabs.map((tab) => tab.key.id), ["b"]);
});
