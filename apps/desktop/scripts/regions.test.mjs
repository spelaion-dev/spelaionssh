// The keys that move the focus between the window's regions (src/regions.ts, SSH-209): the
// order around the ends, and their defaults, which a focused terminal lets through.
import assert from "node:assert/strict";
import { test } from "node:test";
import { bindings, commandFor, isShellKey } from "../src/keymap.ts";
import { stepRegion } from "../src/regions.ts";

test("the next and previous region go around the ends", () => {
  assert.equal(stepRegion(0, 5, 1), 1);
  assert.equal(stepRegion(4, 5, 1), 0);
  assert.equal(stepRegion(0, 5, -1), 4);
  assert.equal(stepRegion(3, 5, -1), 2);
});

test("from no region, forward is the first and back the last", () => {
  assert.equal(stepRegion(-1, 5, 1), 0);
  assert.equal(stepRegion(-1, 5, -1), 4);
  assert.equal(stepRegion(9, 5, 1), 0);
  assert.equal(stepRegion(0, 0, 1), null);
});

test("Ctrl+F6 and Ctrl+Shift+F6 by default, which a focused terminal lets through", () => {
  const keys = bindings({});
  assert.equal(commandFor("Ctrl+F6", keys), "next_region");
  assert.equal(commandFor("Ctrl+Shift+F6", keys), "previous_region");
  assert.equal(isShellKey("Ctrl+F6"), false);
  assert.equal(isShellKey("Ctrl+Shift+F6"), false);
  // Plain F6 stays the terminal's programs' (Midnight Commander, htop).
  assert.equal(commandFor("F6", keys), null);
});

test("the person's own keys replace them", () => {
  const keys = bindings({ next_region: "F6", previous_region: "Shift+F6" });
  assert.equal(commandFor("F6", keys), "next_region");
  assert.equal(commandFor("Ctrl+F6", keys), null);
});
