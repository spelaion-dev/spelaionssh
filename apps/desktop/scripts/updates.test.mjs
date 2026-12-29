// The page's logic of the app's updates that needs no window (src/updates.ts, SSH-76).
import assert from "node:assert/strict";
import { test } from "node:test";
import { checksOnStart, closable, megabytes, notInstalled, offered, percent } from "../src/updates.ts";

const available = { kind: "available", current: "0.2.0", version: "0.2.1", notes: "Fixes", date: null };

test("an update is offered only when the last check found one", () => {
  assert.equal(offered({ kind: "unknown" }), null);
  assert.equal(offered({ kind: "checking" }), null);
  assert.equal(offered({ kind: "failed", text: "offline" }), null);
  assert.equal(offered({ kind: "checked", result: { kind: "upToDate", current: "0.2.0" } }), null);
  assert.equal(offered({ kind: "checked", result: { kind: "notConfigured", current: "0.2.0" } }), null);
  assert.deepEqual(offered({ kind: "checked", result: available }), available);
});

test("the update dialog cannot be closed while downloading or installing", () => {
  assert.equal(closable({ kind: "counting" }), true);
  assert.equal(closable({ kind: "confirm", live: [1, 2], again: false }), true);
  assert.equal(closable({ kind: "downloading", received: 1, total: 2 }), false);
  assert.equal(closable({ kind: "installing" }), false);
  assert.equal(closable({ kind: "refused", text: "bad signature" }), true);
  assert.equal(closable({ kind: "failed", text: "offline" }), true);
});

test("a session the person was not told of is asked about again, saying so", () => {
  const step = notInstalled({ kind: "liveSessions", live: [3, 7] }, "unused");
  assert.deepEqual(step, { kind: "confirm", live: [3, 7], again: true });
  assert.equal(closable(step), true);
});

test("an update that was not installed says why, a bad signature apart from the rest", () => {
  assert.deepEqual(notInstalled({ kind: "updateRefused", version: "0.2.1", detail: "x" }, "signature"), { kind: "refused", text: "signature" });
  for (const error of [{ kind: "updateUnderWay" }, { kind: "updateNotAlone" }, { kind: "updateGone" }, { kind: "updateFailed", detail: "x" }]) {
    assert.deepEqual(notInstalled(error, "why"), { kind: "failed", text: "why" });
  }
});

test("progress is a whole percent when the size is known, and nothing otherwise", () => {
  assert.equal(percent(0, 200), 0);
  assert.equal(percent(199, 200), 99);
  assert.equal(percent(200, 200), 100);
  assert.equal(percent(300, 200), 100);
  assert.equal(percent(10, null), null);
  assert.equal(percent(10, 0), null);
  assert.equal(megabytes(5_116_247), "5.1");
});

test("only the main window looks for an update at start, and only when the settings say so", () => {
  assert.equal(checksOnStart("main", true), true);
  assert.equal(checksOnStart("main", false), false);
  assert.equal(checksOnStart("window-2", true), false);
});
