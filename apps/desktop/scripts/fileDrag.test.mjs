// Dragging files in the explorer, the logic that needs no window (src/fileDrag.ts, SSH-54).
import assert from "node:assert/strict";
import { test } from "node:test";
import { cssPoint, dragAction, dropTargetOf, startsDrag } from "../src/fileDrag.ts";

test("a local entry dropped on the server's side uploads, a server's dropped on the local pane downloads", () => {
  assert.equal(dragAction("local", "remote"), "upload");
  assert.equal(dragAction("remote", "local"), "download");
  assert.equal(dragAction("local", "local"), null, "within a side nothing moves");
  assert.equal(dragAction("remote", "remote"), null);
});

test("a press becomes a drag only past a few pixels", () => {
  assert.equal(startsDrag(1, 2), false);
  assert.equal(startsDrag(3, 3), true);
  assert.equal(startsDrag(0, -4), true);
});

/** An element whose nearest holder of `data-drop` has `attributes`. */
const inside = (attributes) => ({
  closest: (selector) => (selector === "[data-drop]" && attributes ? { getAttribute: (name) => attributes[name] ?? null } : null),
});

test("a drop lands on a folder's row, else on its pane's folder", () => {
  assert.deepEqual(dropTargetOf(inside({ "data-drop": "remote", "data-folder": "/srv", "data-name": "site" })), { side: "remote", folder: "/srv", name: "site" });
  assert.deepEqual(dropTargetOf(inside({ "data-drop": "local", "data-folder": "C:\\Users\\me" })), { side: "local", folder: "C:\\Users\\me", name: null });
  assert.equal(dropTargetOf(inside(null)), null, "outside the explorer");
  assert.equal(dropTargetOf(null), null);
  assert.equal(dropTargetOf(inside({ "data-drop": "elsewhere", "data-folder": "/" })), null, "only the two sides");
  assert.equal(dropTargetOf(inside({ "data-drop": "remote" })), null, "a side always says its folder");
});

test("the webview's physical pixels become the page's", () => {
  assert.deepEqual(cssPoint({ x: 300, y: 150 }, 1.5), { x: 200, y: 100 });
  assert.deepEqual(cssPoint({ x: 10, y: 20 }, 0), { x: 10, y: 20 });
});
