// Files dropped on a terminal, the logic that needs no window (src/terminalDrop.ts, SSH-150).
import assert from "node:assert/strict";
import { test } from "node:test";
import { askStart, dropPlan, typedFolder } from "../src/terminalDrop.ts";

test("a drop goes to the reported directory, asks where without one, and does nothing without files", () => {
  assert.deepEqual(dropPlan(true, "/srv/site"), { kind: "to", folder: "/srv/site" });
  assert.deepEqual(dropPlan(true, null), { kind: "ask" });
  assert.deepEqual(dropPlan(false, "/srv/site"), { kind: "noFiles" }, "a local shell's report uploads nothing");
  assert.deepEqual(dropPlan(false, null), { kind: "noFiles" });
});

test("the question starts from the explorer's folder, else the home folder", () => {
  assert.equal(askStart("/var/log", "/home/ana"), "/var/log");
  assert.equal(askStart(null, "/home/ana"), "/home/ana");
});

test("a typed folder is absolute or under ~, one line, with no control character", () => {
  assert.equal(typedFolder("  /srv/site/  ", "/home/ana"), "/srv/site");
  assert.equal(typedFolder("/", "/home/ana"), "/");
  assert.equal(typedFolder("//", "/home/ana"), "/");
  assert.equal(typedFolder("~", "/home/ana"), "/home/ana");
  assert.equal(typedFolder("~/in box", "/home/ana/"), "/home/ana/in box");
  assert.equal(typedFolder("relative/path", "/home/ana"), null, "nothing to take it from");
  assert.equal(typedFolder("", "/home/ana"), null);
  assert.equal(typedFolder("/tmp/a\nb", "/home/ana"), null);
  assert.equal(typedFolder("/tmp/\u001b]0;x\u0007", "/home/ana"), null);
  assert.equal(typedFolder("/tmp/\u007f", "/home/ana"), null);
  assert.equal(typedFolder("/srv/año", "/home/ana"), "/srv/año", "a name outside ASCII is a name");
});
