// The tabs' logic that needs no window (src/tabs.ts, SSH-23).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  closed,
  hasFiles,
  NO_TABS,
  opened,
  openedFiles,
  openedQuick,
  sessionOf,
  splitTab,
  stripTabs,
  withFilesPanel,
  withMovedServers,
  withSession,
} from "../src/connections.ts";
import { focusedOf, panesOf } from "../src/panes.ts";
import {
  asksBeforeClosing,
  cycled,
  duplicated,
  endedCleanly,
  moved,
  paneClosedOnEnd,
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

test("the tabs of servers whose folder moved are the same servers' still, and no other changes (CONN-6)", () => {
  const tabs = three();
  const key = (id, folder = null) => ({ folder, id });
  const now = withMovedServers(tabs, [
    { from: key("a"), to: key("prod/a", "/teams/ops") },
    { from: key("b", "/teams/ops"), to: key("elsewhere") },
  ]);
  assert.deepEqual(now.tabs.map((tab) => tab.key), [key("prod/a", "/teams/ops"), key("b"), key("c")]);
  assert.equal(sessionOf(now.tabs[0]), 10);
  assert.equal(withMovedServers(tabs, [{ from: key("z"), to: key("a") }]), tabs);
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

test("a server's files open in a tab with no terminal, and beside a terminal from its menu (SSH-53)", () => {
  let tabs = openedFiles(three(), server("d", "D"), 4);
  const files = tabs.tabs[3];
  assert.equal(tabs.active, 4);
  assert.deepEqual(files.session, { kind: "noTerminal" });
  assert.equal(sessionOf(files), null, "a tab of files alone has no session");
  assert.deepEqual(asksBeforeClosing("liveSession", [files], new Map()), { ask: false, live: 0 });
  const copy = duplicated(tabs, files, 5).tabs[4];
  assert.deepEqual(copy.session, { kind: "noTerminal" }, "its copy is files alone too");

  tabs = withFilesPanel(tabs, 1, true);
  assert.equal(tabs.tabs[0].filesPanel, true);
  assert.equal(withFilesPanel(tabs, 1, false).tabs[0].filesPanel, false);
  assert.equal(withFilesPanel(tabs, 4, true).tabs[3].filesPanel, false, "a tab of files has no panel beside");

  const telnet = { ...server("t", "T"), listing: { ...server("t", "T").listing, protocol: "telnet" } };
  assert.equal(hasFiles(opened(NO_TABS, telnet, 1).tabs[0]), false, "Telnet has no files");
  assert.equal(hasFiles(files), true);
  const quick = openedQuick(NO_TABS, { text: "me@h", protocol: "ssh", user: "me", host: "h", port: null }, 7, 1);
  assert.equal(hasFiles(quick.tabs[0]), false, "a quick connection is not a file the core opens files from");
});

// SSH-263: a clean exit closes its pane, and the tab with its last pane.
const clean = { state: "disconnected", reason: { kind: "ended", exit_status: 0 } };
const splitInThree = () => {
  let tabs = opened(NO_TABS, server("a", "A"), 1);
  tabs = withSession(tabs, 1, { kind: "open", session: 10 });
  const pane = (id, session) => ({ ...tabs.tabs[0], id, session: { kind: "open", session } });
  tabs = splitTab(tabs, 1, "row", pane(2, 20));
  tabs = splitTab(tabs, 2, "row", pane(3, 30));
  // Another tab after it, which a pane closing must not touch.
  tabs = withSession(opened(tabs, server("b", "B"), 4), 4, { kind: "open", session: 40 });
  return { ...tabs, active: 1 };
};
const endClean = (tabs, session, on = true) => {
  const pane = paneClosedOnEnd(tabs, session, clean, on);
  return pane === null ? tabs : closed(tabs, pane);
};

test("a clean end closes its pane only; the others keep their sessions, and the focus moves", () => {
  const before = splitInThree();
  assert.equal(focusedOf(before.groups, 1), 3, "the last pane opened has the focus");
  const after = endClean(before, 30);
  assert.deepEqual(panesOf(after.groups, 1), [1, 2], "the other two stay, in their layout");
  assert.deepEqual(after.tabs.map(sessionOf), [10, 40, 20]);
  assert.equal(focusedOf(after.groups, 1), 1, "a pane left takes the focus");
  assert.deepEqual(stripTabs(after).map((tab) => tab.id), [1, 4], "the tab stays, with the other tab");
  assert.equal(after.active, 1);
  // The leader's own session ending: the next pane leads the tab.
  const leader = endClean(before, 10);
  assert.deepEqual(panesOf(leader.groups, 2), [2, 3]);
  assert.deepEqual(stripTabs(leader).map((tab) => tab.id), [2, 4]);
  assert.equal(leader.active, 2);
});

test("a clean end of the last pane closes the tab", () => {
  let tabs = endClean(endClean(splitInThree(), 30), 20);
  assert.deepEqual(stripTabs(tabs).map((tab) => tab.id), [1, 4]);
  assert.equal(tabs.groups.size, 0, "one pane left: no longer split");
  tabs = endClean(tabs, 10);
  assert.deepEqual(stripTabs(tabs).map((tab) => tab.id), [4], "its last pane gone, the tab goes");
  assert.equal(tabs.active, 4);
});

test("a failure, a lost connection, another status or a live session keeps the pane", () => {
  const tabs = splitInThree();
  for (const state of [
    { state: "disconnected", reason: { kind: "ended", exit_status: 1 } },
    { state: "disconnected", reason: { kind: "ended", exit_status: null } },
    { state: "disconnected", reason: { kind: "lost", message: "m" } },
    { state: "connected" },
    { state: "connecting", hop: 1, hops: 1 },
    { state: "failed", error: { kind: "other", message: "m" } },
  ]) {
    assert.equal(paneClosedOnEnd(tabs, 30, state, true), null, JSON.stringify(state));
  }
  assert.equal(paneClosedOnEnd(tabs, 99, clean, true), null, "a session of no pane here closes nothing");
});

test("with the option off a clean end closes nothing", () => {
  const tabs = splitInThree();
  assert.equal(paneClosedOnEnd(tabs, 30, clean, false), null);
  assert.deepEqual(endClean(tabs, 30, false), tabs);
});
