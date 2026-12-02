// The tabs' logic that needs no window (src/tabs.ts, SSH-23).
import assert from "node:assert/strict";
import { test } from "node:test";
import { NO_TABS, opened, withSession } from "../src/connections.ts";
import {
  asksBeforeClosing,
  cycled,
  endedCleanly,
  moved,
  REMOTE_TITLE_MAX,
  remoteLabel,
  renamed,
  tabLabel,
  tabOfSession,
  windowTitle,
  withRemoteTitle,
} from "../src/tabs.ts";

const server = (id, name, host = "h", user = null) => ({
  key: { folder: null, id },
  listing: { kind: "server", name, description: null, tags: [], protocol: "ssh", host, user, environment: null },
});
const three = () => {
  let tabs = opened(NO_TABS, server("a", "A", "a.example", "ana"), 1);
  tabs = opened(tabs, server("b", "B"), 2);
  tabs = opened(tabs, server("c", "C"), 3);
  tabs = withSession(tabs, 1, { kind: "open", session: 10 });
  tabs = withSession(tabs, 2, { kind: "open", session: 20 });
  return tabs;
};

test("a server's title becomes a short plain label, never control characters", () => {
  const hostile = `\u001b]0;evil\u0007ti\u0000tle\u009b31m ${"x".repeat(10_000)}`;
  const label = remoteLabel(hostile);
  assert.ok(label.length <= REMOTE_TITLE_MAX, `${label.length}`);
  assert.equal(/[\u0000-\u001f\u007f-\u009f]/.test(label), false);
  assert.ok(label.endsWith("…"));
  assert.equal(remoteLabel("  vim   main.rs \n"), "vim main.rs");
  assert.equal(remoteLabel("\u0007\u0000 "), null);
});

test("a tab is called by the person's name, else the server's title when allowed, else the connection's", () => {
  let tabs = withRemoteTitle(three(), 10, "vim notes.txt");
  const [a] = tabs.tabs;
  assert.equal(tabLabel(a, false), "A");
  assert.equal(tabLabel(a, true), "vim notes.txt");
  tabs = renamed(tabs, 1, "  build box ");
  assert.equal(tabLabel(tabs.tabs[0], true), "build box", "the person's name wins");
  tabs = renamed(tabs, 1, "  ");
  assert.equal(tabs.tabs[0].customName, null, "an empty name gives the name back");
});

test("the window's title comes from the server's own configuration only", () => {
  const tabs = withRemoteTitle(three(), 10, "rm -rf / ; evil");
  const [a] = tabs.tabs;
  assert.equal(windowTitle("{name}", a, "SpelaionSSH"), "A");
  assert.equal(windowTitle("{user}@{host} — {name}", a, "SpelaionSSH"), "ana@a.example — A");
  assert.equal(windowTitle("{name}", undefined, "SpelaionSSH"), "SpelaionSSH");
  assert.equal(windowTitle("  ", a, "SpelaionSSH"), "SpelaionSSH");
  assert.ok(!windowTitle("{name} {user} {host}", a, "x").includes("evil"));
});

test("tabs move, and the active one goes round", () => {
  let tabs = moved(three(), 1, 2);
  assert.deepEqual(tabs.tabs.map((t) => t.id), [2, 3, 1]);
  tabs = moved(tabs, 1, 0);
  assert.deepEqual(tabs.tabs.map((t) => t.id), [1, 2, 3]);
  assert.deepEqual(moved(tabs, 9, 0), tabs);
  assert.equal(tabs.active, 3);
  assert.equal(cycled(tabs, 1).active, 1);
  assert.equal(cycled(tabs, -1).active, 2);
});

test("closing asks when the settings say so, counting the live sessions", () => {
  const tabs = three();
  const states = new Map([
    [10, { state: "connected" }],
    [20, { state: "disconnected", reason: { kind: "ended", exit_status: 0 } }],
  ]);
  const [a, b, c] = tabs.tabs;
  assert.deepEqual(asksBeforeClosing("liveSession", [a], states), { ask: true, live: 1 });
  assert.deepEqual(asksBeforeClosing("liveSession", [b], states), { ask: false, live: 0 });
  assert.deepEqual(asksBeforeClosing("several", [a], states), { ask: false, live: 1 });
  assert.deepEqual(asksBeforeClosing("several", [a, c], states), { ask: true, live: 2 }, "a tab still opening is live");
  assert.ok(endedCleanly(states.get(20)));
  assert.ok(!endedCleanly({ state: "disconnected", reason: { kind: "ended", exit_status: 1 } }));
  assert.ok(!endedCleanly({ state: "disconnected", reason: { kind: "lost", message: "m" } }));
  assert.equal(tabOfSession(tabs, 20)?.id, 2);
});
