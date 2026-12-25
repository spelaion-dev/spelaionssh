// What the side panel's notice is, information or a failure (src/notice.ts, SSH-408).
import assert from "node:assert/strict";
import { test } from "node:test";
import { clearedTone, notFollowedTone } from "../src/notice.ts";

const at = (password, agents = true) => ({ id: "lab/web", agents, password });
const moved = (over = {}) => ({ agentsOff: [], passwordsLost: [], passwordsLeft: [], ...over });

test("what was removed from a path is information; a password that may still be there is a failure", () => {
  assert.equal(clearedTone([at("none"), at("removed")]), "info");
  assert.equal(clearedTone([at("mayRemain", false)]), "failure");
  assert.equal(clearedTone([at("removed"), at("mayRemain")]), "failure", "one failure among several is not hidden");
});

test("agent access that does not follow a server is information; a password the keychain did not move or remove is a failure", () => {
  assert.equal(notFollowedTone(moved({ agentsOff: ["lab/web"] })), "info");
  assert.equal(notFollowedTone(moved({ passwordsLost: ["lab/web"] })), "failure");
  assert.equal(notFollowedTone(moved({ passwordsLeft: ["lab/web"] })), "failure");
  assert.equal(notFollowedTone(moved({ agentsOff: ["lab/web"], passwordsLost: ["lab/web"] })), "failure");
});
