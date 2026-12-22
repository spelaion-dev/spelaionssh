// What an earlier server left at a path, as the page says it (src/left.ts, ADR-040, MCP-2).
import assert from "node:assert/strict";
import { test } from "node:test";
import { LOCALES } from "./check-i18n.mjs";
import { clearedAtPaths, clearedHere, couldDo, removeQuestion } from "../src/left.ts";
import { sayText } from "../src/sessionState.ts";
import { translator } from "./texts.mjs";

const none = { runCommands: false, readFiles: false, writeFiles: false, interactiveShells: false, approveInApp: false };
const left = (over = {}) => ({ kind: "server", folder: null, id: "lab/web", access: none, containers: none, place: "noServer", ...over });
const said = (locale, texts) => texts.map((text) => sayText(translator(locale), text));

test("a server created where something was left says what was removed, in the words of the spec", () => {
  const cleared = [{ id: "web", agents: true, password: "removed" }];
  assert.deepEqual(said("en", clearedHere(cleared, "server")), [
    "Agent access left by an earlier server at this path was removed.",
    "A password left by an earlier server at this path was removed.",
  ]);
  assert.deepEqual(said("es", clearedHere(cleared, "server")), [
    "Se quitó el acceso de agentes que dejó un servidor anterior en esta ruta.",
    "Se quitó una contraseña que dejó un servidor anterior en esta ruta.",
  ]);
  assert.deepEqual(clearedHere([], "server"), [], "nothing left, nothing said");
});

test("a keychain that did not answer is said, and never as a password removed", () => {
  const texts = clearedHere([{ id: "web", agents: false, password: "mayRemain" }], "server");
  assert.deepEqual(texts.map((text) => text.key), ["left.serverPasswordMayRemain"]);
  assert.match(said("en", texts)[0], /did not answer.*may still be there/);
});

test("a cluster is not called a server", () => {
  const texts = said("en", clearedHere([{ id: "shop", agents: true, password: "none" }], "cluster"));
  assert.deepEqual(texts, ["Agent access left by an earlier cluster at this path was removed."]);
});

test("several at once are named, each with what was removed there and nothing else", () => {
  const cleared = [
    { id: "putty/web", agents: true, password: "none" },
    { id: "putty/db", agents: true, password: "removed" },
    { id: "putty/app", agents: false, password: "mayRemain" },
  ];
  for (const locale of LOCALES) {
    const [access, password, remains, ...more] = said(locale, clearedAtPaths(cleared));
    assert.ok(access.includes("putty/web, putty/db") && !access.includes("putty/app"), access);
    assert.ok(password.includes("putty/db") && !password.includes("putty/web"), password);
    assert.ok(remains.includes("putty/app") && !remains.includes("putty/db"), remains);
    assert.deepEqual(more, []);
  }
  assert.deepEqual(clearedAtPaths([]), []);
});

test("a row says what agents could do on the server and in its containers, or in the pods", () => {
  const server = couldDo(left({ access: { ...none, runCommands: true, approveInApp: true }, containers: { ...none, readFiles: true } }));
  assert.deepEqual(said("en", server), ["On the server: Run commands", "In its containers: Read files"]);
  const cluster = couldDo(left({ kind: "cluster", access: { ...none, writeFiles: true } }));
  assert.deepEqual(said("en", cluster), ["In its pods: Write files"]);
  // Only the approval of each call: agents could do nothing.
  assert.deepEqual(couldDo(left({ access: { ...none, approveInApp: true } })), []);
});

test("the question says the access and the password go, and when the server may still be somewhere", () => {
  const keys = (over) => removeQuestion(left(over)).map((text) => text.key);
  assert.deepEqual(keys({}), ["left.removeServer"]);
  assert.deepEqual(keys({ folder: "/work/infra" }), ["left.removeServer", "left.removeOtherBranch"]);
  assert.deepEqual(keys({ folder: "/work/infra", place: "unavailable" }), ["left.removeServer", "left.removeUnavailable"]);
  assert.deepEqual(keys({ kind: "cluster" }), ["left.removeCluster"], "a cluster has no password");
  assert.match(said("en", removeQuestion(left({})))[0], /lab\/web.*password/);
  assert.match(said("en", removeQuestion(left({ folder: "/work/infra" })))[1], /another branch/);
  assert.match(said("en", removeQuestion(left({ folder: "/work/infra", place: "unavailable" })))[1], /infra cannot be read now.*may still exist/);
  for (const locale of LOCALES) {
    for (const over of [{}, { kind: "cluster" }, { folder: "/w/infra" }, { folder: "/w/infra", place: "unavailable" }]) {
      for (const line of said(locale, removeQuestion(left(over)))) assert.ok(!line.includes("{{") && !line.includes("undefined"), line);
    }
  }
});
