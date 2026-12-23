// The workspace to restore (src/workspace.ts, SSH-46): a window's tabs as the core saves
// them, and what a saved window comes back as.
import assert from "node:assert/strict";
import { test } from "node:test";
import { NO_TABS, opened, openedQuick, splitTab } from "../src/connections.ts";
import { DEFAULT_SIZES, restoredSizes } from "../src/filesPanel.ts";
import { restoredTabs, restoreWindow, savedOf, waitingPanes, WindowMoves } from "../src/workspace.ts";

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
 *  and the window's saved tab of the one at `path`. The core numbers each move, applies it to the
 *  layout it holds, and answers the layout with its servers and the last move both have, all of
 *  one moment (src-tauri/src/workspace.rs). The listener's registration, that answer and the news
 *  of each move (`tell`) are let through by hand, since they travel apart. */
function startingWindow(path = "a", servers = { a: "ana", c: "carlos" }) {
  const core = { servers, path, number: 0, news: [], tabs: NO_TABS, register: null, answer: null };
  const moves = new WindowMoves();
  let hears = false;
  moves.listening = new Promise((registered) => {
    core.register = () => {
      hears = true;
      registered(() => {});
    };
  });
  let id = 0;
  core.move = (from, to) => {
    const { [from]: name, ...others } = core.servers;
    core.servers = { ...others, [to]: name };
    if (core.path === from) core.path = to;
    core.number += 1;
    // Told to nobody here while it does not listen.
    if (hears) core.news.push({ number: core.number, moves: [{ from: at(from), to: at(to) }] });
  };
  core.tell = () => {
    for (const batch of core.news.splice(0)) core.tabs = moves.hear(batch)(core.tabs);
  };
  core.restored = restoreWindow(
    moves,
    () => {
      const window = { tabs: [{ layout: { kind: "pane", key: at(core.path), customName: null }, focused: 0, zoomed: false }], active: 0, filesWidth: null, filesLocalShare: null };
      const connections = Object.entries(core.servers).map(([place, name]) => ({ key: at(place), listing: { ...server(place).listing, name } }));
      const answer = { window, connections, moves: core.number, connect: false };
      return new Promise((answered) => (core.answer = () => answered(answer)));
    },
    () => (id += 1),
    (tabs) => (core.tabs = tabs),
  );
  /** The window listens, and asks. */
  core.start = async () => {
    core.register();
    await settled();
  };
  /** The server each tab is on. */
  core.shown = () => core.tabs.tabs.map((tab) => core.servers[tab.key.id]);
  return core;
}

test("a move made before the window listened is in what it is answered", async () => {
  const core = startingWindow();
  core.move("a", "b");
  core.move("c", "a");
  await core.start();
  core.answer();
  await core.restored;
  core.tell();
  assert.deepEqual(core.shown(), ["ana"]);
});

test("a move heard while the answer was on its way is applied when the tabs come back", async () => {
  const core = startingWindow();
  await core.start();
  core.move("a", "b");
  core.move("c", "a");
  core.tell();
  core.answer();
  await core.restored;
  assert.deepEqual(core.shown(), ["ana"]);
});

test("a move the answer has already is not applied again, whether it is heard before the tabs or after", async () => {
  for (const heardFirst of [true, false]) {
    // carlos goes to `a`, which ana has left: applying ana's move to him would send him to `b`.
    const core = startingWindow("c");
    core.register();
    core.move("a", "b");
    core.move("c", "a");
    await settled();
    if (heardFirst) core.tell();
    core.answer();
    await core.restored;
    core.tell();
    assert.deepEqual(core.shown(), ["carlos"], `heard first: ${heardFirst}`);
  }
});

test("a move after the tabs came back is applied, and one of another server changes nothing", async () => {
  const core = startingWindow();
  await core.start();
  core.answer();
  await core.restored;
  core.move("a", "b");
  core.move("c", "a");
  core.tell();
  assert.deepEqual(core.shown(), ["ana"]);
});

test("a move the answer has is still applied to a tab opened since, which the answer did not bring", async () => {
  const core = startingWindow("c");
  core.register();
  core.move("a", "b");
  await settled();
  core.answer();
  await core.restored;
  core.tabs = opened(core.tabs, server("a"), 9);
  core.tell();
  assert.deepEqual(core.tabs.tabs.map((tab) => tab.key.id), ["c", "b"]);
});

test("a window asks for its saved tabs only once it hears moves", async () => {
  const core = startingWindow();
  await settled();
  assert.equal(core.answer, null);
  await core.start();
  assert.notEqual(core.answer, null);
});
