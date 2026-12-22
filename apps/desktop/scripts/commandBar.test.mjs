// The command bar's logic that needs no window (src/commandBar.ts, SSH-44, WORK-5).
import assert from "node:assert/strict";
import { test } from "node:test";
import { chosenInOrder, historyStep, labelsOf, stillChosen, targetsOf } from "../src/commandBar.ts";

const session = (id, name, state = "connected", kind = "ssh") => ({
  session: id,
  kind,
  connection: null,
  name,
  state: state === "connected" ? { state } : state === "closed" ? { state } : { state: "disconnected", reason: { kind: "ended" } },
  connectionNumber: null,
  legacyAlgorithms: [],
  notices: [],
  keyExchanges: [],
  hostKeyOffers: [],
});

test("every session that takes input is offered, in the order it opened, same names numbered", () => {
  const targets = targetsOf([
    session(4, "web-1"),
    session(2, "web-1", "disconnected"),
    session(3, "db"),
    session(5, "app logs", "connected", "containerLogs"),
    session(6, "gone", "closed"),
  ]);
  assert.deepEqual(targets, [
    { session: 2, label: "web-1 #1", connected: false },
    { session: 3, label: "db", connected: true },
    { session: 4, label: "web-1 #2", connected: true },
  ]);
});

test("a chosen session that closed is no longer chosen, and the line goes in the bar's order", () => {
  const targets = targetsOf([session(1, "a"), session(3, "c")]);
  assert.deepEqual([...stillChosen(new Set([3, 2, 1]), targets)].sort(), [1, 3]);
  assert.deepEqual(chosenInOrder(new Set([3, 1]), targets), [1, 3]);
  assert.deepEqual(labelsOf([3, 9, 1], targets), ["c", "a"]);
});

test("the history goes up to older lines and down back to the line being typed", () => {
  const history = ["uptime", "df -h", "whoami"];
  assert.equal(historyStep(history, null, "up"), 2);
  assert.equal(historyStep(history, 2, "up"), 1);
  assert.equal(historyStep(history, 0, "up"), 0);
  assert.equal(historyStep(history, 1, "down"), 2);
  assert.equal(historyStep(history, 2, "down"), null);
  assert.equal(historyStep(history, null, "down"), null);
  assert.equal(historyStep([], null, "up"), null);
});
