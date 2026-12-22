// What a window tells about sessions out of view (src/tell.ts, SSH-307, TERM-15).
import assert from "node:assert/strict";
import { test } from "node:test";
import { NO_TABS } from "../src/connections.ts";
import { isWatched, seen, sessionsInView, tabTell, toldByState, withTold, withWatch, without } from "../src/tell.ts";

const NONE = new Map();
const lost = { state: "disconnected", reason: { kind: "lost", message: "timed out" } };
const ended = (exit_status) => ({ state: "disconnected", reason: { kind: "ended", exit_status } });
const told = (what) => ({ kind: "told", what });
const watching = { kind: "watching" };

/** A window with panes 1 and 2 split in one tab, and pane 3 in its own; pane n holds session n0. */
function window({ active = 1, zoomed = false, focused = 1 } = {}) {
  const pane = (id) => ({ id, session: { kind: "open", session: id * 10 } });
  return {
    ...NO_TABS,
    tabs: [pane(1), pane(3), pane(2)],
    active,
    groups: new Map([
      [
        1,
        {
          layout: { kind: "split", direction: "row", children: [{ kind: "pane", id: 1 }, { kind: "pane", id: 2 }], sizes: [0.5, 0.5] },
          focused,
          zoomed,
        },
      ],
    ]),
  };
}

test("nothing is told that was not asked for", () => {
  for (const state of [lost, ended(0), ended(1), ended(null), { state: "connected" }, { state: "closed" }, { state: "failed" }]) {
    assert.equal(toldByState(state, false, false), null);
  }
});

test("a lost connection is told with the setting, or when the session is watched", () => {
  assert.equal(toldByState(lost, false, true), "lost");
  assert.equal(toldByState(lost, true, false), "lost");
});

test("the setting is about lost connections only; a watched session that ends has finished", () => {
  const container = { state: "disconnected", reason: { kind: "containerEnded", exit_status: 0 } };
  for (const state of [ended(0), ended(137), ended(null), container]) {
    assert.equal(toldByState(state, false, true), null);
    assert.equal(toldByState(state, true, false), "finished");
  }
  for (const state of [{ state: "connecting" }, { state: "connected" }, { state: "failed" }, { state: "closed" }]) {
    assert.equal(toldByState(state, true, true), null);
  }
});

test("a session is watched until it is told about, taken back or gone", () => {
  const on = withWatch(NONE, 10, true);
  assert.ok(isWatched(on, 10));
  assert.ok(!isWatched(on, 20));
  assert.equal(withWatch(on, 10, true), on);
  assert.deepEqual(withWatch(on, 10, false), NONE);
  assert.equal(withWatch(NONE, 10, false), NONE);
  const marked = withTold(on, 10, "finished", false);
  assert.deepEqual(marked.get(10), told("finished"));
  assert.ok(!isWatched(marked, 10), "told once");
  assert.deepEqual(without(marked, [10]), NONE);
  // Asked again before looking: the new request takes the mark's place.
  assert.deepEqual(withWatch(marked, 10, true).get(10), watching);
});

test("what happens in front of the person leaves no mark, and the watch is over", () => {
  assert.deepEqual(withTold(withWatch(NONE, 10, true), 10, "finished", true), NONE);
});

test("looking at a session takes its mark down and leaves its watch", () => {
  const tells = new Map([[10, told("lost")], [20, watching], [30, told("quiet")]]);
  assert.deepEqual(seen(tells, new Set([10, 20])), new Map([[20, watching], [30, told("quiet")]]));
  assert.equal(seen(tells, new Set([20, 99])), tells, "nothing taken down: the same map, so nothing is drawn again");
});

test("the sessions in view are the panes shown in front", () => {
  assert.deepEqual(sessionsInView(window(), true), new Set([10, 20]));
  assert.deepEqual(sessionsInView(window({ active: 3 }), true), new Set([30]));
  assert.deepEqual(sessionsInView(window({ zoomed: true, focused: 2 }), true), new Set([20]), "one pane fills the tab over the others");
  assert.deepEqual(sessionsInView(window(), false), new Set(), "another program or window is in front");
  assert.deepEqual(sessionsInView(NO_TABS, true), new Set());
});

test("a pane with no session open is in nobody's view", () => {
  const tabs = { ...NO_TABS, active: 1, tabs: [{ id: 1, session: { kind: "opening" } }] };
  assert.deepEqual(sessionsInView(tabs, true), new Set());
});

test("a split tab shows the gravest of its panes, and a watch only when nothing was told", () => {
  const tells = new Map([[10, watching], [20, told("quiet")], [30, told("lost")], [40, told("finished")]]);
  assert.deepEqual(tabTell(tells, [10, 20, 40, 30]), told("lost"));
  assert.deepEqual(tabTell(tells, [20, 40]), told("finished"));
  assert.deepEqual(tabTell(tells, [10, 20]), told("quiet"));
  assert.deepEqual(tabTell(tells, [10]), watching);
  assert.equal(tabTell(tells, [50]), null);
});
