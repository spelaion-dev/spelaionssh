// The page's logic of the app's updates that needs no window (src/updates.ts, SSH-76).
import assert from "node:assert/strict";
import { test } from "node:test";
import { byKind, checksOnStart, closable, megabytes, notInstalled, offered, percent, progressed, xServerComesBack } from "../src/updates.ts";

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
  assert.equal(closable({ kind: "confirm", work: [{ kind: "session", id: 1 }], again: false }), true);
  assert.equal(closable({ kind: "downloading", received: 1, total: 2 }), false);
  assert.equal(closable({ kind: "installing" }), false);
  assert.equal(closable({ kind: "refused", text: "bad signature" }), true);
  assert.equal(closable({ kind: "failed", text: "offline" }), true);
});

test("the dialog says that it downloads, and then that it installs, only where it was asked for", () => {
  const start = { kind: "downloading", received: 0, total: null };
  const half = progressed(start, { kind: "downloading", received: 1, total: 2 });
  assert.deepEqual(half, { kind: "downloading", received: 1, total: 2 });
  assert.deepEqual(progressed(half, { kind: "installing" }), { kind: "installing" });
  // Another window's dialog, still asking.
  const asking = { kind: "confirm", work: [], again: false };
  assert.equal(progressed(asking, { kind: "installing" }), asking);
});

test("what it would cut is counted by kind, in one order, without the kinds that have none", () => {
  const work = [{ kind: "edit", id: 1 }, { kind: "session", id: 1 }, { kind: "transfer", id: 9 }, { kind: "session", id: 2 }];
  assert.deepEqual(byKind(work), [{ kind: "session", count: 2 }, { kind: "transfer", count: 1 }, { kind: "edit", count: 1 }]);
  assert.deepEqual(byKind([{ kind: "run", id: 1 }, { kind: "forward", id: 1 }]), [{ kind: "forward", count: 1 }, { kind: "run", count: 1 }]);
  const short = ["publicKey", "startupFile", "container", "deletion", "xServer", "agents"];
  assert.deepEqual(byKind([...short].reverse().map((kind) => ({ kind, id: 1 }))), short.map((kind) => ({ kind, count: 1 })));
  assert.deepEqual(byKind([]), []);
});

test("the X server is said to start again only when it is cut and the settings start it with the app", () => {
  const work = [{ kind: "session", id: 1 }, { kind: "xServer", id: 1 }];
  assert.equal(xServerComesBack(work, "withApp"), true);
  for (const start of ["firstSession", "never", null]) assert.equal(xServerComesBack(work, start), false);
  assert.equal(xServerComesBack([{ kind: "session", id: 1 }, { kind: "agents" }], "withApp"), false);
});

test("something the person was not told of is asked about again, saying so", () => {
  const work = [{ kind: "session", id: 3 }, { kind: "forward", id: 7 }];
  const step = notInstalled({ kind: "moreUnderWay", work }, "unused");
  assert.deepEqual(step, { kind: "confirm", work, again: true });
  assert.equal(closable(step), true);
});

test("an update that was not installed says why, a bad signature apart from the rest", () => {
  assert.deepEqual(notInstalled({ kind: "updateRefused", version: "0.2.1", detail: "x" }, "signature"), { kind: "refused", text: "signature" });
  for (const error of [{ kind: "updateUnderWay" }, { kind: "updateNotAlone" }, { kind: "updateGone" }, { kind: "updateFailed", detail: "x", closed: false }, { kind: "updateStalled", seconds: 60 }]) {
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
