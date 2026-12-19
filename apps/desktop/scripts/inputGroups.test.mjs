// Choosing who is in an input group, the parts that need no window (src/inputGroups.ts, SSH-43).
import assert from "node:assert/strict";
import { test } from "node:test";
import { folderHasConnected, followGroups, groupOf, joinOrder, sessionsInFolder } from "../src/inputGroups.ts";

const group = (id, members, notConnected = []) => ({ group: id, members, notConnected });

test("a session's group is the one that lists it, and none for one in no group or no session", () => {
  const groups = [group(1, [4, 5]), group(3, [9])];
  assert.equal(groupOf(groups, 5)?.group, 1);
  assert.equal(groupOf(groups, 9)?.group, 3);
  assert.equal(groupOf(groups, 6), null);
  assert.equal(groupOf(groups, null), null);
  assert.equal(groupOf([], 4), null);
});

test("a folder's open sessions are those of its connections, at any depth, of its own layer only", () => {
  const connections = new Map([
    [1, { folder: null, id: "prod/web-1" }],
    [2, { folder: null, id: "prod/db/main" }],
    [3, { folder: null, id: "production-old" }],
    [4, { folder: "C:/team", id: "prod/web-1" }],
    [5, null],
    [6, { folder: null, id: "lab" }],
  ]);
  const all = [1, 2, 3, 4, 5, 6, 7];
  assert.deepEqual(sessionsInFolder(connections, all, null, "prod"), [1, 2], "not a folder whose name starts the same");
  assert.deepEqual(sessionsInFolder(connections, all, null, ""), [1, 2, 3, 6], "the personal root holds all its own");
  assert.deepEqual(sessionsInFolder(connections, all, "C:/team", ""), [4]);
  assert.deepEqual(sessionsInFolder(connections, [2, 1], null, "prod"), [2, 1], "in the order given");
});

test("a folder offers its open sessions only while one of its connections is connected", () => {
  const connected = new Set(["\u0000prod/web-1", "C:/team\u0000lab/a"]);
  assert.equal(folderHasConnected(connected, null, "prod"), true);
  assert.equal(folderHasConnected(connected, null, "pro"), false);
  assert.equal(folderHasConnected(connected, null, ""), true);
  assert.equal(folderHasConnected(connected, "C:/team", "lab"), true);
  assert.equal(folderHasConnected(connected, "C:/team", "prod"), false);
  assert.equal(folderHasConnected(new Set(), null, ""), false);
});

test("joining leaves out who is in the group already and a session named twice, in order", () => {
  const groups = [group(1, [4, 5])];
  assert.deepEqual(joinOrder(groups, [5, 6, 4, 7, 6], 1), [6, 7]);
  assert.deepEqual(joinOrder(groups, [5, 6, 5], null), [5, 6], "a new group takes all of them");
  assert.deepEqual(joinOrder(groups, [8], 9), [8], "a group that is gone: the core says so");
});

/** A core whose groups `read` takes as they are when it is asked, each reply let through by hand. */
function slowCore() {
  const core = { groups: [], replies: [] };
  core.read = () => {
    const now = core.groups;
    return new Promise((answer) => core.replies.push(() => answer(now)));
  };
  return core;
}
const settled = () => new Promise((done) => setImmediate(done));

test("a group made while a window opened, before it listened, shows once its listener has registered", async () => {
  const core = slowCore();
  let shown = null;
  const read = followGroups(core.read, (groups) => (shown = groups));
  read(); // The window opens: no group yet.
  core.replies.shift()();
  await settled();
  assert.deepEqual(shown, []);
  // Another window makes a group: its announcement reaches no listener here yet.
  core.groups = [group(1, [4])];
  read(); // The listener has registered.
  core.replies.shift()();
  await settled();
  assert.deepEqual(shown, [group(1, [4])]);
});

test("the latest read wins: an older reply that arrives last puts nothing back", async () => {
  const core = slowCore();
  let shown = null;
  const read = followGroups(core.read, (groups) => (shown = groups));
  read();
  core.groups = [group(2, [7, 8])];
  read(); // An announcement, heard while the first read is on its way.
  const [older, newer] = core.replies;
  newer();
  await settled();
  older();
  await settled();
  assert.deepEqual(shown, [group(2, [7, 8])]);
});

test("a read the core refuses changes nothing", async () => {
  let shown = [group(1, [4])];
  const read = followGroups(async () => null, (groups) => (shown = groups));
  read();
  await settled();
  assert.deepEqual(shown, [group(1, [4])]);
});
