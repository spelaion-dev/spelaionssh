// The person's values that need no window (src/values.ts, SSH-85).
import assert from "node:assert/strict";
import { test } from "node:test";
import { asksValues, typedVariables } from "../src/values.ts";

test("a connection asks only when a variable or a secret is missing", () => {
  assert.equal(asksValues({ variables: [], secrets: [] }), false);
  assert.equal(asksValues({ variables: ["ad_user"], secrets: [] }), true);
  assert.equal(asksValues({ variables: [], secrets: [{ name: "directory", entry: "directory" }] }), true);
});

test("the variables typed are trimmed, and none is saved while one is empty", () => {
  assert.deepEqual(typedVariables(["a", "b"], { a: " x ", b: "y" }), { a: "x", b: "y" });
  assert.equal(typedVariables(["a", "b"], { a: "x", b: "  " }), null);
  assert.equal(typedVariables(["a"], {}), null);
  // Only what was asked is sent, whatever else the form holds.
  assert.deepEqual(typedVariables(["a"], { a: "x", shell: "/bin/evil" }), { a: "x" });
});
