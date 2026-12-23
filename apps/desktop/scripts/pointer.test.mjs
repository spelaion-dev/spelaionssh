// The pointer that rests while a list scrolls under it (SSH-355).
import assert from "node:assert/strict";
import { test } from "node:test";
import { pointerMoved } from "../src/pointer.ts";

test("only a pointer that changes place on the screen has moved", () => {
  const at = { screenX: 100, screenY: 200 };
  assert.equal(pointerMoved(at, { screenX: 100, screenY: 200 }), false);
  assert.equal(pointerMoved(at, { screenX: 101, screenY: 200 }), true);
  assert.equal(pointerMoved(at, { screenX: 100, screenY: 199 }), true);
});

test("the first event of a pointer never seen before is not a move", () => {
  assert.equal(pointerMoved(null, { screenX: 100, screenY: 200 }), false);
});
