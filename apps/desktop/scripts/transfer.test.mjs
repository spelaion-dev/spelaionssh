// The export and import's texts that need no window (src/transfer.ts, SSH-74).
import assert from "node:assert/strict";
import { test } from "node:test";
import { itemKey, itemLabelKey, outcomeText, previewText } from "../src/transfer.ts";

const t = (key, values) => `${key}${values ? ` ${JSON.stringify(values)}` : ""}`;

test("items of different kinds with the same name are told apart", () => {
  assert.notEqual(itemKey({ kind: "server", name: "jump" }), itemKey({ kind: "profile", name: "jump" }));
  assert.equal(itemLabelKey("folder"), "transfer.itemFolder");
});

test("every state and outcome has its text, with its reason", () => {
  assert.equal(previewText(t, { kind: "new" }), "shell:transfer.new");
  assert.match(previewText(t, { kind: "refused", reason: "runs a program" }), /runs a program/);
  for (const kind of ["imported", "replaced", "skipped"]) assert.equal(outcomeText(t, { kind }), `shell:transfer.${kind}`);
  assert.match(outcomeText(t, { kind: "failed", reason: "locked", passwordsLeft: [] }), /transfer\.failed .*locked/);
  // One that may remain is named, and it is not said that nothing changed.
  assert.match(outcomeText(t, { kind: "failed", reason: "locked", passwordsLeft: ["~/tunnel/jump/1/password"] }), /transfer\.failedLeaving .*locked.*tunnel\/jump\/1/);
});
