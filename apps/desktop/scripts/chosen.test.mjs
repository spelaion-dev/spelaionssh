// Several servers chosen in the tree (src/chosen.ts, SSH-230).
import assert from "node:assert/strict";
import { test } from "node:test";
import { keyText } from "../src/connections.ts";
import { chose, chosenServers, menuOfChosen, NOTHING_CHOSEN, showsSelected } from "../src/chosen.ts";

const server = (id) => ({ kind: "server", depth: 0, connection: { key: { folder: null, id }, listing: { kind: "server", name: id, host: id } } });
const folder = (path) => ({ kind: "folder", depth: 0, expanded: true, folder: { team: null, path, name: path, servers: [], folders: [] } });
// a, [web], b, c, d
const rows = [server("a"), folder("web"), server("b"), server("c"), server("d")];
const k = (id) => keyText({ folder: null, id });
const keys = (chosen) => [...chosen.keys].sort();
const ids = (connections) => connections.map((connection) => connection.key.id);

test("a plain click or arrow chooses nothing beyond the row in focus", () => {
  const some = chose(NOTHING_CHOSEN, rows, 0, 2, "toggle");
  const plain = chose(some, rows, 2, 3, "only");
  assert.deepEqual(keys(plain), []);
  assert.equal(plain.anchor, k("c"));
});

test("Ctrl+click adds the server in focus and the one clicked, and takes one away again", () => {
  const two = chose(NOTHING_CHOSEN, rows, 0, 2, "toggle");
  assert.deepEqual(keys(two), [k("a"), k("b")]);
  const three = chose(two, rows, 2, 4, "toggle");
  assert.deepEqual(keys(three), [k("a"), k("b"), k("d")]);
  assert.deepEqual(keys(chose(three, rows, 4, 2, "toggle")), [k("a"), k("d")]);
});

test("a folder is never chosen: Ctrl+click on one is a plain click", () => {
  const two = chose(NOTHING_CHOSEN, rows, 0, 2, "toggle");
  assert.deepEqual(chose(two, rows, 2, 1, "toggle"), { keys: new Set(), anchor: null });
});

test("Shift chooses the servers from the anchor to the row, either way, folders left out", () => {
  const down = chose(NOTHING_CHOSEN, rows, 0, 3, "range");
  assert.deepEqual(keys(down), [k("a"), k("b"), k("c")]);
  assert.equal(down.anchor, k("a"));
  // The anchor stays: going back up takes the range from it again.
  assert.deepEqual(keys(chose(down, rows, 3, 2, "range")), [k("a"), k("b")]);
  const fromD = chose(chose(NOTHING_CHOSEN, rows, -1, 4, "only"), rows, 4, 2, "range");
  assert.deepEqual(keys(fromD), [k("b"), k("c"), k("d")]);
});

test("Ctrl+click moves the anchor, so Shift then ranges from the server clicked", () => {
  const picked = chose(chose(NOTHING_CHOSEN, rows, -1, 0, "only"), rows, 0, 3, "toggle");
  assert.deepEqual(keys(chose(picked, rows, 3, 4, "range")), [k("c"), k("d")]);
});

test("Ctrl with an arrow moves the focus and keeps what is chosen, the server it left included", () => {
  const moved = chose(NOTHING_CHOSEN, rows, 0, 1, "move");
  assert.deepEqual(keys(moved), [k("a")]);
  const added = chose(chose(moved, rows, 1, 3, "move"), rows, 3, 3, "toggle");
  assert.deepEqual(keys(added), [k("a"), k("c")]);
});

test("rows show selected as chosen while any is, else the row in focus", () => {
  assert.equal(showsSelected(rows[1], NOTHING_CHOSEN, true), true);
  const two = chose(NOTHING_CHOSEN, rows, 0, 2, "toggle");
  assert.equal(showsSelected(rows[2], two, false), true);
  assert.equal(showsSelected(rows[3], two, true), false);
  assert.equal(showsSelected(rows[1], two, true), false);
});

test("the servers chosen are the ones shown, in the tree's order, and their menu needs two", () => {
  const picked = chose(chose(NOTHING_CHOSEN, rows, -1, 4, "only"), rows, 4, 0, "toggle");
  assert.deepEqual(ids(chosenServers(picked, rows)), ["a", "d"]);
  // A filter that hides one leaves only the other: its menu is its own again.
  const shown = [rows[0], rows[2]];
  assert.deepEqual(ids(chosenServers(picked, shown)), ["a"]);
  assert.equal(menuOfChosen(rows[0], picked, rows), true);
  assert.equal(menuOfChosen(rows[0], picked, shown), false);
  assert.equal(menuOfChosen(rows[2], picked, rows), false);
  assert.equal(menuOfChosen(rows[1], picked, rows), false);
});
